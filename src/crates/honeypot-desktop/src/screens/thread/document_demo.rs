//! `--screen document…` (mock): the audit of the large task, and what the human does with it.

use gpui_kit::*;

use super::{document_notes, document_page, document_passage, file_editor, open_tab, reload};
use crate::app::Shell;
use honeypot_client::{NewRemark, Reaction, ReactionKind};
use honeypot_core::RemarkPlace;
use honeypot_view::tabs::Tab;

const PASSAGE: &str = "deux tiers de la page";
const QUESTION: &str = "Est-ce que le format AVIF suffit, sans changer la taille des images ?";

/// The last one is on words this version no longer has.
const REMARKS: [(&str, &str); 3] = [
    (
        PASSAGE,
        "Commence par là. C'est ce que les clients voient en premier.",
    ),
    (
        "Cinq chargements de suite",
        "Refais la mesure sur un vieux téléphone.",
    ),
    (
        "Le cache du navigateur est désactivé.",
        "Pourquoi ? Je croyais que c'était réglé.",
    ),
];

pub(super) fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let tab = Tab::Document("audit-performance".into());
    open_tab(shell, tab.clone(), cx);
    match name {
        "document-passage" => pick(shell, tab, None, 60, window, cx),
        "document-write" => pick(shell, tab, Some(QUESTION), 60, window, cx),
        "document-compare" => document_page::compare(shell, &tab, Some(1), cx),
        "document-old" => document_page::show_version(shell, &tab, 1, cx),
        "document-edit" => file_editor::demo_write(shell, &tab, window, cx),
        "document-edit-conflict" => {
            file_editor::demo_write(shell, &tab, window, cx);
            file_editor::demo_conflict(shell, &tab, window, cx);
        }
        "document-remarks" => {
            let Some(task) = shell.thread.task.clone() else {
                return;
            };
            let client = shell.store.at(&task).client.clone();
            for (quote, text) in REMARKS {
                let new = NewRemark {
                    version: 2,
                    quote: quote.into(),
                    text: text.into(),
                    places: vec![RemarkPlace {
                        block: 0,
                        start: 0,
                        text: quote.into(),
                    }],
                };
                let _ = client.add_remark(&task, "audit-performance", &new);
            }
            reload(shell);
        }
        "document-notes" => {
            let task = shell.thread.task.clone();
            if let Some(task) = task {
                let note = Reaction {
                    kind: ReactionKind::Note,
                    version: 2,
                    quote: PASSAGE.into(),
                    text: Some("À montrer au client".into()),
                };
                let client = shell.store.at(&task).client.clone();
                let _ = client.react(&task, "audit-performance", &note);
            }
            document_notes::open(shell, cx);
            reload(shell);
        }
        _ => {}
    }
}

/// The text has to be on screen first: tries again at each of the next frames.
fn pick(
    shell: &mut Shell,
    tab: Tab,
    words: Option<&'static str>,
    left: u8,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if document_passage::demo(shell, &tab, PASSAGE, words, window, cx) || left == 0 {
        return;
    }
    cx.on_next_frame(window, move |shell, window, cx| {
        pick(shell, tab, words, left - 1, window, cx);
    });
    cx.notify();
}
