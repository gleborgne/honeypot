//! The points the human added to the task of the mockups: two handled, one in progress, one new.

use std::collections::HashMap;

use honeypot_core::projection::TaskPoint;

use super::documents::items;
use super::*;

/// `(text, status, who works on it, last word)`
const POINTS: [(&str, &str, &str, &str); 4] = [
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

pub(in crate::mock) fn sample_points() -> HashMap<TaskId, Vec<TaskPoint>> {
    let points = (1..).zip(POINTS).map(|(id, (text, status, doer, note))| {
        let mut point = TaskPoint::new(id, mock_ago(5400), text, false);
        let row = ("", "", status, doer, "", note);
        let mut item = items(&[row], 60).remove(0);
        item["id"] = point.item.id.clone().into();
        item["title"] = point.item.title.clone().into();
        point.item = read(item);
        point
    });
    HashMap::from([(BIG_TASK.into(), points.collect())])
}
