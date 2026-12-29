use super::*;
use git::{ConflictOp, ConflictPreview, Resolution};
use state::Leave;

pub(super) const HEADER_HEIGHT: f32 = 48.;

pub struct Editor {
    pub preview: ConflictPreview,
    saved: Vec<Resolution>,
    expanded: Vec<bool>,
    current: usize,
    pending: usize,
    rebuild: bool,
    pub(in crate::ui) jump: bool,
}

impl Editor {
    pub fn read(git: &Git, status: &git::Status, path: &str) -> git::Result<(Box<Self>, Patch)> {
        let preview = git.conflict_preview(status, path)?;
        let count = preview.blocks.len();
        let editor = Box::new(Self {
            preview,
            saved: vec![Resolution::Pending; count],
            expanded: vec![false; count],
            current: 0,
            pending: count,
            rebuild: false,
            jump: count > 0,
        });
        let patch = match count {
            0 => git.conflict_diff(path, status.unmerged[path].both_sides())?,
            _ => editor.patch(&git.settings),
        };
        Ok((editor, patch))
    }

    fn dirty(&self) -> bool {
        self.preview
            .blocks
            .iter()
            .zip(&self.saved)
            .any(|(b, saved)| b.resolution != *saved)
    }

    pub fn saved(&mut self, preview: ConflictPreview) {
        self.preview = preview;
        for (saved, block) in self.saved.iter_mut().zip(&self.preview.blocks) {
            *saved = block.resolution;
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.pending == 0
    }

    fn reset(&mut self) {
        for (block, &saved) in self.preview.blocks.iter_mut().zip(&self.saved) {
            block.resolution = saved;
        }
        self.pending = self
            .saved
            .iter()
            .filter(|r| **r == Resolution::Pending)
            .count();
        self.current = self
            .saved
            .iter()
            .position(|r| *r == Resolution::Pending)
            .unwrap_or(0);
        self.rebuild = true;
        self.jump = true;
    }

    pub fn patch(&self, settings: &Settings) -> Patch {
        let mut patch = Patch::default();
        let context = settings.context;
        let mut pos = 0;
        let mut old = 1;
        let mut new = 1;
        for i in 0..=self.preview.blocks.len() {
            let block = self.preview.blocks.get(i);
            let end = block.map_or(self.preview.text.len(), |b| b.range.start);
            let lines: Vec<_> = self.preview.text[pos..end]
                .trim_start_matches('\u{feff}')
                .lines()
                .collect();
            let head = match i {
                0 => 0,
                _ => context.min(lines.len()),
            };
            let tail = match block {
                Some(_) => lines.len().saturating_sub(context).max(head),
                None => lines.len(),
            };
            for n in (0..head).chain(tail..lines.len()) {
                if n == tail && tail > head && i > 0 {
                    patch.lines.push(git::Line {
                        old: None,
                        new: None,
                        kind: '~',
                        text: format!("省略 {} 行", tail - head),
                    });
                }
                push_line(&mut patch, ' ', Some(old + n), Some(new + n), lines[n]);
            }
            old += lines.len();
            new += lines.len();
            let Some(block) = block else { break };
            pos = block.range.end;
            let visible = |b: &u8| *b == b'\n' || !b.is_ascii_whitespace();
            let only_spaces = settings.ignore_space
                && block.resolution == Resolution::Pending
                && block
                    .current
                    .bytes()
                    .filter(visible)
                    .eq(block.incoming.bytes().filter(visible));
            patch.headers.push(patch.lines.len());
            patch.lines.push(git::Line {
                old: None,
                new: None,
                kind: '!',
                text: format!("{} ↔ {}", block.current_label, block.incoming_label),
            });
            if self.expanded[i]
                && let Some(base) = &block.base
            {
                for line in base.lines() {
                    push_line(&mut patch, '|', None, None, line);
                }
            }
            if only_spaces {
                for line in block.current.lines() {
                    push_line(&mut patch, ' ', Some(old), Some(new), line);
                    old += 1;
                    new += 1;
                }
                continue;
            }
            for line in block.current.lines() {
                if block.resolution != Resolution::Incoming {
                    push_line(&mut patch, '<', Some(old), None, line);
                }
                old += 1;
            }
            for line in block.incoming.lines() {
                if block.resolution != Resolution::Current {
                    push_line(&mut patch, '>', None, Some(new), line);
                }
                new += 1;
            }
        }
        patch
    }

    pub(super) fn jump_row(&mut self, patch: &Patch) -> Option<usize> {
        if self.rebuild || !self.jump {
            return None;
        }
        self.jump = false;
        Some(patch.headers[self.current])
    }

    fn navigate(&mut self, backwards: bool) {
        let len = self.preview.blocks.len();
        for step in 1..=len {
            let offset = match backwards {
                true => len - step,
                false => step,
            };
            let i = (self.current + offset) % len;
            if self.preview.blocks[i].resolution == Resolution::Pending {
                self.current = i;
                self.jump = true;
                return;
            }
        }
    }

    pub(super) fn navigation(&mut self, ui: &mut Ui<'_>) {
        let palette = colors(ui);
        ui.text(format_args!("剩余 {}/{}", self.pending, self.saved.len()))
            .text_size(12)
            .text_color(match self.pending {
                0 => palette.teal,
                _ => palette.red,
            });
        for (icon, label, backwards) in [
            (I::ArrowUp, "上一个冲突", true),
            (I::ArrowDown, "下一个冲突", false),
        ] {
            if ui
                .button(label)
                .icon(icon)
                .icon_only()
                .small()
                .ghost()
                .tooltip(label)
                .disabled(self.ready())
                .clicked()
            {
                self.navigate(backwards);
            }
        }
    }

    pub(super) fn header(&mut self, ui: &mut Ui<'_>, patch: &Patch, row: usize) {
        let palette = colors(ui);
        let i = patch.headers.binary_search(&row).unwrap();
        let block = &self.preview.blocks[i];
        let mut result = None;
        ui.row()
            .w_fill()
            .h(26)
            .px(4)
            .gap(3)
            .bg(palette.panel)
            .children(|ui| {
                if block.resolution == Resolution::Pending {
                    for (label, choice, color) in [
                        ("保留当前", Resolution::Current, palette.teal),
                        ("保留传入", Resolution::Incoming, palette.blue),
                        ("保留双方", Resolution::Both, palette.ink),
                    ] {
                        let theme = Theme {
                            foreground: color,
                            ..ui.theme()
                        };
                        if ui.with_theme(theme, |ui| ui.button(label).small().ghost().clicked()) {
                            result = Some(choice);
                        }
                    }
                    if block.base.is_some()
                        && ui
                            .button(match self.expanded[i] {
                                true => "收起共同祖先",
                                false => "查看共同祖先",
                            })
                            .ghost()
                            .small()
                            .clicked()
                    {
                        self.expanded[i] = !self.expanded[i];
                        self.rebuild = true;
                    }
                    return;
                }
                let (label, color) = match block.resolution {
                    Resolution::Current => ("已保留当前", palette.teal),
                    Resolution::Incoming => ("已保留传入", palette.blue),
                    Resolution::Both => ("已保留双方", palette.ink),
                    Resolution::Pending => unreachable!(),
                };
                ui.text(label).text_color(color).text_size(12).w_fill();
                if ui.button("撤销").icon(I::Undo).small().ghost().clicked() {
                    result = Some(Resolution::Pending);
                }
            });
        ui.row().w_fill().h(22).gap(0).children(|ui| {
            for (label, name, bg, color) in [
                ("当前", &block.current_label, palette.addition, palette.teal),
                ("传入", &block.incoming_label, palette.hover, palette.blue),
            ] {
                ui.row().fill().px(6).bg(bg.mix(color, 0.1)).children(|ui| {
                    ui.text(format_args!("{label}  {name}"))
                        .text_size(11)
                        .text_color(color)
                        .w_fill()
                        .truncate();
                });
            }
        });
        if let Some(resolution) = result {
            self.preview.blocks[i].resolution = resolution;
            self.current = i;
            self.expanded[i] = false;
            self.rebuild = true;
            self.jump = true;
            if resolution == Resolution::Pending {
                self.pending += 1;
                return;
            }
            self.pending -= 1;
            self.navigate(false);
        }
    }
}

fn push_line(patch: &mut Patch, kind: char, old: Option<usize>, new: Option<usize>, text: &str) {
    let text = text.replace('\t', "    ");
    patch.max_width = patch.max_width.max(text.chars().count());
    patch.lines.push(git::Line {
        old,
        new,
        kind,
        text,
    });
}

pub(super) fn footer(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    let path = s.selected_file().unwrap().path.clone();
    let mut save = None;
    let mut op = None;
    let Some(stages) = s
        .repo
        .status
        .unmerged
        .get(&path)
        .filter(|stages| stages.supported())
    else {
        return;
    };
    if s.patch.note == "读取差异…" {
        return;
    }
    rule(ui);
    ui.row()
        .w_fill()
        .h(32)
        .px(6)
        .gap(5)
        .bg(palette.bar)
        .children(|ui| {
            if let Some(side) = stages.deleted_side() {
                let (label, keep) = match side {
                    ConflictOp::Ours => ("当前已删除", ConflictOp::Theirs),
                    _ => ("传入已删除", ConflictOp::Ours),
                };
                ui.text(label).text_size(12).w_fill().truncate();
                if ui.button("保留文件").small().outline().clicked() {
                    op = Some(match s.conflict.is_some() {
                        true => ConflictOp::Resolve,
                        false => keep,
                    });
                }
                if ui.button("删除文件").small().danger().clicked() {
                    op = Some(side);
                }
                return;
            }
            let Some(editor) = &mut s.conflict else {
                ui.spacer();
                if ui.button("保留当前").small().outline().clicked() {
                    op = Some(ConflictOp::Ours);
                }
                if ui.button("保留传入").small().outline().clicked() {
                    op = Some(ConflictOp::Theirs);
                }
                return;
            };
            let total = editor.saved.len();
            let label = match total {
                0 => "无冲突标记".to_owned(),
                _ => format!("已解决 {}/{total}", total - editor.pending),
            };
            ui.text(label)
                .text_size(11)
                .text_color(palette.muted)
                .w_fill()
                .truncate();
            if total != 0 {
                let dirty = editor.dirty();
                if ui.button("重置").small().ghost().disabled(!dirty).clicked() {
                    editor.reset();
                }
                if ui
                    .button("保存")
                    .small()
                    .outline()
                    .disabled(!dirty)
                    .clicked()
                {
                    save = Some(false);
                }
            }
            if ui
                .button("完成解决并暂存")
                .small()
                .primary()
                .disabled(!editor.ready())
                .clicked()
            {
                save = Some(true);
            }
        });
    if let Some(editor) = &mut s.conflict
        && editor.rebuild
    {
        s.patch = editor.patch(&s.settings);
        editor.rebuild = false;
        ui.request_repaint();
    }
    if let Some(op) = op {
        s.request(Job::InspectConflict(s.repo.status.clone(), path, op));
    }
    if let Some(stage) = save {
        s.save_conflict(stage);
    }
}

impl State {
    pub fn conflict_dirty(&self) -> bool {
        self.conflict.as_ref().is_some_and(|editor| editor.dirty())
    }

