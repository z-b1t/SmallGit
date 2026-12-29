mod changes;
mod chrome;
mod colors;
mod composer;
mod dialogs;
mod external;
mod fetch;
mod history;
#[cfg(windows)]
mod instance;
mod library;
#[cfg(target_os = "macos")]
mod macos;
mod preferences;
mod state;
mod tabs;
#[cfg(test)]
#[path = "../../tests/ui/mod.rs"]
mod tests;

use colors::colors;
use cpui::{App, Bitmap, Color, IconName as I, Key, Options, Shortcut, Theme, Ui};
use smallgit::git::{self, Action, File, Git, Network, Patch, Repo, Scope, Source};
use smallgit::settings::Settings;
use state::{Focus, Job, State};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use tabs::Tabs;

static APP_ICON: LazyLock<Bitmap> = LazyLock::new(|| {
    Bitmap::from_png(include_bytes!("../../assets/smallgit.png")).expect("无法解码 SmallGit 图标")
});

const WHITE: Color = Color::hex(0xffffff);
#[cfg(target_os = "macos")]
const MENU_HEIGHT: u32 = 0;
#[cfg(not(target_os = "macos"))]
const MENU_HEIGHT: u32 = 32;
const TAB_HEIGHT: u32 = 30;
const TOOLBAR_HEIGHT: u32 = 58;
const HISTORY_MIN_HEIGHT: f32 = 200.;
const SPLITTER: f32 = 5.;
const REFRESH_KEY: &str = if cfg!(target_os = "macos") {
    "⌘R"
} else {
    "F5"
};

struct Desktop {
    #[cfg(target_os = "macos")]
    menu: macos::Menu,
    preferences: preferences::Panel,
    fetch: fetch::AutoFetch,
    focused: bool,
    pending_exit: bool,
    close_after_open: bool,
    save_error: Option<String>,
    pending_open: VecDeque<PathBuf>,
    #[cfg(windows)]
    instance: instance::Instance,
    tabs: Tabs,
    state: State,
    sidebar: f32,
    lower: f32,
    detail_height: f32,
    detail_ratio: f32,
    history_columns: history::Columns,
}
impl Desktop {
    fn new(path: Option<PathBuf>) -> Self {
        Self::with_library(path, library::Library::default())
    }
    fn with_library(mut path: Option<PathBuf>, library: library::Library) -> Self {
        let file = library.settings_file();
        let (settings, preferences) = preferences::Panel::load(file);
        let mut state = State::new(settings);
        let tabs = Tabs::startup(library, &mut state, &mut path);
        Self {
            #[cfg(target_os = "macos")]
            menu: macos::Menu::default(),
            preferences,
            fetch: fetch::AutoFetch::default(),
            focused: false,
            pending_exit: false,
            close_after_open: false,
            save_error: None,
            pending_open: path.into_iter().collect(),
            #[cfg(windows)]
            instance: Default::default(),
            tabs,
            state,
            sidebar: 206.,
            lower: 330.,
            detail_height: 449.,
            detail_ratio: 0.5,
            history_columns: history::Columns::default(),
        }
    }
}

fn rule(ui: &mut Ui<'_>) {
    let palette = colors(ui);
    ui.row().w_fill().h(1).bg(palette.line).children(|_| {});
}
fn divider(ui: &mut Ui<'_>) {
    let palette = colors(ui);
    ui.column()
        .w(1)
        .h(15)
        .mx(4)
        .bg(palette.line)
        .children(|_| {});
}
fn center(ui: &mut Ui<'_>, text: &str) {
    ui.column().fill().p(12).center().children(|ui| {
        ui.text(text).muted();
    });
}

