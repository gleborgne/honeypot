//! The tickets, read with stand-ins for `gh` and `az`.

use honeypot_core::{TicketAccount, TicketSite};
use honeypot_workspace::tickets::{TicketLink, TicketPlace, TicketReader};

use crate::fake_site::Tool;

fn account(address: &str, login: Option<&str>) -> TicketAccount {
    TicketAccount {
        id: "a1".into(),
        site: TicketPlace::of(address).map_or(TicketSite::Github, |place| place.site()),
        address: address.into(),
        login: login.map(str::to_owned),
        found: false,
        projects: Vec::new(),
    }
}

const ISSUE: &str = r##"{"number":12,"title":"Sort the sessions","body":"By **hour**.\r\nThanks",
    "url":"https://github.com/acme/shop/issues/12"}"##;
const ITEM: &str = r#"{"id":48,"fields":{"System.Title":"Lost cart","System.State":"Active",
    "System.WorkItemType":"Bug","System.TeamProject":"Big Shop",
    "Microsoft.VSTS.TCM.ReproSteps":"<div>Open the <b>cart</b></div>",
    "Microsoft.VSTS.Common.AcceptanceCriteria":"* stays"},
    "multilineFieldsFormat":{"Microsoft.VSTS.Common.AcceptanceCriteria":"markdown"}}"#;

#[tokio::test]
async fn github_lists_and_gives_its_issues() {
    let gh = Tool::gh();
    gh.write(
        "issues.json",
        r#"[{"number":12,"title":"Sort the sessions","repository":{"name":"shop"},
            "url":"https://github.com/acme/shop/issues/12"}]"#,
    );
    gh.write("issue.json", ISSUE);
    let shop = account("https://github.com/acme/shop", None);
    let found = gh.host().list(&shop, "sort --web").await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].reference, "#12");
    assert_eq!(found[0].place, "", "the account says it");
    let call = &gh.calls("search")[0];
    assert!(call.contains(r#""--repo=acme/shop""#), "{call}");
    // What was typed is never an option of the tool.
    assert!(call.ends_with(r#""--", "sort", "--web"]"#), "{call}");
    assert_eq!(gh.read("as.txt"), "", "the active user of the tool");

    let all = account("https://github.com/acme", None);
    let found = gh.host().list(&all, "").await.unwrap();
    assert_eq!(found[0].place, "shop");

    // A number goes straight to its issue.
    let found = gh.host().list(&shop, "#12").await.unwrap();
    assert_eq!(found[0].title, "Sort the sessions");
    assert_eq!(gh.calls("search").len(), 2);

    let link = TicketLink::of("https://github.com/acme/shop/issues/12").unwrap();
    let ticket = gh.host().read(&link, None).await.unwrap();
    assert_eq!(ticket.body, "By **hour**.\nThanks");
    assert_eq!(ticket.url, "https://github.com/acme/shop/issues/12");
}

#[tokio::test]
async fn an_account_reads_as_its_own_github_user() {
    let gh = Tool::gh();
    gh.write("token.txt", "secret-of-camille");
    gh.write("issue.json", ISSUE);
    let shop = account("https://github.com/acme/shop", Some("camille"));
    let link = TicketLink::of("https://github.com/acme/shop/issues/12").unwrap();
    gh.host().read(&link, Some(&shop)).await.unwrap();
    assert!(gh.calls("token")[0].contains("--user=camille"));
    assert_eq!(gh.read("as.txt"), "secret-of-camille");
    assert!(
        !gh.read("calls.txt").contains("secret"),
        "never an argument"
    );
}

#[tokio::test]
async fn azure_lists_and_gives_its_work_items() {
    let az = Tool::az();
    az.write("query.json", &format!("[{ITEM}]"));
    az.write("work-item.json", ITEM);
    let shop = account("https://dev.azure.com/acme/Big Shop", None);
    let found = az.host().list(&shop, "100% \"lost\" & cart").await.unwrap();
    assert_eq!(found[0].reference, "#48");
    assert_eq!(found[0].state, "Bug · Active");
    let page = "https://dev.azure.com/acme/Big%20Shop/_workitems/edit/48";
    assert_eq!(found[0].url, page);
    let asked = az.read("wiql.txt");
    assert!(
        asked.contains("[System.TeamProject] = 'Big Shop'"),
        "{asked}"
    );
    assert!(asked.contains("CONTAINS '\"lost\"'"), "{asked}");

    let ticket = az
        .host()
        .read(&TicketLink::of(page).unwrap(), Some(&shop))
        .await
        .unwrap();
    assert_eq!(ticket.title, "Lost cart");
    assert_eq!(ticket.body, "Open the **cart**\n\n* stays");
    assert_eq!(ticket.url, page);
}

#[tokio::test]
async fn a_refusal_is_told_in_the_words_of_the_tool() {
    let gh = Tool::gh();
    gh.write("refuse.txt", "To get started, please run: gh auth login");
    let shop = account("https://github.com/acme/shop", None);
    let why = gh.host().list(&shop, "").await.unwrap_err();
    assert!(why.contains("gh auth login"), "{why}");
}
