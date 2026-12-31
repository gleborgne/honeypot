//! The results of the demo tasks: one for each kind of work, their versions, questions, notes and
//! unpublished files. What the human does with them lives in `results/client.rs`.
//!
//! | Kind | Task |
//! |------|------|
//! | audit, 2 versions, code changed since, questions | [`BIG_TASK`] |
//! | plan, with a question | `t-schema` |
//! | screen, before and after | `t-theme` |
//! | analysis | `t-docs` |
//! | correction, unpublished files | `t-webhook` |
//! | correction, after a first run that failed | `t-journal` |
//! | failure | `t-perf`, `t-sync` |
//! | no document yet, only what an agent said | `t-azure`… |

use honeypot_core::event::DocumentQuestion;
use honeypot_core::{DocumentKind, PrivateNote, Remark};
use serde_json::{Value, json};

use super::*;
use crate::mock::State;
use crate::results::{AskedQuestion, DocumentVersion};

mod asked_twice;
mod client;
mod remarks;

/// A version another one replaced.
pub(super) struct OldVersion {
    task: TaskId,
    name: String,
    info: DocumentVersion,
    text: String,
    items: Vec<DocumentItem>,
}

pub(super) struct Results {
    /// Those of every task but [`BIG_TASK`], besides the summaries of the finished ones.
    pub(super) documents: Vec<(TaskId, DocumentDetail)>,
    old: Vec<OldVersion>,
    notes: Vec<(TaskId, PrivateNote)>,
    orphans: Vec<(TaskId, String)>,
    next_note: u32,
    remarks: Vec<(TaskId, Remark)>,
}

/// The work the code did since the audit was written.
const CHANGES_SINCE_AUDIT: u32 = 3;
const AUDIT_CODE: &str = "7f3c1d9a5b2e4c6088d1f0a3e9b7c5d2416f8e03";

fn by(task: &str, agent: &str, name: &str) -> Value {
    json!({ "by": "agent", "execution": exec_id(task), "agent": agent, "name": name })
}

fn document(task: &str, minutes: i64, fields: Value) -> (TaskId, DocumentDetail) {
    let author = by(task, "dev-1", "dev");
    let mut document = json!({
        "version": 1, "shown_version": 1, "author": author, "updated_by": author,
        "created_at": at(minutes), "updated_at": at(minutes),
    });
    let all = document.as_object_mut().expect("an object");
    all.extend(fields.as_object().expect("an object").clone());
    (task.into(), read(document))
}

fn sample_results() -> Vec<(TaskId, DocumentDetail)> {
    vec![
        document(
            "t-schema",
            9,
            json!({
                "name": "plan", "kind": "plan", "title": "Plan du schéma JSON",
                "summary": "4 étapes. Le schéma se tire du code, il ne s'écrit pas à la main.",
                "text": "# Plan du schéma JSON\n\nLe schéma se tire des types du code. L'éditeur \
                         signale alors une faute avant le lancement.\n\n\
                         1. Décrire les types.\n2. Écrire le schéma.\n3. Le comparer à chaque \
                         test.\n4. L'indiquer en tête des fichiers YAML.\n",
                "questions": [{
                    "id": "q1", "text": "Refuser les clés inconnues ?",
                    "why": "Une faute de frappe se voit tout de suite, mais un vieux fichier peut \
                            être refusé.",
                    "options": [{ "id": "oui", "label": "Oui" },
                                { "id": "avertir", "label": "Avertir seulement" }],
                    "recommended": "avertir", "version": 1, "asked_at": at(9),
                }],
            }),
        ),
        document(
            "t-mails",
            20,
            json!({
                "name": "summary", "kind": "report", "title": "E-mails d'inscription",
                "summary": "Les trois e-mails suivent la langue de l'inscrit.",
                "text": "# E-mails d'inscription\n\nLes textes sont dans un seul dossier, un \
                         fichier par langue.\n\n## Ce qui change\n\nLes trois e-mails suivent \
                         la langue de l'inscrit. Sans langue, l'e-mail part en anglais.\n",
            }),
        ),
        document(
            "t-theme",
            26,
            json!({
                "name": "summary", "kind": "report", "title": "Thème sombre du back-office",
                "summary": "Les 14 écrans suivent le thème. Les graphiques gardent un fond blanc.",
                "changes_since": 2,
                "text": "# Thème sombre du back-office\n\nLes 14 écrans suivent le thème du \
                         système.\n\n## Avant\n\n![La liste des inscrits, avant](theme-avant.png)\
                         \n\n## Après\n\n![La liste des inscrits, après](theme-apres.png)\n\n\
                         ## À savoir\n\nLes graphiques gardent un fond blanc.\n",
            }),
        ),
        document(
            "t-docs",
            17,
            json!({
                "name": "analyse-routes", "kind": "report", "title": "Les routes sans description",
                "summary": "12 routes sur 31 sont décrites. Deux ne servent plus.",
                "text": "# Les routes sans description\n\n12 routes sur 31 sont décrites.\n\n\
                         ## Ce qui ne sert plus\n\n- `GET /runs/last` : plus aucun appel.\n\
                         - `POST /ping` : remplacée par `GET /health`.\n",
                "questions": [{
                    "id": "q1", "text": "Retirer les deux routes qui ne servent plus ?",
                    "options": [{ "id": "oui", "label": "Oui" }, { "id": "non", "label": "Non" }],
                    "recommended": "oui", "version": 1, "asked_at": at(17),
                    // The agent sleeps until the quota is back: nobody could take it.
                    "answer": { "option": "oui", "by": { "by": "human" }, "at": at(12),
                                "state": "kept", "can_change": true },
                }],
            }),
        ),
    ]
}

