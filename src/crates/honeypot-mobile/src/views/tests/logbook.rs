//! The card of a batch, corrected from the phone.

use super::*;

const VAGUE: &str = "/api/tasks/t-vague";

/// The address of the newest card, and of the one before.
async fn cards(phone: &Phone) -> [String; 2] {
    let task = phone.read(VAGUE).await;
    [0, 1].map(|at| {
        let id = task["logbook"]["batches"][at]["id"].as_str().expect("id");
        format!("{VAGUE}/logbook/{id}")
    })
}

#[tokio::test]
async fn a_card_is_corrected_and_its_questions_stay() {
    let phone = Phone::on(MockClient::new()).await;
    let [newest, older] = cards(&phone).await;
    assert!(phone.read(&newest).await["now"].is_object());
    let before = phone.read(&older).await;
    assert_eq!(before["now"], Value::Null, "only the newest says it");
    phone
        .write(
            &older,
            json!({ "done": "One\n\n Two ", "left": "", "now": null }),
        )
        .await;
    let after = phone.read(&older).await;
    assert_eq!(after["done"]["text"], "One\nTwo");
    assert_eq!(after["decide"], before["decide"]);
    let task = phone.read(VAGUE).await;
    let card = &task["logbook"]["batches"][1];
    assert!(card["author"].as_str().expect("author").contains("you"));
    assert_eq!(card["write"], "Correct this card");
    assert!(card["redo"]["erases"]["text"].is_string());
}

#[tokio::test]
async fn a_correction_that_cannot_be_kept_says_why_and_where() {
    let phone = Phone::on(MockClient::new()).await;
    let [newest, _] = cards(&phone).await;
    let empty = json!({ "done": " ", "left": "", "now": "" });
    assert_eq!(
        phone.refused(&newest, empty).await,
        (400, "bad_note".into())
    );
    let two = json!({ "done": "a", "left": "", "now": "a\nb" });
    assert_eq!(phone.refused(&newest, two).await, (400, "bad_note".into()));
    let gone = format!("{VAGUE}/logbook/nothing-1");
    let note = json!({ "done": "a", "left": "", "now": null });
    assert_eq!(phone.refused(&gone, note).await, (404, "not_found".into()));
}

#[tokio::test]
async fn the_concierge_erases_a_correction_only_when_told_to() {
    let phone = Phone::on(MockClient::new()).await;
    let [newest, _] = cards(&phone).await;
    let mine = json!({ "done": "Mine", "left": "", "now": "" });
    phone.write(&newest, mine).await;
    let redo = format!("{newest}/redo");
    let kept = phone.refused(&redo, json!({ "erase": false })).await;
    assert_eq!(kept, conflict("edited_by_human"));
    assert_eq!(phone.read(&newest).await["done"]["text"], "Mine");
    phone.write(&redo, json!({ "erase": true })).await;
    assert_ne!(phone.read(&newest).await["done"]["text"], "Mine");
}
