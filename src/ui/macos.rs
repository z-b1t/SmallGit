use super::*;
use chrome::Tool;
use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id, mutability, sel};
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags as Flags, NSEventType, NSMenu, NSMenuItem, NSView,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSPoint, NSString};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
pub(super) enum Command {
    Tool(Tool),
    Recent(PathBuf),
    Find,
    Library,
    Settings,
    Help,
    Shortcuts,
}

impl Command {
    fn enabled(&self, s: &State, modal: bool) -> bool {
        if modal || s.locked() || s.picking_folder {
            return false;
        }
        match self {
            Self::Tool(tool) => tool.available(s),
            Self::Find => s.ready() && !s.suspended(),
            _ => true,
        }
    }
}

struct Events {
    view: Retained<NSView>,
    waker: cpui::Waker,
    items: RefCell<Vec<(Command, bool)>>,
    pending: Rc<RefCell<VecDeque<Command>>>,
}

declare_class!(
    struct Target;

    unsafe impl ClassType for Target {
        type Super = NSObject;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "SmallGitMenuTarget";
    }

    impl DeclaredClass for Target {
        type Ivars = Events;
    }

    unsafe impl Target {
        #[method(validateMenuItem:)]
        fn validate(&self, item: &NSMenuItem) -> bool {
            let events = self.ivars();
            let app = NSApplication::sharedApplication(MainThreadMarker::from(self));
            let active = app.keyWindow().is_some_and(|window| events.view.window().as_ref() == Some(&window));
            active && unsafe {
                item.action() == Some(sel!(smallGitEdit:))
                    || events.items.borrow()[item.tag() as usize].1
            }
        }

        #[method(smallGitEdit:)]
        fn edit(&self, item: &NSMenuItem) {
            edit(&self.ivars().view, item, unsafe { item.tag() } as u16);
        }

        #[method(smallGitCommand:)]
        fn choose(&self, item: &NSMenuItem) {
            let events = self.ivars();
            let command = events.items.borrow()[unsafe { item.tag() } as usize].0.clone();
            events.pending.borrow_mut().push_back(command);
            events.waker.wake();
        }
    }
);

// CPUI edits text in its winit view. Deliver editing commands to that view only,
// without sending another key equivalent through the application menu.
fn edit(view: &NSView, item: &NSMenuItem, code: u16) {
    let Some(window) = view.window() else {
        return;
    };
    unsafe {
        let app = NSApplication::sharedApplication(MainThreadMarker::from(view));
        if let Some(event) = app.currentEvent()
            && event.r#type() == NSEventType::KeyDown
            && event
                .modifierFlags()
                .contains(Flags::NSEventModifierFlagCommand)
        {
            view.keyDown(&event);
            return;
        }
        let key = item.keyEquivalent();
        let event = |kind, flags| {
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind, NSPoint::default(), flags, 0., window.windowNumber(), None, &key, &key, false, code,
            )
        };
        if let Some(down) = event(NSEventType::KeyDown, item.keyEquivalentModifierMask()) {
            view.keyDown(&down);
        }
        if let Some(up) = event(NSEventType::KeyUp, NSEvent::modifierFlags_class()) {
            view.keyUp(&up);
        }
    }
}

fn item(menu: &NSMenu, title: &str, key: &str, action: Option<Sel>) -> Retained<NSMenuItem> {
    unsafe {
        menu.addItemWithTitle_action_keyEquivalent(
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        )
    }
}

fn submenu(parent: &NSMenu, title: &str) -> Retained<NSMenu> {
    let menu = NSMenu::new(MainThreadMarker::from(parent));
    unsafe { menu.setTitle(&NSString::from_str(title)) };
    item(parent, title, "", None).setSubmenu(Some(&menu));
    menu
}

fn separator(menu: &NSMenu) {
    menu.addItem(&NSMenuItem::separatorItem(MainThreadMarker::from(menu)));
}

impl Target {
    fn add_edit(&self, menu: &NSMenu, title: &str, key: &str, code: u16) -> Retained<NSMenuItem> {
        let entry = item(menu, title, key, Some(sel!(smallGitEdit:)));
        unsafe {
            entry.setTag(code as isize);
            entry.setTarget(Some(self));
        }
        entry
    }

