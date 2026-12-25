//! Settings › Dictation: the speech model (one to download, or one of the person), the microphone,
//! and a field to try them. The dictation itself is in `crate::dictation`.

use std::path::PathBuf;

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::*;
use honeypot_dictation::{Device, InUse, KNOWN, Listener, Problem, folder_of, model_files};

use crate::app::Shell;
use crate::dictation::{self, problem_key};
use crate::prefs;
use crate::screens::shortcuts;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

mod library;
mod models;

/// The state of the page. A download goes on when the person leaves it.
#[derive(Default)]
pub struct DictationPage {
    /// The state of each model of [`KNOWN`], in the same order.
    models: Vec<OnDisk>,
    in_use: Option<InUse>,
    download: Option<Download>,
    /// The model whose download or deletion failed, and why.
    failed: Option<(&'static str, Problem, String)>,
    /// The model about to be deleted.
    deleting: Option<&'static str>,
    /// The file or folder picked is not a model.
    refused: Option<PathBuf>,
    /// `None`: not read yet.
    microphones: Option<Vec<Device>>,
    /// Why they could not be read.
    no_microphones: Option<Problem>,
    /// The program that names the microphones.
    asking: Option<Listener>,
    /// The field to try the dictation in.
    trial: Option<Entity<TextareaState>>,
}

/// What the disk holds of a model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum OnDisk {
    #[default]
    Nothing,
    /// A download that stopped on its way.
    Part,
    Whole,
}

struct Download {
    model: &'static str,
    done: u64,
    /// Dropped, the download stops; what is there stays, for the next time.
    /// `None`: a demo.
    _program: Option<Listener>,
}

pub fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let trial = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(3, 8)
            .placeholder(tr("ui.dictation.try.placeholder"))
    });
    shell.dictation_page.trial = Some(trial);
    library::refresh(shell);
    library::read_microphones(shell, window, cx);
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let page = div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(crate::screens::settings::PAGE_WIDTH))
        .p_6()
        .child(page_title(tr("ui.dictation.title")))
        .child(muted(tr("ui.dictation.subtitle")))
        .child(models::section(shell, cx))
        .child(microphone(shell, cx))
        .children(trial(shell, cx));
    div()
        .id("dictation-page")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}

fn microphone(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let st = &shell.dictation_page;
    let chosen = prefs::dictation().microphone;
    let mut choices = div().flex().flex_wrap().gap_2().child(
        choice(
            "microphone-system",
            tr("ui.dictation.microphone.system"),
            chosen.is_none(),
        )
        .on_click(cx.listener(|shell, _, _, cx| choose_microphone(shell, None, cx))),
    );
    let there = st.microphones.as_deref().unwrap_or_default();
    for (at, device) in there.iter().enumerate() {
        let id = device.id.clone();
        choices = choices.child(
            choice(
                ("microphone", at),
                device.name.clone(),
                chosen.as_ref() == Some(&device.id),
            )
            .on_click(
                cx.listener(move |shell, _, _, cx| choose_microphone(shell, Some(id.clone()), cx)),
            ),
        );
    }
    let gone = st.microphones.is_some()
        && chosen.is_some_and(|chosen| there.iter().all(|device| device.id != chosen));
    let note = match st.no_microphones {
        Some(problem) => Some(problem_key(problem)),
        None if gone => Some("ui.dictation.microphone.gone"),
        None if st.microphones.as_ref().is_some_and(Vec::is_empty) => {
            Some("ui.dictation.problem.no_microphone")
        }
        None => None,
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(section_label(tr("ui.dictation.microphone.title")))
        .child(choices)
        .children(note.map(|key| danger(tr(key))))
}

fn choose_microphone(shell: &mut Shell, id: Option<String>, cx: &mut Context<Shell>) {
    let mut choice = prefs::dictation();
    choice.microphone = id;
    prefs::set_dictation(choice);
    library::refresh(shell);
    cx.notify();
}

/// A field to speak in, once a model is there.
fn trial(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let st = &shell.dictation_page;
    st.in_use.as_ref()?;
    let field = st.trial.as_ref()?;
    let hint = match shortcuts::saved_label("dictate") {
        Some(keys) => trf("ui.dictation.try.keys", &[("keys", keys.to_string())]),
        None => tr("ui.dictation.try.hint"),
    };
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_label(tr("ui.dictation.try.title")))
            .child(muted(hint))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Textarea::new(field).aria_label(tr("ui.dictation.try.title"))),
                    )
                    .child(dictation::button("dictation-try", field.clone(), cx)),
            ),
    )
}

fn danger(text: SharedString) -> Div {
    div()
        .text_size(theme::text_secondary())
        .text_color(c(theme::DANGER))
        .child(text)
}

/// The states of the page for the pictures: `--screen dictation-…` with `--mock`.
pub fn demo(shell: &mut Shell, name: &str, cx: &mut Context<Shell>) {
    let st = &mut shell.dictation_page;
    st.models = vec![OnDisk::Nothing; KNOWN.len()];
    st.in_use = None;
    match name {
        "dictation-download" => {
            st.download = Some(Download {
                model: KNOWN[0].id,
                done: KNOWN[0].size() * 2 / 5,
                _program: None,
            });
        }
        "dictation-failed" => {
            st.models[0] = OnDisk::Part;
            st.failed = Some((KNOWN[0].id, Problem::Network, String::new()));
        }
        "dictation-ready" | "dictation-delete" => {
            st.models[0] = OnDisk::Whole;
            st.models[1] = OnDisk::Whole;
            st.in_use = Some(InUse::Known(&KNOWN[0]));
            st.deleting = (name == "dictation-delete").then_some(KNOWN[1].id);
        }
        "dictation-own" => {
            let folder = PathBuf::from("/models/my-model");
            let mut choice = prefs::dictation();
            choice.use_own(folder.clone());
            prefs::set_dictation(choice);
            st.in_use = Some(InUse::Own(folder));
        }
        "dictation-refused" => st.refused = Some("/models/holidays".into()),
        _ => {}
    }
    cx.notify();
}