/// The audit of [`BIG_TASK`]: one question to answer, one answered and not read yet.
fn audit_questions() -> Vec<AskedQuestion> {
    read(json!([
        {
            "id": "q1", "text": "Garder les anciennes images pour les vieux navigateurs ?",
            "why": "Sans elles, la page pèse 600 Ko de moins. 0,4 % des visiteurs en ont besoin.",
            "options": [{ "id": "oui", "label": "Oui" }, { "id": "non", "label": "Non" }],
            "recommended": "non", "version": 1, "asked_at": at(YESTERDAY),
            "answer": { "option": "non", "by": { "by": "human" }, "at": at(35),
                        "state": "waiting", "can_change": true,
                        "to": { "by": "agent", "execution": big_exec(), "agent": "chantier",
                                "name": "superviseur", "label": "Superviseur",
                                "live": true } },
        },
        {
            "id": "q2", "text": "Viser quel temps d'affichage ?",
            "why": "Sous 2 secondes, il faut aussi revoir le serveur : un lot de plus.",
            "options": [{ "id": "2-5", "label": "2,5 secondes" },
                        { "id": "2", "label": "2 secondes, avec un lot de plus" }],
            "recommended": "2-5", "version": 2, "asked_at": at(YESTERDAY - 60),
        },
    ]))
}

/// The plan of [`BIG_TASK`]: its question is closed, an agent has the answer.
fn plan_questions() -> Vec<AskedQuestion> {
    read(json!([{
        "id": "q1", "text": "Fusionner lot par lot, ou tout à la fin ?",
        "options": [{ "id": "lot", "label": "Lot par lot" }, { "id": "fin", "label": "À la fin" }],
        "recommended": "lot", "version": 1, "asked_at": at(YESTERDAY - 30),
        "answer": { "option": "lot", "text": "Relis chaque lot avant.", "by": { "by": "human" },
                    "at": at(YESTERDAY - 45), "state": "delivered", "can_change": false,
                    "to": { "by": "agent", "execution": big_exec(), "agent": "decoupage",
                            "name": "analyste", "label": "Découpage en lots" } },
    }]))
}

/// Another text is another question, like in the service.
fn mark_of(question: &DocumentQuestion) -> String {
    let options = question.options.iter().map(|o| o.label.as_str());
    let words: Vec<&str> = [question.text.as_str()]
        .into_iter()
        .chain(options)
        .collect();
    let sum = words.join("|").bytes().fold(0_u32, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(byte.into())
    });
    format!("{sum:08x}")
}

impl MockClient {
    /// A demo where the document of an agent asks what the agent asks in the conversation too.
    pub fn with_a_question_asked_twice(self) -> Self {
        let mut state = self.lock();
        let mut decisions = state.decisions.iter();
        let (task, text, options) = decisions
            .find_map(|decision| match &decision.body {
                DecisionBody::Question { text, options }
                    if decision.id.as_str() == "req-question" =>
                {
                    Some((decision.task.clone(), text.clone(), options.clone()))
                }
                _ => None,
            })
            .expect("a question of the demo");
        let ids = options.iter().enumerate();
        let options: Vec<Value> = ids
            .map(|(place, label)| json!({ "id": format!("o{place}"), "label": label }))
            .collect();
        let fields = json!({
            "name": "plan", "kind": "plan", "title": "Plan de l'export",
            "summary": "Une question avant de commencer.", "text": "# Plan de l'export",
            "questions": [{ "id": "q1", "text": text, "options": options, "version": 1,
                            "asked_at": at(5) }],
        });
        let (task, mut written) = document(task.as_str(), 5, fields);
        for asked in &mut written.questions {
            asked.mark = Some(mark_of(&asked.question));
        }
        state.board.add_document(task, written);
        drop(state);
        self
    }
}