fn branch_line<'u, 'a>(
    ui: &'u mut Ui<'a>,
    head: &git::Head,
    before: impl std::fmt::Display,
    after: impl std::fmt::Display,
) -> cpui::Element<'u, 'a, cpui::RichText<()>> {
    ui.rich_text(|line| {
        line.text(before);
        if head.branch.is_empty() {
            line.text(head.label());
        } else {
            line.bold(&head.branch);
        }
        line.text(after);
    })
    .w_fill()
}

impl App for Desktop {
    #[cfg(windows)]
    fn update(&mut self, app: &mut cpui::AppControl<'_>) {
        if app.windows().is_empty() {
            app.quit();
            return;
        }
        self.instance.update(app, &mut self.pending_open);
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        let palette = colors(ui);
        // Keep notifications clear of the draggable menu, tabs and bottom controls.
        ui.set_toast_position(cpui::ToastPosition::BottomCenter);
        ui.set_toast_insets(cpui::Edges {
            bottom: 32.,
            ..Default::default()
        });
        let s = &mut self.state;
        self.tabs.poll_validation(ui, s);
        s.poll(ui, &mut self.tabs);
        if self.close_after_open && !s.loading(Focus::New) {
            self.close_after_open = false;
            ui.request_close();
        }
        // CPUI exposes a picker result for only one frame. It may arrive after
        // Windows restores focus and while a previous Git operation is running.
        if let Some(result) = ui.file_dialog_outcome("folder") {
            s.picking_folder = false;
            match result {
                cpui::FileDialogOutcome::Chosen(paths) => {
                    self.pending_open.extend(paths.first().cloned());
                }
                cpui::FileDialogOutcome::Unavailable => ui.open_dialog("open-path"),
                _ => {}
            }
        }
        let focused = ui.window_focused();
        if std::mem::take(&mut self.pending_exit) {
            ui.open_dialog("exit");
        }
        const DIALOGS: &[&str] = &[
            "exit",
            "settings",
            "open-path",
            "error",
            "branch",
            "worktree",
            "remove-worktree",
            "prune-worktrees",
            "network",
            "repository",
            "recover-index",
            "discard-files",
            "confirm-discard",
            "confirm-force",
            "about",
            "confirm-commit",
            "discard-hunk",
            "reverse",
            "conflict",
            "leave-conflict",
            "resolved",
            "clone",
            "merge",
            "abort",
            "stash",
            "apply",
            "discard",
            "close-tab",
            "rename-workspace",
            "delete-workspace",
            #[cfg(target_os = "macos")]
            "delete-submodule",
            #[cfg(target_os = "macos")]
            "submodule-url",
            #[cfg(target_os = "macos")]
            "remote-edit",
            #[cfg(target_os = "macos")]
            "help",
            #[cfg(target_os = "macos")]
            "shortcuts",
        ];
        let modal = DIALOGS.iter().any(|k| ui.is_dialog_open(*k));
        #[cfg(target_os = "macos")]
        let handled = self.menu.dispatch(ui, s, &mut self.tabs, modal);
        #[cfg(not(target_os = "macos"))]
        let handled = false;
        if !handled && !s.locked() && !modal && !s.picking_folder {
            if s.ready() && ui.shortcut_pressed(Shortcut::command('f')) {
                chrome::find(s);
            }
            if s.find.open && !s.files_only && !s.search.open && ui.key_pressed(Key::Escape) {
                s.find.close();
                ui.take_key(Key::Escape);
            }
            self.pending_open
                .extend(ui.input().dropped.first().cloned());
            if let Some(path) = self.pending_open.pop_front() {
                s.open_path(path);
            } else if ui.shortcut_pressed(Shortcut::command(',')) {
                ui.open_dialog("settings");
            } else if ui.shortcut_pressed(Shortcut::command('p')) {
                self.tabs.library.toggle();
            } else if ui.key_pressed(Key::Escape) && self.tabs.library.visible {
                self.tabs.library.hide();
            } else if ui.shortcut_pressed(Shortcut::command('o')) {
                chrome::browse(ui, s);
            } else if s.ready() && ui.shortcut_pressed(Shortcut::command('w')) {
                s.close_tab = true;
            } else if s.conflict_dirty() && ui.shortcut_pressed(Shortcut::command('s')) {
                s.save_conflict(false);
            } else if ui.key_pressed(Key::F5)
                || (cfg!(target_os = "macos") && ui.shortcut_pressed(Shortcut::command('r')))
                || (s.settings.refresh_focus
                    && !s.conflict_dirty()
                    && focused
                    && !self.focused
                    && !s.busy()
                    && !ui.input().pressed)
            {
                s.refresh();
            } else if s.ready() && ui.shortcut_pressed(Shortcut::command('1')) {
                s.show_files();
            } else if s.ready() && ui.shortcut_pressed(Shortcut::command('2')) {
                s.show_history();
            } else if s.ready() && ui.shortcut_pressed(Shortcut::command('3')) {
                s.show_search();
            }
        }
        self.focused = focused;
        let title = if s.ready() && !s.restoring() {
            format!(
                "{}  ·  {}  —  SmallGit",
                s.repo.name(),
                s.repo.current().label()
            )
        } else {
            "SmallGit".to_owned()
        };
        ui.set_title(&title);
        #[cfg(not(target_os = "macos"))]
        chrome::menu_bar(ui, s, &mut self.tabs);
        // Only the tab strip stays interactive during a read-only tab switch.
        let switching = s.tab_target().is_some();
        let locked = s.locked() && !switching;
        ui.column().fill().disabled(locked).children(|ui| {
            chrome::toolbar(ui, s, &mut self.tabs);
            if s.restoring() {
                ui.spacer();
                return;
            }
            let docked = self.tabs.library.docked(ui.window_size().0);
            ui.row().fill().disabled(switching).children(|ui| {
                ui.column().fill().children(|ui| {
                    if s.suspended() {
                        center(
                            ui,
                            if s.busy() {
                                "正在读取仓库…"
                            } else {
                                if cfg!(target_os = "macos") {
                                    "无法读取仓库，按 ⌘R 重试。草稿已保留。"
                                } else {
                                    "无法读取仓库，按 F5 重试。草稿已保留。"
                                }
                            },
                        );
                    } else if s.ready() {
                        ui.key(s.repo.root.clone(), |ui| {
                            ui.resizable(&mut self.sidebar)
                                .min(172)
                                .max(360)
                                .min_rest(670)
                                .first(|ui| chrome::sidebar(ui, s))
                                .second(|ui| {
                                    if s.files_only {
                                        composer::workspace(ui, s, None);
                                    } else {
                                        let lower = self.lower;
                                        let height = match s.search.open || s.commit.is_some() {
                                            true => &mut self.detail_height,
                                            false => &mut self.lower,
                                        };
                                        ui.resizable(height)
                                            .vertical()
                                            .size_second()
                                            .min(195)
                                            .min_rest(HISTORY_MIN_HEIGHT)
                                            .first(|ui| {
                                                history::show(ui, s, &mut self.history_columns)
                                            })
                                            .second(|ui| {
                                                if let Some(i) = s.commit {
                                                    changes::commit_details(
                                                        ui,
                                                        s,
                                                        i,
                                                        &mut self.detail_ratio,
                                                    );
                                                    return;
                                                }
                                                if !s.search.open {
                                                    composer::workspace(ui, s, Some(lower));
                                                }
                                            });
                                    }
                                });
                        });
                    } else {
                        chrome::welcome(ui, s, &mut self.tabs.library);
                    }
                });
                if docked {
                    self.tabs.panel(ui, s, true);
                }
            });
            if !docked && self.tabs.library.visible {
                let (w, h) = ui.window_size();
                let y = (MENU_HEIGHT + TAB_HEIGHT) as f32;
                let x = w - library::WIDTH;
                if ui.input().pressed
                    && ui.input().pointer.is_some_and(|(px, py)| px < x && py >= y)
                {
                    self.tabs.library.hide();
                } else {
                    ui.overlay(cpui::Place::At(x, y))
                        .disabled(switching)
                        .w(library::WIDTH)
                        .h(h - y)
                        .bg(palette.panel)
                        .shadow_md()
                        .children_with_response(|ui| self.tabs.panel(ui, s, false));
                }
            }
        });
        s.dispatch(ui, &mut self.tabs);
        chrome::footer(ui, s);
        dialogs::show(ui, s, &self.tabs);
        self.preferences.show(ui, s, &mut self.tabs);
        self.tabs.finish(ui, s);
        self.tabs.finish_workspace(ui, s);
        s.leave_dialog(ui, &mut self.tabs);
        self.fetch.tick(
            ui,
            s,
            &mut self.tabs.other,
            modal || ui.is_dialog_open("settings"),
        );
        // A dialog can enqueue a write after the footer has been drawn.
        s.dispatch(ui, &mut self.tabs);
        if !ui.is_dialog_open("error") {
            chrome::progress(ui, s);
        }
        self.tabs.preload(ui, s);
        ui.dialog("exit").title("退出 SmallGit").children(|ui| {
            let count = self.tabs.drafts(s);
            if count > 0 {
                ui.text(format_args!(
                    "有 {count} 个仓库的提交说明草稿尚未保存，退出后将丢失。工作区文件会保留。"
                ))
                .w_fill();
            }
            if let Some(error) = &self.save_error {
                ui.text(format_args!("无法保存工作区。{error}"))
                    .text_color(palette.red)
                    .w_fill();
            }
            if dialogs::buttons(ui, "exit", "仍然退出", s.writing()) {
                if self.save_error.is_some() {
                    ui.quit();
                } else if let Err(error) = self.tabs.save(s) {
                    self.save_error = Some(error.to_string());
                    self.pending_exit = true;
                    ui.request_repaint();
                } else {
                    ui.quit();
                }
            }
        });
        #[cfg(target_os = "macos")]
        self.menu.sync(
            ui,
            s,
            &self.tabs,
            DIALOGS.iter().any(|k| ui.is_dialog_open(*k)),
        );
    }
    fn close_requested(&mut self, _: cpui::Window) -> bool {
        if self.state.writing() {
            return false;
        }
        if self.state.conflict_dirty() {
            self.state.leave = Some(state::Leave::Exit);
            return false;
        }
        if self.state.loading(Focus::New) {
            self.close_after_open = true;
            return false;
        }
        self.save_error = None;
        if self.tabs.drafts(&self.state) > 0 {
            self.pending_exit = true;
            return false;
        }
        // An early close must not replace the previous session with an empty one.
        if (self.state.ready() || !self.state.busy())
            && let Err(e) = self.tabs.save(&self.state)
        {
            self.save_error = Some(e.to_string());
            self.pending_exit = true;
            return false;
        }
        true
    }
}

const CODE_FONT: cpui::FontKind = cpui::FontKind::Custom(0);

fn fonts() -> cpui::FontSet {
    let mut fonts = cpui::FontSet::default();
    fonts.add(cpui::FontStack::monospaced(vec![cpui::FontSpec::Name(
        "Consolas".into(),
    )]));
    fonts
}

pub(super) fn run(path: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    let instance = match instance::Instance::start(path.as_deref())? {
        Some(instance) => instance,
        None => return Ok(()),
    };
    let desktop = Desktop::new(path);
    let options = Options::new("SmallGit")
        .fonts(fonts())
        .icon(APP_ICON.clone())
        .theme(colors::theme(desktop.state.settings.dark))
        .decorations(!cfg!(windows))
        .size(1390, 860)
        .min_size(960, 620);
    #[cfg(windows)]
    let desktop = Desktop {
        instance,
        ..desktop
    };
    Ok(cpui::run(options, desktop)?)
}
