use super::*;
use cpui::{Align, Scrollbar};
use std::ops::Range;

struct Block {
    rows: [Range<usize>; 2],
    top: f32,
    bottom: f32,
    kind: char,
}

fn blocks(patch: &Patch) -> Vec<Block> {
    let lines = &patch.lines;
    let mut blocks = Vec::new();
    let mut top = 0.;
    let mut i = 0;
    while i < lines.len() {
        let start = i;
        let kind = lines[i].kind;
        let rows = match kind {
            '-' | '+' | '<' | '>' => {
                while i < lines.len() && matches!(lines[i].kind, '-' | '<' | '\\') {
                    i += 1;
                }
                let mid = i;
                while i < lines.len() && matches!(lines[i].kind, '+' | '>' | '\\') {
                    i += 1;
                }
                [start..mid, mid..i]
            }
            _ => {
                i += 1;
                while kind == ' ' && i < lines.len() && matches!(lines[i].kind, ' ' | '\\') {
                    i += 1;
                }
                [start..i, start..i]
            }
        };
        let bottom = top
            + match kind {
                '@' => 26.,
                '!' => conflict::HEADER_HEIGHT,
                _ => rows[0].len().max(rows[1].len()) as f32 * LINE_HEIGHT,
            };
        blocks.push(Block {
            rows,
            top,
            bottom,
            kind,
        });
        top = bottom;
    }
    blocks
}

fn header(ui: &mut Ui<'_>, patch: &Patch, i: usize) {
    let next = patch.lines.get(i + 1);
    let previous = i.checked_sub(1).map(|n| &patch.lines[n]);
    let gap = next
        .and_then(|l| l.old)
        .map(|n| n.saturating_sub(previous.and_then(|l| l.old).unwrap_or(0) + 1))
        .unwrap_or(0);
    let label = match gap {
        0 => "修改前".to_owned(),
        _ => format!("{gap} 行未更改"),
    };
    let palette = colors(ui);
    ui.text(label)
        .text_size(11)
        .text_color(palette.muted)
        .truncate();
}

struct Pane<'a> {
    file: &'a File,
    patch: &'a Patch,
    source: Option<&'a Source>,
    editor: &'a composer::Editor,
    side: usize,
    x: f32,
    cell: f32,
    width: f32,
    full_width: f32,
}

impl Pane<'_> {
    fn line(&self, ui: &mut Ui<'_>, i: usize, y: f32) {
        let palette = colors(ui);
        let line = &self.patch.lines[i];
        ui.row()
            .w_fill()
            .h(LINE_HEIGHT)
            .gap(0)
            .offset(0, y)
            .font(CODE_FONT)
            .text_size(CODE_SIZE)
            .line_height(LINE_HEIGHT)
            .text_color(palette.code)
            .children(|ui| {
                if !self.editor.hide_numbers {
                    let number = [line.old, line.new][self.side];
                    ui.text(number.map(|n| n.to_string()).unwrap_or_default())
                        .text_color(palette.gutter)
                        .text_align(Align::End)
                        .w(NUMBER_WIDTH)
                        .mr(4);
                }
                ui.stack().fill().overflow_hidden().children(|ui| {
                    let (text, skip) = visible_text(&line.text, self.x, self.cell, self.width);
                    ui.column()
                        .w(self.full_width)
                        .h_fill()
                        .offset(-self.x, 0)
                        .children(|ui| {
                            code_line(ui, None, line.kind, text, !self.editor.hide_spaces, skip);
                        });
                });
            });
    }

    fn show(&self, ui: &mut Ui<'_>, blocks: &[Block], offset: f32, height: f32) -> Option<Action> {
        let palette = colors(ui);
        let side = self.side;
        let mut action = None;
        let start = blocks.partition_point(|b| b.bottom < offset);
        for block in &blocks[start..] {
            let top = block.top - offset;
            if top >= height {
                break;
            }
            let rows = &block.rows[side];
            if block.kind == '!' {
                continue;
            }
            if block.kind == '@' {
                let op = ui.key(rows.start, |ui| {
                    ui.row()
                        .w_fill()
                        .h(26)
                        .offset(0, top)
                        .px(4)
                        .gap(4)
                        .bg(palette.bar)
                        .children(|ui| {
                            if side == 0 {
                                header(ui, self.patch, rows.start);
                                return None;
                            }
                            hunk_controls(ui, self.file, self.patch, rows.start, self.source)
                        })
                });
                action = op.or(action);
                continue;
            }
            let bottom = block.bottom - offset;
            let end = top + rows.len() as f32 * LINE_HEIGHT;
            if end < bottom {
                ui.row()
                    .w_fill()
                    .h(bottom - end)
                    .offset(0, end)
                    .bg(palette.surface)
                    .children(|_| {});
            }
            let first = (-top / LINE_HEIGHT) as usize;
            let last = ((height - top) / LINE_HEIGHT).ceil() as usize;
            for n in first..last.min(rows.len()) {
                let i = rows.start + n;
                ui.key(i, |ui| self.line(ui, i, top + n as f32 * LINE_HEIGHT));
            }
        }
        action
    }
}

