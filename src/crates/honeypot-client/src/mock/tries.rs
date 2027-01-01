//! What the agents of the demo left to try. The texts are user content, in French.

use honeypot_core::{TaskId, TryPlace, TryVerdict};

use super::board::BIG_TASK;
use super::{MockClient, mock_ago};
use crate::points::{NewPoint, PointsClient};
use crate::tries::{AnswerTry, OpenTry, TriesClient, TryAnswered};
use crate::{ClientError, ClientResult, ServiceClient};

/// One of the demo; the point made of it, once something was wrong.
pub(super) struct Tried {
    what: OpenTry,
    answer: Option<(TryVerdict, Option<u64>)>,
}

pub(super) fn sample_tries() -> Vec<Tried> {
    use TryPlace::{Computer, Other, Phone};
    let asked = [
        (
            BIG_TASK,
            "audit-performance",
            Phone,
            12,
            "Changer d'onglet dans une tâche : le contenu glisse du côté de l'onglet",
        ),
        (
            BIG_TASK,
            "audit-performance",
            Phone,
            12,
            "Cocher deux réponses, puis les envoyer : un seul message part",
        ),
        (
            "t-csv",
            "resume",
            Computer,
            95,
            "Ouvrir l'export dans Excel : les accents sont bons et chaque valeur a sa colonne",
        ),
        (
            "t-theme",
            "resume",
            Computer,
            180,
            "Passer Windows en sombre : l'application suit sans redémarrer",
        ),
        (
            "t-schema",
            "resume",
            Other,
            1500,
            "Scanner un badge à l'accueil : le nom s'affiche en moins de deux secondes",
        ),
    ];
    let tries = asked.into_iter().enumerate();
    tries
        .map(|(n, (task, document, place, minutes, text))| Tried {
            what: OpenTry {
                task: TaskId::from(task),
                task_title: String::new(),
                document: document.into(),
                id: format!("t{}", n + 1),
                place,
                text: text.into(),
                asked_at: mock_ago(minutes * 60),
            },
            answer: None,
        })
        .collect()
}

impl TriesClient for MockClient {
    fn tries(&self) -> ClientResult<Vec<OpenTry>> {
        let mut titles: std::collections::HashMap<TaskId, String> = self
            .kanban()?
            .into_iter()
            .map(|t| (t.id, t.title))
            .collect();
        titles.extend(self.closed_tasks()?.into_iter().map(|t| (t.id, t.title)));
        let state = self.lock();
        let open = state.tries.iter().filter(|t| t.answer.is_none());
        let named = open.filter_map(|t| {
            Some(OpenTry {
                task_title: titles.get(&t.what.task)?.clone(),
                ..t.what.clone()
            })
        });
        Ok(named.collect())
    }

    fn answer_try(
        &self,
        task: &TaskId,
        document: &str,
        id: &str,
        answer: &AnswerTry,
    ) -> ClientResult<TryAnswered> {
        let is_it = |t: &Tried| {
            (&t.what.task, t.what.document.as_str(), t.what.id.as_str()) == (task, document, id)
        };
        let (text, before) = {
            let state = self.lock();
            let known = state.tries.iter().find(|t| is_it(t));
            let known = known.ok_or_else(|| ClientError::NotFound("tries".into()))?;
            (known.what.text.clone(), known.answer)
        };
        if let Some((_, Some(point))) = before {
            self.delete_point(task, point)?;
        }
        let made = match answer.verdict {
            Some(TryVerdict::Ko) => {
                let note = answer.note.iter().map(|note| format!("\n\n{note}"));
                let point = NewPoint {
                    text: note.fold(text, |text, note| text + &note),
                    ..NewPoint::default()
                };
                Some(self.new_point(task, &point)?.point)
            }
            _ => None,
        };
        let mut state = self.lock();
        if let Some(known) = state.tries.iter_mut().find(|t| is_it(t)) {
            let point = made.as_ref().map(|point| point.id);
            known.answer = answer.verdict.map(|verdict| (verdict, point));
        }
        state.changed();
        Ok(TryAnswered {
            point: made.map(|point| point.number),
        })
    }
}
