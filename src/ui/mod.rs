mod changes;
mod chrome;
mod composer;
mod dialogs;
mod history;
mod library;
mod state;
mod tabs;
#[cfg(test)]
#[path = "../../tests/ui/mod.rs"]
mod tests;

use cpui::{App, Color, IconName as I, Key, Options, Shortcut, Theme, Ui};
use gittools::git::{self, Action, File, Git, Network, Patch, Repo, Scope, Source};
use state::{Focus, Job, State};
use std::path::PathBuf;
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

struct Desktop {
    pending_open: Option<PathBuf>,
    tabs: Tabs,
    state: State,
    sidebar: f32,
    lower: f32,
    files: f32,
    staged: f32,
}
impl Desktop {
    fn new(path: Option<PathBuf>) -> Self {
        let mut state = State::default();
        if let Some(path) = path {
            state.open_path(path);
        }
        Self {
            pending_open: None,
            tabs: Tabs::default(),
            state,
            sidebar: 206.,
            lower: 330.,
            files: 460.,
            staged: 119.,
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

impl App for Desktop {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.set_toast_position(cpui::ToastPosition::TopCenter);
        let s = &mut self.state;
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
            } else if ui.shortcut_pressed(Shortcut::command('p')) {
                self.tabs.library.toggle();
            } else if ui.key_pressed(Key::Escape) && self.tabs.library.visible {
                self.tabs.library.hide();
            } else if ui.shortcut_pressed(Shortcut::command('o')) {
                chrome::browse(ui, s);
            } else if s.ready() && ui.shortcut_pressed(Shortcut::command('w')) {
                s.close_tab = true;
            } else if ui.key_pressed(Key::F5)
                || (focused && !s.active && !s.busy() && !ui.input().pressed)
            {
                s.refresh();
            } else if s.ready() && ui.shortcut_pressed(Shortcut::command('1')) {
                s.files_only = true;
                s.select(None);
            } else if s.ready() && ui.shortcut_pressed(Shortcut::command('2')) {
                s.files_only = false;
            }
        }
        s.active = focused;
        let title = if s.ready() {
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
        chrome::title_bar(ui, &title);
        ui.column().fill().disabled(s.locked()).children(|ui| {
            chrome::top(ui, s, &mut self.tabs);
            let docked = self.tabs.library.docked(ui.window_size().0);
            let reserved = if docked { library::WIDTH } else { 0. };
            ui.row().fill().children(|ui| {
                ui.column().fill().children(|ui| {
                    if s.ready() {
                        let sidebar = self.sidebar;
                        ui.key(s.repo.root.clone(), |ui| {
                            ui.resizable(&mut self.sidebar)
                                .min(172)
                                .max(360)
                                .min_rest(670)
                                .first(|ui| chrome::sidebar(ui, s))
                                .second(|ui| {
                                    if s.files_only {
                                        composer::page(ui, s, sidebar + reserved);
                                    } else {
                                        ui.resizable(&mut self.lower)
                                            .vertical()
                                            .size_second()
                                            .min(195)
                                            .min_rest(175)
                                            .first(|ui| history::show(ui, s))
                                            .second(|ui| {
                                                changes::show(
                                                    ui,
                                                    s,
                                                    &mut self.files,
                                                    &mut self.staged,
                                                )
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
                        .w(library::WIDTH)
                        .h(h - y)
                        .bg(PANEL)
                        .shadow_md()
                        .children_with_response(|ui| self.tabs.panel(ui, s, false));
                }
            }
        });
        s.dispatch(ui);
        chrome::footer(ui, s);
        dialogs::show(ui, s);
        self.tabs.finish(ui, s);
        // A dialog can enqueue a write after the footer has been drawn.
        s.dispatch(ui);
        if !ui.is_dialog_open("error") {
            chrome::progress(ui, s);
        }
    }
    fn close_requested(&mut self, _: cpui::Window) -> bool {
        !self.state.writing()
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
