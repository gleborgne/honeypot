use serde_json::{from_value, json, to_value};

use crate::documents::{AnswerState, Made, ReactionKind};
use crate::logbook::Logbook;
use crate::points::PointsRoute;
use crate::settings::RootSource;
use crate::tasks::DocumentName;

/// The names on the wire: older apps and services know them.
#[test]
fn the_words_on_the_wire_stay() {
    assert_eq!(to_value(AnswerState::Kept).unwrap(), "kept");
    assert_eq!(to_value(ReactionKind::Review).unwrap(), "review");
    assert_eq!(to_value(RootSource::Override).unwrap(), "override");
    let made = json!({ "kind": "point", "id": 3 });
    assert_eq!(from_value::<Made>(made).unwrap(), Made::Point { id: 3 });
    let route = json!({
        "to": { "execution": "e-1", "agent": "a-1", "label": "Dev" },
        "when": "end_of_turn",
    });
    let read: PointsRoute = from_value(route.clone()).unwrap();
    assert_eq!(to_value(read).unwrap(), route);
}

#[test]
fn an_older_service_says_less() {
    let name: DocumentName = from_value(json!({ "name": "plan", "title": "Plan" })).unwrap();
    assert!(name.published_at.is_none() && name.report.is_none());
    assert!(
        !to_value(name)
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("report")
    );
    let logbook: Logbook = from_value(json!({ "entries": [] })).unwrap();
    assert_eq!(logbook, Logbook::default());
}