    fn add(&self, menu: &NSMenu, title: &str, key: &str, command: Command) -> Retained<NSMenuItem> {
        let entry = item(menu, title, key, Some(sel!(smallGitCommand:)));
        let index = self.ivars().items.borrow().len();
        self.ivars().items.borrow_mut().push((command, false));
        unsafe {
            entry.setTag(index as isize);
            entry.setTarget(Some(self));
        }
        entry
    }
}

#[derive(Default)]
pub(super) struct Menu {
    bar: Option<Bar>,
    pub pending: Rc<RefCell<VecDeque<Command>>>,
}

struct Bar {
    target: Retained<Target>,
    recent: Retained<NSMenu>,
    recent_start: usize,
    library: Retained<NSMenuItem>,
    visible: bool,
}

impl Bar {
    fn new(ui: &Ui<'_>, pending: Rc<RefCell<VecDeque<Command>>>) -> Option<Self> {
        let RawWindowHandle::AppKit(handle) = ui.window_handle().ok()?.as_raw() else {
            return None;
        };
        let mtm = MainThreadMarker::new()?;
        // The native window owns this view for the lifetime of the CPUI handle.
        let view = unsafe { Retained::retain(handle.ns_view.as_ptr().cast::<NSView>()) }?;
        let target = mtm.alloc::<Target>().set_ivars(Events {
            view,
            waker: ui.waker(),
            items: RefCell::default(),
            pending,
        });
        let target: Retained<Target> = unsafe { msg_send_id![super(target), init] };
        let app = NSApplication::sharedApplication(mtm);
        let bar = NSMenu::new(mtm);
        let cmd = Flags::NSEventModifierFlagCommand;
        let shift = cmd | Flags::NSEventModifierFlagShift;

        let smallgit = submenu(&bar, "SmallGit");
        target.add(&smallgit, "关于 SmallGit", "", Command::Tool(Tool::About));
        separator(&smallgit);
        target.add(&smallgit, "设置…", ",", Command::Settings);
        separator(&smallgit);
        let services = submenu(&smallgit, "服务");
        separator(&smallgit);
        item(&smallgit, "隐藏 SmallGit", "h", Some(sel!(hide:)));
        item(
            &smallgit,
            "隐藏其他",
            "h",
            Some(sel!(hideOtherApplications:)),
        )
        .setKeyEquivalentModifierMask(cmd | Flags::NSEventModifierFlagOption);
        item(
            &smallgit,
            "全部显示",
            "",
            Some(sel!(unhideAllApplications:)),
        );
        separator(&smallgit);
        item(&smallgit, "退出 SmallGit", "q", Some(sel!(terminate:)));

        let file = submenu(&bar, "文件");
        target.add(&file, "打开仓库…", "o", Command::Tool(Tool::Open));
        target.add(&file, "克隆仓库…", "", Command::Tool(Tool::CloneRepo));
        let recent = submenu(&file, "最近打开的仓库");
        separator(&file);
        target.add(&file, "关闭标签页", "w", Command::Tool(Tool::Close));
        item(&file, "关闭窗口", "w", Some(sel!(performClose:))).setKeyEquivalentModifierMask(shift);

        let edit = submenu(&bar, "编辑");
        target.add_edit(&edit, "撤销", "z", 6);
        target
            .add_edit(&edit, "重做", "z", 6)
            .setKeyEquivalentModifierMask(shift);
        separator(&edit);
        for (title, key, code) in [
            ("剪切", "x", 7),
            ("复制", "c", 8),
            ("粘贴", "v", 9),
            ("全选", "a", 0),
        ] {
            target.add_edit(&edit, title, key, code);
        }
        separator(&edit);
        target.add(&edit, "查找", "f", Command::Find);

        let view = submenu(&bar, "显示");
        for (title, key, tool) in [
            ("文件状态", "1", Tool::Work),
            ("提交历史", "2", Tool::History),
            ("搜索", "3", Tool::Search),
            ("刷新", "r", Tool::Refresh),
        ] {
            target.add(&view, title, key, Command::Tool(tool));
        }
        separator(&view);
        let library = target.add(&view, "显示本地仓库", "p", Command::Library);
        item(&view, "进入全屏幕", "f", Some(sel!(toggleFullScreen:)))
            .setKeyEquivalentModifierMask(cmd | Flags::NSEventModifierFlagControl);

        let repo = submenu(&bar, "仓库");
        for (title, tool) in [
            ("在访达中打开", Tool::Folder),
            ("在外部编辑器中打开", Tool::Editor),
            ("在终端中打开", Tool::Terminal),
            ("复制仓库路径", Tool::Copy),
        ] {
            target.add(&repo, title, "", Command::Tool(tool));
        }
        separator(&repo);
        target.add(&repo, "创建或切换分支…", "", Command::Tool(Tool::Branch));
        target.add(&repo, "合并分支…", "", Command::Tool(Tool::Merge));
        separator(&repo);
        target.add(&repo, "仓库设置…", "", Command::Tool(Tool::Repository));
        target.add(
            &repo,
            "处理残留索引锁…",
            "",
            Command::Tool(Tool::RecoverIndexLock),
        );

        let actions = submenu(&bar, "操作");
        target.add(&actions, "提交…", "", Command::Tool(Tool::Commit));
        separator(&actions);
        for kind in [Network::Fetch, Network::Pull, Network::Push] {
            target.add(
                &actions,
                &format!("{}…", kind.label()),
                "",
                Command::Tool(Tool::Remote(kind)),
            );
        }
        separator(&actions);
        target.add(&actions, "贮藏更改…", "", Command::Tool(Tool::Stash));
        target.add(&actions, "恢复贮藏…", "", Command::Tool(Tool::Apply));
        target.add(&actions, "丢弃更改…", "", Command::Tool(Tool::Discard));

        let windows = submenu(&bar, "窗口");
        item(&windows, "最小化", "m", Some(sel!(performMiniaturize:)));
        item(&windows, "缩放", "", Some(sel!(performZoom:)));
        separator(&windows);
        item(&windows, "全部置于顶层", "", Some(sel!(arrangeInFront:)));
        let help = submenu(&bar, "帮助");
        target.add(&help, "SmallGit 使用帮助", "", Command::Help);
        target.add(&help, "键盘快捷键", "", Command::Shortcuts);

        app.setMainMenu(Some(&bar));
        unsafe {
            app.setServicesMenu(Some(&services));
            app.setWindowsMenu(Some(&windows));
            app.setHelpMenu(Some(&help));
        }
        let recent_start = target.ivars().items.borrow().len();
        Some(Self {
            target,
            recent,
            recent_start,
            library,
            visible: false,
        })
    }
}

