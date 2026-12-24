//! What an agent or the human wrote, as text to read: the documents of the task it names open in
//! a tab.

use gpui_kit::component::text::TextView;
use gpui_kit::*;

use super::open_tab;
use crate::app::Shell;
use honeypot_ui::markdown::markdown;
use honeypot_view::document_links::{link_documents, linked_document};
use honeypot_view::tabs::Tab;

pub(super) fn spoken(shell: &Shell, id: String, text: &str, cx: &mut Context<Shell>) -> TextView {
    let documents = &shell.thread.documents;
    let names: Vec<&str> = documents.iter().map(|d| d.name.as_str()).collect();
    let text = link_documents(text, &names).into_owned();
    let weak = cx.entity().downgrade();
    markdown(SharedString::from(id), text)
        .selectable(true)
        .on_link_click(move |url, _, window, cx| {
            let (weak, url) = (weak.clone(), url.clone());
            window.defer(cx, move |_, cx| {
                let _ = weak.update(cx, |shell, cx| open(shell, &url, cx));
            });
        })
}

fn open(shell: &mut Shell, url: &str, cx: &mut Context<Shell>) {
    let documents = &shell.thread.documents;
    let names: Vec<&str> = documents.iter().map(|d| d.name.as_str()).collect();
    if let Some(name) = linked_document(url, &names).map(str::to_owned) {
        open_tab(shell, Tab::Document(name), cx);
    } else if ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
    {
        let _ = crate::opener::open_url(url);
    }
}
