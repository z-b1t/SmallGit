use super::*;

// The active state stays in Desktop so the workspace can borrow it independently
// of the tab strip. Inactive states retain their draft, filters and selection.
#[derive(Default)]
pub struct Tabs {
    other: Vec<State>,
    active: usize,
    next: Option<usize>,
    close: Option<usize>,
}

impl Tabs {
    fn at<'a>(&'a self, current: &'a State, i: usize) -> &'a State {
        match i.cmp(&self.active) {
            std::cmp::Ordering::Equal => current,
            std::cmp::Ordering::Less => &self.other[i],
            std::cmp::Ordering::Greater => &self.other[i - 1],
        }
    }
    fn switch(&mut self, current: &mut State, to: usize) {
        if self.active != to {
            let next = self
                .other
                .remove(if to < self.active { to } else { to - 1 });
            let previous = std::mem::replace(current, next);
            let position = if to < self.active {
                self.active - 1
            } else {
                self.active
            };
            self.other.insert(position, previous);
            self.active = to;
        }
        current.refresh();
    }
    pub fn open(&mut self, current: &mut State, repo: Repo) {
        if current.ready() {
            if let Some(i) = (0..=self.other.len()).find(|&i| {
                let path = &self.at(current, i).repo.root;
                path == &repo.root
                    || (cfg!(windows)
                        && path
                            .to_string_lossy()
                            .eq_ignore_ascii_case(&repo.root.to_string_lossy()))
            }) {
                self.switch(current, i);
                return;
            }
            self.other.insert(self.active, std::mem::take(current));
            self.active = self.other.len();
        }
        current.install(repo, Focus::New);
    }
    fn remove(&mut self, current: &mut State, i: usize) {
        if i != self.active {
            self.other.remove(if i < self.active { i } else { i - 1 });
            if i < self.active {
                self.active -= 1;
            }
        } else if self.other.is_empty() {
            *current = State::default();
        } else {
            self.active = i.min(self.other.len() - 1);
            *current = self.other.remove(self.active);
            current.refresh();
        }
    }
    pub fn finish(&mut self, ui: &mut Ui<'_>, current: &mut State) {
        if current.close_tab {
            current.close_tab = false;
            self.close = Some(self.active);
        }
        if !current.locked()
            && let Some(to) = self.next.take()
            && to != self.active
        {
            self.switch(current, to);
        }
        if let Some(i) = self.close {
            let target = self.at(current, i);
            if target.draft.is_empty() {
                self.close = None;
                self.remove(current, i);
                return;
            }
            if !ui.is_dialog_open("close-tab") {
                ui.open_dialog("close-tab");
            }
            let mut confirmed = false;
            ui.dialog("close-tab").title("关闭仓库").children(|ui| {
                ui.text(format_args!(
                    "{} 的提交说明草稿尚未保存，关闭后将丢失。工作区文件会保留。",
                    target.repo.name()
                ))
                .w_fill();
                confirmed = dialogs::buttons(ui, "close-tab", "关闭仓库", false);
            });
            if !ui.is_dialog_open("close-tab") {
                self.close = None;
            }
            if confirmed {
                self.close = None;
                self.remove(current, i);
            }
        }
    }
    pub fn strip(&mut self, ui: &mut Ui<'_>, current: &mut State) {
        let count = self.other.len() + 1;
        let visible = (((ui.window_size().0 - 100.) / 138.) as usize)
            .max(1)
            .min(count);
        let first = (self.active + 1).saturating_sub(visible);
        let width = ((ui.window_size().0 - 100.) / visible as f32).min(204.);
        ui.row()
            .h(30)
            .w_fill()
            .px(9)
            .gap(4)
            .bg(HEADER)
            .children(|ui| {
                for i in first..first + visible {
                    let active = i == self.active;
                    let repo = &self.at(current, i).repo;
                    let color = if active { INK } else { WHITE };
                    let mut close = false;
                    let mut switch = false;
                    ui.row()
                        .h(28)
                        .w(width - 4.)
                        .self_end()
                        .px(7)
                        .gap(3)
                        .bg(if active {
                            PANEL
                        } else {
                            HEADER.mix(WHITE, 0.10)
                        })
                        .rounded_t(4)
                        .children(|ui| {
                            let (_, tab) = ui.row().fill().gap(7).children_with_response(|ui| {
                                ui.icon(I::FolderOpen).size(15).text_color(if active {
                                    BLUE
                                } else {
                                    WHITE
                                });
                                ui.text(repo.name())
                                    .font_semibold()
                                    .text_color(color)
                                    .w_fill()
                                    .truncate();
                            });
                            switch = tab.clicked();
                            let (_, x) = ui
                                .row()
                                .size(18, 18)
                                .center()
                                .rounded(3)
                                .hover(|r| r.bg(if active { LINE } else { BLUE }))
                                .children_with_response(|ui| {
                                    ui.icon(I::Close).size(13).text_color(color);
                                });
                            close = x.clicked();
                        });
                    if switch {
                        self.next = Some(i);
                    }
                    if close {
                        self.close = Some(i);
                    }
                }
                let (_, add) = ui
                    .row()
                    .size(24, 24)
                    .center()
                    .rounded(3)
                    .hover(|s| s.bg(BLUE))
                    .children_with_response(|ui| {
                        ui.icon(I::Plus).size(18).text_color(WHITE);
                    });
                if add.clicked() {
                    chrome::browse(ui, current);
                }
                if visible < count {
                    let (_, more) = ui
                        .row()
                        .size(26, 24)
                        .center()
                        .rounded(3)
                        .hover(|s| s.bg(BLUE))
                        .children_with_response(|ui| {
                            ui.icon(I::ChevronDown).size(16).text_color(WHITE);
                        });
                    ui.dropdown_menu(&more).children(|ui| {
                        for i in 0..count {
                            if ui
                                .menu_item(self.at(current, i).repo.root.display())
                                .clicked()
                            {
                                self.next = Some(i);
                            }
                        }
                    });
                }
            });
    }
}