impl Menu {
    pub fn sync(&mut self, ui: &Ui<'_>, s: &State, tabs: &Tabs, modal: bool) {
        if self.bar.is_none() {
            self.bar = Bar::new(ui, self.pending.clone());
        }
        let Some(bar) = &mut self.bar else {
            return;
        };
        if bar.visible != tabs.library.visible {
            bar.visible = tabs.library.visible;
            let title = match bar.visible {
                true => "隐藏本地仓库",
                false => "显示本地仓库",
            };
            unsafe { bar.library.setTitle(&NSString::from_str(title)) };
        }
        let items = &bar.target.ivars().items;
        let recent = || tabs.library.recent().take(10);
        let changed =
            recent().ne(items.borrow()[bar.recent_start..]
                .iter()
                .filter_map(|(command, _)| match command {
                    Command::Recent(path) => Some(path),
                    _ => None,
                }));
        if changed {
            unsafe { bar.recent.removeAllItems() };
            items.borrow_mut().truncate(bar.recent_start);
            for path in recent() {
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy();
                let entry = bar
                    .target
                    .add(&bar.recent, &name, "", Command::Recent(path.clone()));
                unsafe { entry.setToolTip(Some(&NSString::from_str(&path.to_string_lossy()))) };
            }
        }
        for (command, enabled) in items.borrow_mut().iter_mut() {
            *enabled = command.enabled(s, modal);
        }
    }

    pub fn dispatch(&self, ui: &mut Ui<'_>, s: &mut State, tabs: &mut Tabs, modal: bool) -> bool {
        let Some(command) = self.pending.borrow_mut().pop_front() else {
            return false;
        };
        if !self.pending.borrow().is_empty() {
            ui.request_repaint();
        }
        if !command.enabled(s, modal) {
            return false;
        }
        match command {
            Command::Tool(tool) => chrome::run(ui, s, tool),
            Command::Recent(path) => tabs.open_recent(s, path),
            Command::Library => tabs.library.toggle(),
            Command::Settings => ui.open_dialog("settings"),
            Command::Find => chrome::find(s),
            Command::Help => ui.open_dialog("help"),
            Command::Shortcuts => ui.open_dialog("shortcuts"),
        }
        true
    }
}
