//! What each new agent knows: the facts the agents propose, those the user kept, the
//! instructions and the shared files.

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_core::project_memory::{Fact, FactProposal, ProjectMemory};
use jiff::Timestamp;

use super::{Open, change, guide, loading, parts, simply};
use crate::app::Shell;
use honeypot_client::project_sheet::SheetChange;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::project_sheet::{signed, size_words};

/// The largest file the service takes.
const MAX_FILE: u64 = 20 * 1024 * 1024;

/// Which fact is being written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Of {
    New,
    Kept(String),
    /// One an agent proposes: saving keeps it.
    Proposed(String),
}

pub(super) struct FactEdit {
    of: Of,
    before: String,
    input: Entity<TextareaState>,
}

impl FactEdit {
    pub(super) fn changed(&self, cx: &App) -> bool {
        self.input.read(cx).value().trim() != self.before.trim()
    }
}

/// Starts to write a fact, in place.
pub(super) fn write(
    shell: &mut Shell,
    of: Of,
    before: String,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    // The words of another fact are not saved yet: they stay, and the keyboard goes to them.
    let edit = shell.sheets.open.as_ref().and_then(|o| o.fact.as_ref());
    if let Some(edit) = edit.filter(|edit| edit.changed(cx)) {
        let input = edit.input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        return;
    }
    let text = before.clone();
    let input = cx.new(|cx| {
        let mut input = TextareaState::new(window, cx)
            .auto_grow(1, 5)
            .submit_on_enter(true)
            .placeholder(tr("ui.sheet.memory.placeholder"));
        input.set_value(text, window, cx);
        input
    });
    cx.subscribe_in(
        &input,
        window,
        |shell: &mut Shell, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { shift: false, .. } => save(shell, window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        },
    )
    .detach();
    input.update(cx, |input, cx| input.focus(window, cx));
    if let Some(open) = shell.sheets.open.as_mut() {
        open.fact = Some(FactEdit { of, before, input });
    }
    cx.notify();
}

fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(edit) = shell.sheets.open.as_ref().and_then(|o| o.fact.as_ref()) else {
        return;
    };
    let text = edit.input.read(cx).value().trim().to_owned();
    if text.is_empty() {
        return;
    }
    let what = match edit.of.clone() {
        Of::New => SheetChange::AddFact(text),
        Of::Kept(id) => SheetChange::EditFact { id, text },
        Of::Proposed(id) => SheetChange::KeepProposal {
            id,
            text: Some(text),
        },
    };
    let sent = edit.input.entity_id();
    // Refused, the words stay in the field. Another one may be open by now: it stays.
    change(shell, what, window, cx, move |shell, _, _, cx| {
        if let Some(open) = shell.sheets.open.as_mut() {
            open.fact.take_if(|edit| edit.input.entity_id() == sent);
        }
        cx.notify();
    });
}

fn field(open: &Open, edit: &FactEdit, cx: &mut Context<Shell>) -> Div {
    let empty = edit.input.read(cx).value().trim().is_empty();
    let label = match edit.of {
        Of::Proposed(_) => "ui.sheet.memory.keep",
        _ => "ui.sheet.save",
    };
    let save = card_button(button("sheet-fact-save", tr(label), BtnKind::Primary));
    let cancel = card_button(button(
        "sheet-fact-cancel",
        tr("ui.sheet.cancel"),
        BtnKind::Secondary,
    ))
    .on_click(cx.listener(|this, _, _, cx| {
        if let Some(open) = this.sheets.open.as_mut() {
            open.fact = None;
        }
        cx.notify();
    }));
    let field = Textarea::new(&edit.input).aria_label(tr("ui.sheet.memory.placeholder"));
    parts::line(matches!(edit.of, Of::Proposed(_)))
        .child(div().flex_1().min_w(px(240.)).child(field))
        .child(parts::buttons().child(cancel).child(parts::when_free(
            save,
            open.busy || empty,
            cx.listener(|this, _, window, cx| self::save(this, window, cx)),
        )))
}

pub(super) fn render(open: &Open, cx: &mut Context<Shell>) -> Div {
    let Some(memory) = open.said.memory.as_ref() else {
        return loading();
    };
    div()
        .child(
            div()
                .max_w(px(680.))
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr("ui.sheet.memory.lead")),
        )
        .children(proposals(open, cx))
        .child(facts(open, memory, cx))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_4()
                .child(guide::render(open, cx).flex_1().min_w(px(280.)))
                .when(open.guide.is_none(), |row| {
                    row.child(files(open, memory, cx).flex_1().min_w(px(280.)))
                }),
        )
        .when(open.guide.is_some(), |page| {
            page.child(files(open, memory, cx))
        })
}

