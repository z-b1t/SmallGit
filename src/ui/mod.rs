mod changes;
mod chrome;
mod composer;
mod dialogs;
mod external;
mod fetch;
mod history;
mod library;
mod preferences;
mod state;
mod tabs;
#[cfg(test)]
#[path = "../../tests/ui/mod.rs"]
mod tests;

use cpui::{App, Color, IconName as I, Key, Options, Shortcut, Theme, Ui};
use gittools::git::{self, Action, File, Git, Network, Patch, Repo, Scope, Source};
use gittools::settings::Settings;
use state::{Focus, Job, State};
use std::path::PathBuf;
use std::sync::Arc;
use tabs::Tabs;

const WHITE: Color = Color::hex(0xffffff);
const PANEL: Color = Color::hex(0xf5f7fa);
const LINE: Color = Color::hex(0xd7dfe9);
const HOVER: Color = Color::hex(0xe8f1ff);
const INK: Color = Color::hex(0x192e4d);
const BLUE: Color = Color::hex(0x155ec1);
const MUTED: Color = Color::hex(0x566882);
const SELECT: Color = Color::hex(0x2079dd);
const TEAL: Color = Color::hex(0x008369);
const VIOLET: Color = Color::hex(0x7653c9);
const RED: Color = Color::hex(0xbf3942);
const HEADER: Color = Color::hex(0x0b489f);
const TITLE_HEIGHT: u32 = if cfg!(windows) { 30 } else { 0 };
const HISTORY_MIN_HEIGHT: f32 = 200.;
const SPLITTER: f32 = 5.;
const REFRESH_KEY: &str = if cfg!(target_os = "macos") {
    "⌘R"
} else {
    "F5"
};

struct Desktop {
    preferences: preferences::Panel,
    fetch: fetch::AutoFetch,
    focused: bool,
    pending_open: Option<PathBuf>,
    tabs: Tabs,
    state: State,
    sidebar: f32,
    lower: f32,
    detail_width: f32,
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
            preferences,
            fetch: fetch::AutoFetch::default(),
            focused: false,
            pending_open: path,
            tabs,
            state,
            sidebar: 206.,
            lower: 330.,
            detail_width: 460.,
        }
    }
}

fn theme() -> Theme {
    let mut t = Theme::light().compact();
    t.background = WHITE;
    t.foreground = INK;
    t.border = LINE;
    t.accent = BLUE;
    t.radius = 3.;
    t.font_size = 13.;
    t.font_size_sm = 12.;
    t
}
fn rule(ui: &mut Ui<'_>) {
    ui.row().w_fill().h(1).bg(LINE).children(|_| {});
}
fn divider(ui: &mut Ui<'_>) {
    ui.column().w(1).h(15).mx(4).bg(LINE).children(|_| {});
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
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.set_toast_position(cpui::ToastPosition::TopCenter);
        let s = &mut self.state;
        self.tabs.poll_validation(ui, s);
        s.poll(ui, &mut self.tabs);
        // CPUI exposes a picker result for only one frame. It may arrive after
        // Windows restores focus and while a previous Git operation is running.
        if let Some(result) = ui.file_dialog_outcome("folder") {
            s.picking_folder = false;
            match result {
                cpui::FileDialogOutcome::Chosen(paths) => {
                    self.pending_open = paths.first().cloned();
                }
                cpui::FileDialogOutcome::Unavailable => ui.open_dialog("open-path"),
                _ => {}
            }
        }
        let focused = ui.window_focused();
        let modal = [
            "settings",
            "open-path",
            "error",
            "branch",
            "network",
            "about",
            "confirm-commit",
            "discard-hunk",
            "conflict",
            "clone",
            "merge",
            "abort",
            "stash",
            "apply",
            "discard",
            "close-tab",
        ]
        .iter()
        .any(|k| ui.is_dialog_open(*k));
        if !s.locked() && !modal && !s.picking_folder && self.pending_open.is_none() {
            self.pending_open = ui.input().dropped.first().cloned();
        }
        if !s.locked() && !modal && !s.picking_folder {
            if let Some(path) = self.pending_open.take() {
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
            } else if ui.key_pressed(Key::F5)
                || (cfg!(target_os = "macos") && ui.shortcut_pressed(Shortcut::command('r')))
                || (s.settings.refresh_focus
                    && focused
                    && !self.focused
                    && !s.busy()
                    && !ui.input().pressed)
            {
                s.refresh();
            } else if s.ready() && ui.shortcut_pressed(Shortcut::command('1')) {
                s.files_only = true;
                if s.commit.is_some() {
                    s.select(None);
                }
            } else if s.ready() && ui.shortcut_pressed(Shortcut::command('2')) {
                s.files_only = false;
            }
        }
        self.focused = focused;
        let title = if s.ready() && !s.restoring() {
            format!(
                "{}  ·  {}  —  GitTools",
                s.repo.name(),
                s.repo.current().label()
            )
        } else {
            "GitTools".to_owned()
        };
        ui.set_title(&title);
        #[cfg(windows)]
        chrome::title_bar(ui, s);
        // Only the tab strip stays interactive during a read-only tab switch.
        let switching = s.tab_target().is_some();
        let locked = s.locked() && !switching;
        ui.column().fill().disabled(locked).children(|ui| {
            chrome::top(ui, s, &mut self.tabs);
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
                                        ui.resizable(&mut self.lower)
                                            .vertical()
                                            .size_second()
                                            .min(195)
                                            .min_rest(HISTORY_MIN_HEIGHT)
                                            .first(|ui| history::show(ui, s))
                                            .second(|ui| {
                                                if let Some(i) = s.commit {
                                                    changes::commit_details(
                                                        ui,
                                                        s,
                                                        i,
                                                        &mut self.detail_width,
                                                    );
                                                } else {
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
                let y = TITLE_HEIGHT as f32 + if s.ready() { 62. } else { 32. };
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
                        .bg(PANEL)
                        .shadow_md()
                        .children_with_response(|ui| self.tabs.panel(ui, s, false));
                }
            }
        });
        s.dispatch(ui, &self.tabs);
        chrome::footer(ui, s);
        dialogs::show(ui, s);
        self.preferences.show(ui, s, &mut self.tabs);
        self.tabs.finish(ui, s);
        self.fetch
            .tick(ui, s, modal || ui.is_dialog_open("settings"));
        // A dialog can enqueue a write after the footer has been drawn.
        s.dispatch(ui, &self.tabs);
        if !ui.is_dialog_open("error") {
            chrome::progress(ui, s);
        }
        self.tabs.preload(ui, s);
    }
    fn close_requested(&mut self, _: cpui::Window) -> bool {
        if self.state.writing() {
            return false;
        }
        // An early close during startup must not overwrite the saved tabs with an empty list.
        if self.state.ready() || !self.state.busy() {
            let _ = self.tabs.save(&self.state);
        }
        true
    }
}

pub(super) fn run(path: Option<PathBuf>) -> Result<(), cpui::Error> {
    let options = Options::new("GitTools")
        .theme(theme())
        .decorations(!cfg!(windows))
        .size(1390, 860 + TITLE_HEIGHT)
        .min_size(960, 620 + TITLE_HEIGHT);
    cpui::run(options, Desktop::new(path))
}
