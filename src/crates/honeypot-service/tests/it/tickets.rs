//! A task made from a ticket: the accounts, the lists, the import and the link the task keeps.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use honeypot_core::{Ticket, TicketAccount, TicketLine};
use honeypot_workspace::tickets::{TicketLink, TicketReader};
use reqwest::{Method, StatusCode};
use serde_json::json;

use crate::common::*;

const ISSUE: &str = "https://github.com/acme/shop/issues/12";

/// A site with one ticket. It keeps who asked for it.
#[derive(Default)]
struct Site {
    readers: Mutex<Vec<Option<String>>>,
}

#[async_trait]
impl TicketReader for Site {
    async fn list(&self, account: &TicketAccount, words: &str) -> Result<Vec<TicketLine>, String> {
        if words == "refused" {
            return Err("gh: please run gh auth login".into());
        }
        Ok(vec![TicketLine {
            url: ISSUE.into(),
            reference: "#12".into(),
            title: format!("{} {words}", account.name()),
            ..TicketLine::default()
        }])
    }

    async fn read(
        &self,
        link: &TicketLink,
        account: Option<&TicketAccount>,
    ) -> Result<Ticket, String> {
        let login = account.and_then(|account| account.login.clone());
        self.readers.lock().unwrap().push(login);
        Ok(Ticket {
            url: ISSUE.into(),
            reference: format!("#{}", link.number),
            title: "Sort the sessions".into(),
            body: "By hour.".into(),
        })
    }
}

fn start(env: &Env) -> (Running, Arc<Site>) {
    let site = Arc::new(Site::default());
    let mut config = env.config();
    config.tickets = site.clone();
    (Running::start(config), site)
}

#[tokio::test]
async fn the_accounts_are_added_changed_and_removed() {
    let env = Env::no_repo();
    let (s, _) = start(&env);
    assert_eq!(s.get("/tickets/accounts").await, json!([]));
    let draft = json!({ "address": "github.com/acme/shop/issues", "login": " camille " });
    let made = s.post("/tickets/accounts", draft.clone()).await;
    assert_eq!(made["address"], "https://github.com/acme/shop");
    assert_eq!(made["site"], "github");
    assert_eq!(made["login"], "camille");

    let (status, error) = s.call(Method::POST, "/tickets/accounts", Some(draft)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "ticket_account_exists");
    let wrong = json!({ "address": "https://gitlab.com/a/b" });
    let (status, error) = s.call(Method::POST, "/tickets/accounts", Some(wrong)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["error"]["code"], "invalid_ticket_address");

    let path = format!("/tickets/accounts/{}", made["id"].as_str().unwrap());
    let azure = json!({ "address": "https://dev.azure.com/acme/web", "login": "camille" });
    let (_, changed) = s.call(Method::PUT, &path, Some(azure)).await;
    assert_eq!(changed["site"], "azure_devops");
    assert_eq!(changed["login"], json!(null), "az has one user");
    assert_eq!(changed["id"], made["id"]);

    // The settings page of an older app does not know them: they stay.
    let mut settings = s.get("/settings").await["settings"].clone();
    settings.as_object_mut().unwrap().remove("ticket_accounts");
    let (status, _) = s.call(Method::PUT, "/settings", Some(settings)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s.get("/tickets/accounts").await, json!([changed]));

    s.call(Method::DELETE, &path, None).await;
    assert_eq!(s.get("/tickets/accounts").await, json!([]));
}

#[tokio::test]
async fn a_task_keeps_the_link_of_its_ticket() {
    let env = Env::no_repo();
    let (s, site) = start(&env);
    let shop = json!({ "address": "github.com/acme/shop", "login": "camille" });
    let account = s.post("/tickets/accounts", shop).await;
    let list = format!(
        "/tickets/accounts/{}/tickets",
        account["id"].as_str().unwrap()
    );
    let found = s.get(&format!("{list}?search=sort%20it")).await;
    assert_eq!(found[0]["title"], "github.com/acme/shop sort it");

    let (status, error) = s
        .call(Method::GET, &format!("{list}?search=refused"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "ticket_site_failed");
    let said = error["error"]["message"].as_str().unwrap();
    assert!(said.contains("gh auth login"), "{said}");

    let ticket = s.get(&format!("/tickets?url={ISSUE}")).await;
    assert_eq!(ticket["title"], "Sort the sessions");
    s.get("/tickets?url=https://github.com/other/web/issues/3")
        .await;
    let readers = site.readers.lock().unwrap().clone();
    assert_eq!(readers, [Some("camille".to_owned()), None]);
    let (status, error) = s
        .call(Method::GET, "/tickets?url=https://example.com/12", None)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["error"]["code"], "invalid_ticket_link");

    let task = json!({
        "title": ticket["title"], "description": ticket["body"],
        "ticket_url": ticket["url"], "external_content": true,
    });
    let task = s.post("/tasks", task).await;
    let task = s
        .get(&format!("/tasks/{}", task["id"].as_str().unwrap()))
        .await;
    assert_eq!(task["ticket_url"], ISSUE);
    assert_eq!(task["external_content"], true);
}