pub(super) fn show(
    ui: &mut Ui<'_>,
    file: &File,
    patch: &Patch,
    editor: &composer::Editor,
    source: Option<&Source>,
    mut conflict: Option<&mut conflict::Editor>,
) -> Option<Action> {
    let palette = colors(ui);
    let font = Font::new(CODE_FONT, ui.theme().text_size(CODE_SIZE));
    let cell = ui.font_system().metrics(font).cell;
    let width = ui.available_width() - SCROLLBAR;
    let pane = (width - 1.) * 0.5;
    let gutter = match editor.hide_numbers {
        true => 0.,
        false => NUMBER_WIDTH + 4.,
    };
    let code_width = pane - gutter;
    let full_width = ((patch.max_width + 5) as f32 * cell).max(code_width);
    let previous = ui.local("split-scroll", || None::<cpui::Response>);
    let mut jump = None;
    let (action, area) = ui
        .scroll()
        .both_axes()
        .fill()
        .scrollbar(Scrollbar::Auto)
        .scrollbar_gutter()
        .children_with_response(|ui| {
            let area = previous?;
            let y = ui.scroll_metrics(&area)?;
            let scale = ui.scale_factor();
            let snap = |px: f32| (px * scale).round() / scale;
            let x = snap(ui.scroll_offset_x(&area));
            let blocks = blocks(patch);
            let height = blocks
                .last()
                .map_or(y.viewport, |block| block.bottom.max(y.viewport));
            let column = |ui: &mut Ui<'_>, side| {
                let view = Pane {
                    file,
                    patch,
                    source,
                    editor,
                    side,
                    cell,
                    x,
                    width: code_width,
                    full_width,
                };
                ui.stack()
                    .w(pane)
                    .h_fill()
                    .overflow_hidden()
                    .children(|ui| view.show(ui, &blocks, y.offset, y.viewport))
            };
            ui.stack()
                .size(width + full_width - code_width, height)
                .children(|ui| {
                    let action = ui
                        .row()
                        .size(width, y.viewport)
                        .offset(x, snap(y.offset))
                        .gap(0)
                        .children(|ui| {
                            column(ui, 0);
                            ui.column()
                                .w(1)
                                .h_fill()
                                .bg(palette.divider)
                                .children(|_| {});
                            column(ui, 1)
                        });
                    if let Some(editor) = conflict.as_deref_mut() {
                        if let Some(row) = editor.jump_row(patch) {
                            let i = blocks.partition_point(|b| b.rows[0].start < row);
                            jump = Some((blocks[i].top - LINE_HEIGHT).max(0.));
                        }
                        let start = blocks.partition_point(|b| b.bottom < y.offset);
                        for b in &blocks[start..] {
                            if b.top >= y.offset + y.viewport {
                                break;
                            }
                            if b.kind != '!' {
                                continue;
                            }
                            let row = b.rows[0].start;
                            ui.key(("conflict", row), |ui| {
                                ui.column()
                                    .size(width, conflict::HEADER_HEIGHT)
                                    .offset(x, b.top)
                                    .gap(0)
                                    .children(|ui| editor.header(ui, patch, row));
                            });
                        }
                    }
                    action
                })
        });
    if previous.is_none() {
        ui.local_mut("split-scroll", || None, |v| *v = Some(area));
        ui.request_repaint();
    }
    ui.scroll_viewport(&area);
    if let Some(top) = jump {
        ui.set_scroll_offset(&area, top);
        ui.set_scroll_offset_x(&area, 0.);
    }
    action
}
