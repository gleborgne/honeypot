//! A task made from a ticket.

use super::*;

#[tokio::test]
async fn a_ticket_fills_the_text_and_the_task_keeps_its_link() {
    let phone = Phone::on(MockClient::new()).await;
    let accounts = phone.read("/api/tickets").await;
    assert_eq!(accounts[0]["name"], "github.com/demo/programme");
    let account = accounts[0]["id"].clone();
    let search = |words: &str| json!({ "account": account, "words": words });
    let found = phone.told("/api/tickets/search", search("sessions")).await;
    assert_eq!(found["link"], Value::Null);
    let url = found["tickets"][0]["url"].clone();
    let link = url.as_str().expect("url");
    let pasted = phone.told("/api/tickets/search", search(link)).await;
    assert_eq!(pasted, json!({ "link": link, "tickets": [] }));

    let import = json!({ "link": link, "text": "Mine", "before": null });
    let filled = phone.told("/api/tickets/import", import).await;
    let text = filled["text"].as_str().expect("text");
    assert!(text.starts_with("Mine\n\n# "), "{text}");
    let again = json!({ "link": link, "text": filled["own"], "before": filled["own"] });
    let again = phone.told("/api/tickets/import", again).await;
    assert_eq!(
        again["text"], filled["own"],
        "it takes the place of the first"
    );

    let task = json!({ "key": "ticket-key-0001", "text": text, "ticket": link });
    let made = phone.told("/api/tasks", task).await;
    let id = made["id"].as_str().expect("id").into();
    let made = phone.pc.board_task(&id).expect("task");
    assert_eq!(made.ticket_url.as_deref(), Some(link));
    let found = phone.told("/api/tickets/search", search("sessions")).await;
    let detail = found["tickets"][0]["detail"].as_str().expect("detail");
    assert!(detail.contains("already has a task"), "{detail}");
}

#[tokio::test]
async fn only_the_page_of_a_site_is_kept_as_a_ticket() {
    let phone = Phone::on(MockClient::new()).await;
    for link in ["javascript://a", "http://a.b/c", "words"] {
        let task = json!({ "key": "ticket-key-0002", "text": "A", "ticket": link });
        let refused = phone.refused("/api/tasks", task).await;
        assert_eq!(refused, (400, "bad_request".into()), "{link}");
    }
}
