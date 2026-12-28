//! What some demo tasks show besides their rows: a point in each state, the points the human keeps
//! for themselves, a review being written.

use honeypot_core::{NoteLines, NoteSide, PlaceLines, ReviewNote};

use super::*;

/// `t-mails`: its first three points are good, available and available.
///
/// | # | State |
/// |---|-------|
/// | 4 | to resume, with a note, promised for the next batch |
/// | 5 | sent, not read yet |
/// | 6 | in progress, written on a line of code |
/// | 7 | dropped by the human |
/// | 8 | promised for the next review |
/// | 9 | to check, written on a passage of a document |
pub(super) fn every_state(mut points: Points) -> Points {
    let dev = AgentRef {
        execution: exec_id("t-mails"),
        agent: "dev-1".into(),
    };
    let who = (&dev.execution, dev.agent.as_str());
    let (added, given, said, now) = (3000, 2400, 1200, 300);
    let [added, given, said, now] = [added, given, said, now].map(mock_ago);
    let code = PointPlace::Code {
        repo: None,
        path: "src/mails/layout.html".into(),
        revision: None,
        side: NoteSide::New,
        lines: PlaceLines { start: 42, end: 43 },
        excerpt: "<a class=\"button\" href=\"{{ url }}\">\n  {{ label }}".into(),
    };
    let document = PointPlace::Document {
        name: "summary".into(),
        version: 1,
        section: Some("Ce qui change".into()),
        excerpt: "Les trois e-mails suivent la langue de l'inscrit.".into(),
    };
    let texts: [(&str, Option<PointPlace>); 6] = [
        ("Le lien de désinscription ne marche pas", None),
        (
            "Ajouter le logo du client en tête\n\n![capture 3](attachments/capture-3.png)",
            None,
        ),
        ("Aligner le bouton sur téléphone", Some(code)),
        ("Retirer la date de naissance", None),
        ("Prévenir quand l'adresse est fausse", None),
        ("Prendre l'anglais si la langue manque", Some(document)),
    ];
    let [link, logo, button, birth, address, english] =
        texts.map(|(text, place)| points.add(added, text, false, place));

    points.submitted(given, vec![link, button, english], &dev.execution);
    points.says(
        said,
        link,
        who,
        ItemStatus::Done,
        "Le lien ouvre la page de désinscription.\n\n`npm test` : 48 tests passent.",
    );
    points.says(said, button, who, ItemStatus::Doing, "");
    points.says(
        said,
        english,
        who,
        ItemStatus::Done,
        "Sans langue, l'e-mail part en anglais.",
    );
    let note = "La page reste vide sur téléphone.";
    points.judged(now, link, false, Some(note.into()));
    points.message(now, vec![logo], &dev);
    let reason = Some("Le client la garde.".into());
    points.change(now, birth, PointChange::Dropped { reason });
    points.promise(now, vec![link], Some(PointPromise::NextBatch));
    points.promise(now, vec![address], Some(PointPromise::Review));
    points
}

/// Two points for the human alone.
pub(super) fn kept_private(mut points: Points) -> Points {
    let place = PointPlace::Document {
        name: "audit-performance".into(),
        version: 2,
        section: None,
        excerpt: "Les images pèsent le plus.".into(),
    };
    points.private = vec![
        PrivatePoint {
            id: "private-1".into(),
            at: mock_ago(2000),
            text: "Demander à l'équipe design si on peut baisser la qualité des photos".into(),
            place: Some(Box::new(place)),
        },
        PrivatePoint {
            id: "private-2".into(),
            at: mock_ago(900),
            text: "Mesurer moi-même sur un vieux téléphone".into(),
            place: None,
        },
    ];
    points
}

/// A review the human began on another device.
pub(super) fn review_being_written(mut points: Points) -> Points {
    points.draft = ReviewDraft {
        revision: 3,
        at: Some(mock_ago(600)),
        request: None,
        message: "Presque bon, il reste les bordures.".into(),
        comments: vec![ReviewNote {
            path: "src/theme/dark.css".into(),
            lines: Some(NoteLines {
                start: 12,
                end: 12,
                side: NoteSide::New,
            }),
            code: "--border: #2a2a2a;".into(),
            text: "Trop sombre sur les cartes.".into(),
        }],
    };
    points
}