fn proposals(open: &Open, cx: &mut Context<Shell>) -> Option<Div> {
    let waiting: Vec<&FactProposal> = open.said.to_check().collect();
    if waiting.is_empty() && open.refused.is_none() {
        return None;
    }
    let title = trn("ui.sheet.memory.to_check", waiting.len());
    let mut part = parts::part(parts::title(title));
    for proposal in waiting {
        let edit = open.fact.as_ref();
        let edit = edit.filter(|e| e.of == Of::Proposed(proposal.id.clone()));
        part = part.child(match edit {
            Some(edit) => field(open, edit, cx),
            None => proposal_line(open, proposal, cx),
        });
    }
    Some(part.children(undo_line(open, cx)))
}

fn proposal_line(open: &Open, proposal: &FactProposal, cx: &mut Context<Shell>) -> Div {
    let id = &proposal.id;
    let who = ("who", proposal.author.clone());
    let learned = if proposal.task_title.is_empty() {
        trf("ui.sheet.memory.learned_alone", &[who])
    } else {
        let task = ("task", proposal.task_title.clone());
        trf("ui.sheet.memory.learned", &[who, task])
    };
    let act = |name: &str, label: &str, kind| {
        let id = SharedString::from(format!("sheet-{name}-{id}"));
        card_button(button(id, tr(label), kind))
    };
    let (kept, no) = (id.clone(), (id.clone(), proposal.text.clone()));
    let keep = act("keep", "ui.sheet.memory.keep", BtnKind::Primary);
    let keep = parts::when_free(
        keep,
        open.busy,
        cx.listener(move |this, _, window, cx| {
            let what = SheetChange::KeepProposal {
                id: kept.clone(),
                text: None,
            };
            simply(this, what, window, cx)
        }),
    );
    let refuse = act("refuse", "ui.sheet.memory.refuse", BtnKind::Secondary);
    let refuse = parts::when_free(
        refuse,
        open.busy,
        cx.listener(move |this, _, window, cx| {
            let (id, text) = no.clone();
            let what = SheetChange::RefuseProposal(id.clone());
            change(this, what, window, cx, move |shell, _, _, _| {
                if let Some(open) = shell.sheets.open.as_mut() {
                    open.refused = Some((id, text.into()));
                }
            })
        }),
    );
    let (edited, words) = (id.clone(), proposal.text.clone());
    let reword = icon_button(
        SharedString::from(format!("sheet-reword-{id}")),
        AppIcon::Edit,
        tr("ui.sheet.memory.reword"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        let of = Of::Proposed(edited.clone());
        write(this, of, words.clone(), window, cx)
    }));
    let buttons = parts::buttons().child(reword).child(refuse).child(keep);
    parts::line(true)
        .child(parts::words(proposal.text.clone(), learned))
        .child(buttons)
}

/// What was just refused can come back.
fn undo_line(open: &Open, cx: &mut Context<Shell>) -> Option<Div> {
    let (id, text) = open.refused.clone()?;
    let said = trf("ui.sheet.memory.refused", &[("text", text.to_string())]);
    let undo = button(
        "sheet-undo-refuse",
        tr("ui.sheet.memory.undo"),
        BtnKind::Secondary,
    );
    let undo = parts::when_free(
        undo,
        open.busy,
        cx.listener(move |this, _, window, cx| {
            let what = SheetChange::RestoreProposal(id.clone());
            change(this, what, window, cx, |shell, _, _, _| {
                if let Some(open) = shell.sheets.open.as_mut() {
                    open.refused = None;
                }
            })
        }),
    );
    Some(
        div()
            .flex()
            .items_center()
            .gap_2()
            .px(px(14.))
            .child(muted(said).flex_1().min_w_0().truncate())
            .child(undo),
    )
}

