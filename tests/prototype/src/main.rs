//! CPUI 可行性样例。只读内置数据，不访问实际仓库。
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod changes;
mod chrome;
mod history;
mod sample;
#[cfg(test)]
mod tests;

use cpui::{App, Color, IconName as I, Options, Theme, Ui};
use sample::{FILES, LOG};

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

struct View {
    row: usize,
    file: usize,
    files_only: bool,
    refs: bool,
    jump: bool,
    open: [bool; 4],
    staged: [bool; FILES.len()],
    query: String,
}

struct Preview {
    view: View,
    sidebar: f32,
    lower: f32,
    files: f32,
    staged_height: f32,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            view: View {
                row: 0,
                file: 3,
                files_only: false,
                refs: true,
                jump: false,
                open: [true, true, true, false],
                staged: [true, true, false, false, false, false, false],
                query: String::new(),
            },
            sidebar: 202.,
            lower: 327.,
            files: 500.,
            staged_height: 108.,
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

impl App for Preview {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let state = &mut self.view;
        chrome::top(ui, state);
        ui.resizable(&mut self.sidebar)
            .min(170)
            .max(340)
            .min_rest(660)
            .first(|ui| chrome::sidebar(ui, state))
            .second(|ui| {
                if state.files_only {
                    changes::show(ui, state, &mut self.files, &mut self.staged_height);
                } else {
                    ui.resizable(&mut self.lower)
                        .vertical()
                        .size_second()
                        .min(190)
                        .min_rest(165)
                        .first(|ui| history::show(ui, state))
                        .second(|ui| {
                            changes::show(ui, state, &mut self.files, &mut self.staged_height)
                        });
                }
            });
        rule(ui);
        ui.row()
            .w_fill()
            .h(25)
            .px(12)
            .gap(7)
            .text_size(12)
            .bg(PANEL)
            .text_color(MUTED)
            .children(|ui| {
                ui.icon(I::GitBranch).size(14);
                ui.text("master");
                ui.column().w(1).h(13).mx(4).bg(LINE).children(|_| {});
                if state.row == 0 {
                    let count = state.staged.iter().filter(|&&x| x).count();
                    ui.text(format_args!(
                        "已暂存 {count}    未暂存 {}",
                        FILES.len() - count
                    ));
                } else {
                    ui.text(format_args!("历史提交 {}  ·  只读", LOG[state.row].id));
                }
                ui.spacer();
                ui.text("TapTap");
            });
    }
}

fn snapshot(path: &std::ffi::OsStr, committed: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut app = Preview::default();
    if committed {
        app.view.row = 3;
    }
    let mut context = cpui::Context::new(theme());
    let mut target = cpui::Offscreen::new(1512., 942., 1.)?;
    for _ in 0..3 {
        context.frame(&mut target, &mut app);
    }
    let shot = target.snapshot();
    let mut png = png::Encoder::new(std::fs::File::create(path)?, shot.width, shot.height);
    png.set_color(png::ColorType::Rgb);
    png.set_depth(png::BitDepth::Eight);
    let rgb: Vec<_> = shot
        .pixels
        .iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
        .collect();
    let mut encoder = png.write_header()?;
    encoder.write_image_data(&rgb)?;
    encoder.finish()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    if let Some(mode) = args.next() {
        if mode != "--snapshot" && mode != "--history" {
            return Err("用法: gittools-preview [--snapshot|--history 输出.png]".into());
        }
        return snapshot(&args.next().ok_or("请指定输出文件名")?, mode == "--history");
    }
    let options = Options::new("GitTools  ·  TapTap  ·  界面预览")
        .theme(theme())
        .size(1390, 860)
        .min_size(960, 620);
    cpui::run(options, Preview::default())?;
    Ok(())
}