    pub fn set_conflict(&mut self, result: git::Result<(Box<Editor>, Patch)>) {
        match result {
            Ok((editor, patch)) => {
                self.conflict = Some(editor);
                self.patch = patch;
            }
            Err(message) => {
                self.conflict = None;
                self.patch = Patch::note(&message);
            }
        }
    }

    pub fn save_conflict(&mut self, stage: bool) {
        let editor = self.conflict.as_ref().unwrap();
        self.request(Job::SaveConflict(Box::new(editor.preview.clone()), stage));
    }

    pub fn continue_leave(&mut self, ui: &mut Ui<'_>, tabs: &mut Tabs) {
        match self.leave.take() {
            Some(Leave::Choose(source, i)) => self.choose(source, i),
            Some(Leave::Select(commit)) => self.select(commit),
            Some(Leave::Search) => self.show_search(),
            Some(Leave::Job(job)) => self.request(*job),
            Some(Leave::Tab(i)) => tabs.next = Some(i),
            Some(Leave::Workspace(i)) => tabs.workspaces.next = Some(i),
            Some(Leave::Close) => self.close_tab = true,
            Some(Leave::Exit) => ui.request_close(),
            None => return,
        }
        ui.request_repaint();
    }

    pub fn leave_dialog(&mut self, ui: &mut Ui<'_>, tabs: &mut Tabs) {
        if self.leave.is_none() || self.writing() {
            return;
        }
        let key = "leave-conflict";
        if !ui.is_dialog_open(key) {
            ui.open_dialog(key);
        }
        let editor = self.conflict.as_mut().unwrap();
        let mut discard = false;
        let mut save = false;
        ui.dialog(key).title("保存冲突处理结果？").children(|ui| {
            ui.text(editor.preview.path()).w_fill().selectable();
            ui.text("保存会写入工作区，未解决的冲突将保留原标记。")
                .w_fill();
            ui.row().w_fill().gap(8).justify_end().children(|ui| {
                discard = ui.button("放弃").outline().clicked();
                let cancel = ui.button("取消").outline().clicked();
                save = ui.button("保存").primary().clicked();
                if discard || cancel || save {
                    ui.close_dialog(key);
                }
            });
        });
        if discard {
            editor.reset();
            self.patch = editor.patch(&self.settings);
            editor.rebuild = false;
            self.continue_leave(ui, tabs);
            return;
        }
        if save {
            self.save_conflict(false);
            return;
        }
        if !ui.is_dialog_open(key) {
            self.leave = None;
        }
    }
}
