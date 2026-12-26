#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod changes;
mod chrome;
mod dialogs;
mod history;
mod state;
#[cfg(test)]
mod ui_tests;

use cpui::{App, Color, IconName as I, Key, Options, Shortcut, Theme, Ui};
use gittools::git::{self, Action, File, Git, Network, Patch, Repo, Scope, Source};
use state::{Focus, Job, State};
use std::path::PathBuf;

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
        let s = &mut self.state;
        s.poll(ui);
        let focused = ui.window_focused();
        let modal = ["error", "branch", "network", "about", "commit", "conflict"]
            .iter()
            .any(|k| ui.is_dialog_open(*k));
        if !s.locked() && !modal {
            let path = ui
                .file_dialog_result("folder")
                .and_then(|p| p.first())
                .or_else(|| ui.input().dropped.first())
                .cloned();
            if let Some(path) = path {
                s.open_path(path);
            } else if ui.shortcut_pressed(Shortcut::command('o')) {
                chrome::browse(ui);
            } else if ui.key_pressed(Key::F5) || (focused && !s.active && !s.busy()) {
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
            chrome::top(ui, s);
            if s.ready() {
                ui.resizable(&mut self.sidebar)
                    .min(172)
                    .max(360)
                    .min_rest(670)
                    .first(|ui| chrome::sidebar(ui, s))
                    .second(|ui| {
                        if s.files_only {
                            changes::show(ui, s, &mut self.files, &mut self.staged);
                        } else {
                            ui.resizable(&mut self.lower)
                                .vertical()
                                .size_second()
                                .min(195)
                                .min_rest(175)
                                .first(|ui| history::show(ui, s))
                                .second(|ui| {
                                    changes::show(ui, s, &mut self.files, &mut self.staged)
                                });
                        }
                    });
            } else {
                chrome::welcome(ui, s);
            }
        });
        s.dispatch(ui);
        chrome::footer(ui, s);
        dialogs::show(ui, s);
        // A dialog can enqueue a write after the footer has been drawn.
        s.dispatch(ui);
    }
    fn close_requested(&mut self, _: cpui::Window) -> bool {
        !self.state.writing()
    }
}

fn main() -> Result<(), cpui::Error> {
    let path = std::env::args_os().nth(1).map(PathBuf::from);
    let options = Options::new("GitTools")
        .theme(theme())
        .decorations(!cfg!(windows))
        .size(1390, 860 + TITLE_HEIGHT)
        .min_size(960, 620 + TITLE_HEIGHT);
    cpui::run(options, Desktop::new(path))
}
