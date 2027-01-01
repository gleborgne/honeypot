//! What only the human can try: the list of every task, and an answer.

use honeypot_client::tries::AnswerTry;
use honeypot_core::{TaskId, TryVerdict};
use honeypot_i18n::{tr, trf};
use honeypot_view::tries::{self as model, Answered, Said};

use crate::caller::Pc;
use crate::dto::{TriesView, TryAnswerBody, TryGroupView, TryRowView, TryToldView, TryVerdictBody};
use crate::paths::without_folders;
use crate::refusal::Answer;

pub(crate) fn view(pc: &Pc<'_>) -> Answer<TriesView> {
    let groups = model::groups(&pc.tries()?, &Answered::default());
    Ok(TriesView {
        title: tr("tries.title"),
        about: tr(match groups.is_empty() {
            true => "tries.empty",
            false => "tries.about",
        }),
        groups: (groups.into_iter())
            .map(|group| TryGroupView {
                title: group.title,
                rows: group.rows.into_iter().map(|row| view_of(row.of)).collect(),
            })
            .collect(),
        not_right: tr("tries.not_right"),
        note: tr("tries.note"),
        send: tr("tries.send"),
    })
}

fn view_of(of: honeypot_client::tries::OpenTry) -> TryRowView {
    TryRowView {
        task: of.task.to_string(),
        task_title: without_folders(&of.task_title),
        tick: trf("tries.tick", &[("text", of.text.clone())]),
        document: of.document,
        id: of.id,
        text: of.text,
    }
}

pub(crate) fn answer(
    pc: &Pc<'_>,
    task: &TaskId,
    document: &str,
    id: &str,
    body: TryAnswerBody,
) -> Answer<TryToldView> {
    let verdict = body.verdict.map(|verdict| match verdict {
        TryVerdictBody::Ok => TryVerdict::Ok,
        TryVerdictBody::Ko => TryVerdict::Ko,
    });
    let answer = AnswerTry {
        verdict,
        note: body.note,
        text: Some(body.text),
    };
    let done = pc.answer_try(task, document, id, &answer)?;
    let text = match verdict {
        None => tr("tries.back"),
        Some(TryVerdict::Ok) => tr("tries.fine"),
        Some(TryVerdict::Ko) => Said::Wrong(done.point).words().unwrap_or_default(),
    };
    Ok(TryToldView { text })
}