impl Results {
    /// `big`: the documents of [`BIG_TASK`], completed here.
    pub(super) fn new(big: &mut [DocumentDetail]) -> Self {
        let mut old = Vec::new();
        for document in &mut *big {
            match document.summary.name.as_str() {
                "audit-performance" => {
                    old.push(first_audit(document));
                    document.summary.version = 2;
                    document.shown_version = 2;
                    document.questions = audit_questions();
                }
                "plan-lots" => document.questions = plan_questions(),
                _ => {}
            }
        }
        let mut documents = sample_results();
        let own = documents.iter_mut().map(|(_, document)| document);
        for asked in own.chain(big).flat_map(|d| &mut d.questions) {
            asked.mark = Some(mark_of(&asked.question));
        }
        Self {
            documents,
            old,
            notes: vec![(BIG_TASK.into(), sample_note())],
            orphans: ["notes/reprises.md", "notes/signature-du-webhook.md"]
                .map(|path| ("t-webhook".into(), path.into()))
                .into(),
            next_note: 1,
            remarks: Vec::new(),
        }
    }
}

/// The audit as it was first published, before anything was done about it.
fn first_audit(today: &DocumentDetail) -> OldVersion {
    let mut items = today.items.clone();
    items.truncate(7);
    for item in &mut items {
        item.status = honeypot_core::ItemStatus::Todo;
        item.done_by = None;
        item.log.clear();
    }
    let info = DocumentVersion {
        version: 1,
        at: mock_ago((YESTERDAY + 50) * 60),
        by: today.summary.author.clone(),
        kind: today.summary.kind,
        title: today.summary.title.clone(),
        summary: "7 points. Les images pèsent le plus.".into(),
        execution: Some(big_exec()),
        step: None,
        code: Some(AUDIT_CODE.into()),
    };
    OldVersion {
        task: BIG_TASK.into(),
        name: today.summary.name.clone(),
        info,
        text:
            "# Audit de performance\n\nJ'ai mesuré la page programme sur un téléphone moyen. Elle \
               met **7,2 secondes** à s'afficher. L'objectif est de passer sous 2,5 secondes.\n\n\
               ## Ce qui pèse le plus\n\n\
               - Les images : 4,2 Mo, soit deux tiers de la page.\n\
               - Les polices : quatre fichiers, à vérifier.\n\
               - Les requêtes : trois appels pour la même liste, dans \
               `src/sessions/loader.ts:12`.\n\n\
               ## Comment j'ai mesuré\n\n\
               Cinq chargements de suite, cache vidé, et je garde la valeur du milieu.\n"
                .into(),
        items,
    }
}

fn sample_note() -> PrivateNote {
    PrivateNote {
        id: "note-0".into(),
        at: mock_ago(50 * 60),
        text: "En parler à l'équipe avant de promettre un délai.".into(),
        document: "audit-performance".into(),
        version: 2,
        quote: "L'objectif est de passer sous 2,5 secondes.".into(),
    }
}

// ---------------------------------------------------------------- reading

/// The documents of a task, as they stand now.
pub(super) fn known(state: &State, card: &TaskCard) -> Vec<DocumentDetail> {
    let results = &state.board.results;
    let mut found = match card.id.as_str() {
        BIG_TASK => state.board.documents.clone(),
        _ => {
            let own = results.documents.iter().filter(|(t, _)| *t == card.id);
            let mut own: Vec<_> = own.map(|(_, d)| d.clone()).collect();
            let summary = outcome(card).filter(|s| own.iter().all(|d| !same_name(d, s)));
            own.extend(summary);
            own
        }
    };
    for document in &mut found {
        let name = &document.summary.name;
        document.summary.read_version = state.visit.read_version(&card.id, name);
        let open = document.questions.iter().filter(|q| q.answer.is_none());
        document.summary.open_questions = open.count();
    }
    let reports = found.iter_mut().map(|document| &mut document.summary);
    let reports = reports.filter(|d| matches!(d.kind, DocumentKind::Report | DocumentKind::Audit));
    if let Some(last) = reports.max_by_key(|d| (d.kind == DocumentKind::Report, d.updated_at)) {
        last.latest_report = true;
    }
    found
}

fn same_name(a: &DocumentDetail, b: &DocumentDetail) -> bool {
    a.summary.name == b.summary.name
}

/// The document itself, to change it.
pub(super) fn document_mut<'a>(
    state: &'a mut State,
    task: &TaskId,
    name: &str,
) -> ClientResult<&'a mut DocumentDetail> {
    let missing = || ClientError::NotFound(name.to_owned());
    let (card, _) = state.card(task)?;
    let summary = outcome(card).filter(|d| d.summary.name == name);
    let board = &mut state.board;
    if task.as_str() == BIG_TASK {
        let mut all = board.documents.iter_mut();
        return all.find(|d| d.summary.name == name).ok_or_else(missing);
    }
    let own = &mut board.results.documents;
    let place = own
        .iter()
        .position(|(t, d)| t == task && d.summary.name == name);
    let place = match (place, summary) {
        (Some(place), _) => place,
        (None, Some(summary)) => {
            own.push((task.clone(), summary));
            own.len() - 1
        }
        (None, None) => return Err(missing()),
    };
    Ok(&mut own[place].1)
}
