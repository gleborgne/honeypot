//! The subscriptions: every account of the PC, and what is left of each one.

use honeypot_client::AccountsClient;

use super::*;

#[tokio::test]
async fn a_phone_reads_what_is_left_of_every_account() {
    let site = Site::on(Devices::in_memory(), MockClient::new());
    let pass = site.phone("Phone").await;
    let expected = MockClient::new().accounts().expect("the accounts");
    let quotas: Vec<&str> = expected
        .harnesses
        .iter()
        .flat_map(|h| h.accounts.iter().map(|a| a.quota.as_str()))
        .collect();

    let reply = site.read("/api/accounts", &pass).await;
    assert_eq!(reply.status, StatusCode::OK);
    let rows = reply.json();
    let rows = rows.as_array().expect("a list");
    let ids: Vec<&str> = rows.iter().filter_map(|r| r["id"].as_str()).collect();
    assert_eq!(ids, quotas);

    for row in rows {
        let limits = row["limits"].as_array().expect("the limits");
        // Nothing to show is always explained.
        assert!(!limits.is_empty() || row["note"].is_string(), "{row}");
        for limit in limits {
            let Some(used) = limit["used"].as_u64() else {
                continue;
            };
            let left = limit["left"].as_str().expect("words");
            assert!(left.starts_with(&(100 - used).to_string()), "{limit}");
            assert_eq!(limit["level"] == "full", used >= 100, "{limit}");
        }
    }
}
