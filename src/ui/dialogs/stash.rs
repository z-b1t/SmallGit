use super::*;
use git::StashScope;

#[derive(Default)]
pub(super) struct Form {
    limited: bool,
    keep_index: bool,
    untracked: bool,
    all: bool,
    selected: Vec<File>,
}

pub fn open_stash(ui: &mut Ui<'_>, s: &mut State) {
    let mut form = Form::default();
    let status = &s.repo.status;
    if status.staged.is_empty()
        && let Some((Source::Work, i)) = s.selected
    {
        let mut indices = s.editor.marked.clone();
        indices.insert(i);
        form.selected = indices
            .into_iter()
            .filter_map(|i| status.work.get(i).cloned())
            .collect();
    }
    s.forms.stash = form;
    ui.open_dialog("stash");
}

pub(super) fn show(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    if !ui.is_dialog_open("stash") {
        s.forms.stash = Form::default();
        return;
    }
    panel(ui, "stash", "是否贮藏变更？", 350., |ui| {
        let locked = s.locked();
        let status = &s.repo.status;
        let form = &mut s.forms.stash;
        let staged = !status.staged.is_empty();
        let compact = Theme {
            font_size: 12.,
            control_height: 24.,
            ..ui.theme()
        };
        let go = ui.with_theme(compact, |ui| {
            ui.column().w_fill().gap(5).children(|ui| {
                ui.text("贮藏后会从工作区移走相应改动，可在左侧贮藏列表中恢复。你可以输入一条说明来描述本次贮藏。").w_fill();
                ui.text_input(&mut s.forms.stash_message)
                    .autofocus()
                    .aria_label("贮藏说明")
                    .w_fill();
                ui.column().w_fill().gap(1).children(|ui| {
                    ui.row().gap(4).children(|ui| {
                        ui.checkbox(&mut form.limited, "已暂存文件 / 选中的文件")
                            .disabled(!staged && form.selected.is_empty());
                        ui.icon(I::Info).size(14).text_color(palette.muted)
                            .tooltip("优先贮藏已暂存的更改。没有暂存内容时，仅贮藏未暂存列表中选中的文件。");
                    });
                    if form.limited {
                        form.keep_index = false;
                        form.untracked = false;
                        form.all = false;
                    }
                    ui.checkbox(&mut form.keep_index, "保留暂存的更改")
                        .disabled(form.limited || !staged);
                    let mut include_untracked = form.all || form.untracked;
                    if ui.checkbox(&mut include_untracked, "未跟踪的文件")
                        .disabled(form.limited || form.all)
                        .changed()
                    {
                        form.untracked = include_untracked;
                    }
                    ui.checkbox(&mut form.all, "所有").disabled(form.limited);
                    if form.all {
                        ui.text("「所有」也会贮藏并移走未跟踪和被忽略的文件。").w_fill().text_color(palette.red);
                    } else if form.limited {
                        let (what, n) = if staged {
                            ("已暂存", status.staged.len())
                        } else {
                            ("选中", form.selected.len())
                        };
                        ui.text(format_args!("仅贮藏{what}的 {n} 个文件。")).muted();
                    }
                });
                let untracked = form.untracked
                    || (form.limited && form.selected.iter().any(|f| f.code == '?'));
                let blocker = status.stash_blocker(untracked, form.all);
                if let Some(reason) = blocker {
                    ui.text(reason).w_fill().text_color(palette.red);
                }
                ui.row().w_fill().gap(6).justify_end().children(|ui| {
                    actions(ui, "stash", "确定", locked || blocker.is_some())
                })
            })
        });
        if go {
            let scope = if !form.limited {
                StashScope::Work {
                    keep_index: form.keep_index,
                    untracked: form.untracked,
                    all: form.all,
                }
            } else if staged {
                StashScope::Staged(status.index.clone())
            } else {
                StashScope::Selected(std::mem::take(&mut form.selected))
            };
            ui.close_dialog("stash");
            s.open[3] = true;
            s.request(Job::Write(Action::StashWithOptions {
                message: s.forms.stash_message.clone(),
                scope,
            }));
        }
    });
}