fn facts(open: &Open, memory: &ProjectMemory, cx: &mut Context<Shell>) -> Div {
    let add = button_with_icon(
        "sheet-add-fact",
        AppIcon::Plus,
        tr("ui.sheet.memory.add"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|this, _, window, cx| write(this, Of::New, String::new(), window, cx)));
    let part = parts::part(parts::title_with(tr("ui.sheet.memory.facts"), add));
    let new = open.fact.as_ref().filter(|edit| edit.of == Of::New);
    let part = part.children(new.map(|edit| field(open, edit, cx)));
    if memory.facts.is_empty() {
        let empty = new.is_none();
        return part.children(empty.then(|| parts::nothing(tr("ui.sheet.memory.facts.none"))));
    }
    let mut list = card();
    for (n, fact) in memory.facts.iter().enumerate() {
        let edit = open.fact.as_ref();
        let edit = edit.filter(|edit| edit.of == Of::Kept(fact.id.clone()));
        let line = match edit {
            Some(edit) => field(open, edit, cx).border_0(),
            None => fact_line(open, fact, cx),
        };
        list = list.child(line.when(n > 0, |s| s.border_t_1().border_color(c(theme::BORDER))));
    }
    part.child(list)
}

fn fact_line(open: &Open, fact: &Fact, cx: &mut Context<Shell>) -> Div {
    let id = &fact.id;
    let (edited, words, removed) = (id.clone(), fact.text.clone(), id.clone());
    let edit = icon_button(
        SharedString::from(format!("sheet-edit-{id}")),
        AppIcon::Edit,
        tr("ui.sheet.memory.edit"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        write(this, Of::Kept(edited.clone()), words.clone(), window, cx)
    }));
    let remove = icon_button(
        SharedString::from(format!("sheet-remove-{id}")),
        AppIcon::Trash,
        tr("ui.sheet.memory.remove"),
        IconBtnKind::Danger,
    );
    let remove = parts::when_free(
        remove,
        open.busy,
        cx.listener(move |this, _, window, cx| {
            simply(this, SheetChange::RemoveFact(removed.clone()), window, cx)
        }),
    );
    let by = signed(fact.author.as_deref(), fact.at, Timestamp::now());
    div()
        .flex()
        .items_center()
        .gap_2()
        .px(px(14.))
        .py(px(9.))
        .child(div().flex_1().min_w_0().child(fact.text.clone()))
        .child(muted(by).flex_none())
        .child(edit)
        .child(remove)
}

fn files(open: &Open, memory: &ProjectMemory, cx: &mut Context<Shell>) -> Div {
    let mut part = parts::part(parts::title(tr("ui.sheet.memory.files")));
    if memory.files.is_empty() {
        part = part.child(parts::nothing(tr("ui.sheet.memory.files.none")));
    }
    for (n, file) in memory.files.iter().enumerate() {
        let name = file.name.clone();
        let label = trf("ui.sheet.memory.files.remove", &[("name", name.clone())]);
        let remove = icon_button(
            SharedString::from(format!("sheet-file-{n}")),
            AppIcon::Trash,
            label,
            IconBtnKind::Danger,
        );
        let remove = parts::when_free(
            remove,
            open.busy,
            cx.listener(move |this, _, window, cx| {
                simply(this, SheetChange::RemoveFile(name.clone()), window, cx)
            }),
        );
        let shown = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .font_family(theme::mono())
            .text_size(theme::text_secondary())
            .child(file.name.clone());
        part = part.child(
            parts::line(false)
                .flex_nowrap()
                .py(px(7.))
                .child(icon_colored(AppIcon::FileRead, ICON, theme::TEXT_SUBTLE))
                .child(shown)
                .child(muted(size_words(file.size)).flex_none())
                .child(remove),
        );
    }
    let add = button_with_icon(
        "sheet-add-file",
        AppIcon::Plus,
        tr("ui.sheet.memory.files.add"),
        BtnKind::Secondary,
    );
    let add = parts::when_free(
        add,
        open.busy,
        cx.listener(|_, _, window, cx| pick_file(window, cx)),
    );
    part.child(div().flex().child(add))
}

fn pick_file(window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(tr("ui.sheet.memory.files.add")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.into_owned();
        let read = cx.background_executor().spawn(async move {
            let size = std::fs::metadata(&path).map_err(|_| "unreadable")?.len();
            if size > MAX_FILE {
                return Err("too_large");
            }
            std::fs::read(&path).map_err(|_| "unreadable")
        });
        let read = read.await;
        let _ = this.update_in(cx, |shell, window, cx| match read {
            Ok(bytes) => simply(shell, SheetChange::AddFile { name, bytes }, window, cx),
            Err(why) => {
                let key = format!("ui.sheet.memory.files.{why}");
                let text = trf(&key, &[("name", name)]).to_string();
                shell.store.error = Some(text.into());
                cx.notify();
            }
        });
    })
    .detach();
}
