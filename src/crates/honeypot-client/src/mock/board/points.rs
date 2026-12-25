//! The points the human added to the demo tasks. The one of the mockups has two handled, one in
//! progress, one new; the others are to check, still to do, or forgotten by a stopped task.

use std::collections::HashMap;

use honeypot_core::projection::TaskPoint;

use super::documents::items;
use super::*;

/// `(text, status, who works on it, last word)`
pub(super) type PointRow = (&'static str, &'static str, &'static str, &'static str);

const POINTS: &[PointRow] = &[
    (
        "Le menu met trop de temps à s'ouvrir sur mobile.\n\nÇa se voit surtout au premier clic.",
        "done",
        LOT_4,
        "Le menu se charge avec la page : 80 ms au lieu de 900.",
    ),
    (
        "Garder l'ancien logo sur la page de connexion.",
        "dropped",
        LOT_4,
        "La page de connexion a déjà l'ancien logo.",
    ),
    (
        "Les images de la page d'accueil sont **trop lourdes**.",
        "doing",
        "lot-5",
        "",
    ),
    (
        "Vérifier aussi la page des tarifs :\n\n- le tableau\n- le bouton d'achat",
        "todo",
        "",
        "",
    ),
];

/// Handled by the agent, not checked yet.
const THEME: &[PointRow] = &[
    (
        "Le texte gris est trop pâle sur fond sombre",
        "done",
        "dev-1",
        "Le contraste passe de 3,1 à 5,2.",
    ),
    (
        "Les cases à cocher disparaissent",
        "done",
        "dev-1",
        "Elles ont un bord clair.",
    ),
    (
        "Le menu garde un fond blanc",
        "done",
        "dev-1",
        "Il suit le thème.",
    ),
    (
        "Les erreurs se lisent mal",
        "done",
        "dev-1",
        "Le rouge est plus clair en thème sombre.",
    ),
    (
        "Le lien actif se voit mal",
        "done",
        "dev-1",
        "Il est souligné et plus clair.",
    ),
];

const MAILS: &[PointRow] = &[
    (
        "Le nom de l'inscrit manque dans l'objet",
        "verified",
        "dev-1",
        "L'objet reprend le prénom et le nom.",
    ),
    ("Traduire aussi le pied de page", "todo", "", ""),
    ("Vérifier les dates en anglais", "todo", "", ""),
];

/// The run stopped before anybody took them.
const SYNC: &[PointRow] = &[
    ("Garder les commentaires des tickets", "todo", "", ""),
    ("Ne pas recréer un ticket déjà fermé", "todo", "", ""),
];

pub(in crate::mock) fn sample_points() -> HashMap<TaskId, Vec<TaskPoint>> {
    [
        (BIG_TASK, POINTS),
        ("t-theme", THEME),
        ("t-mails", MAILS),
        ("t-sync", SYNC),
    ]
    .into_iter()
    .map(|(task, rows)| (task.into(), points(rows)))
    .collect()
}

pub(super) fn points(rows: &[PointRow]) -> Vec<TaskPoint> {
    let points = (1..).zip(rows).map(|(id, &(text, status, doer, note))| {
        let mut point = TaskPoint::new(id, mock_ago(5400), text, false);
        let row = ("", "", status, doer, "", note);
        let mut item = items(&[row], 60).remove(0);
        item["id"] = point.item.id.clone().into();
        item["title"] = point.item.title.clone().into();
        point.item = read(item);
        point
    });
    points.collect()
}
