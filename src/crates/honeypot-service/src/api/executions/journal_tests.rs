use super::*;
use honeypot_core::EventEnvelope;
use serde_json::json;

fn sample(count: u64) -> JournalResponse {
    let events = (1..=count)
        .map(|seq| EventEnvelope {
            v: 1,
            seq,
            ts: jiff::Timestamp::UNIX_EPOCH,
            event: ExecutionEvent::ToolResult {
                step: "build".into(),
                agent: "dev".into(),
                call_id: seq.to_string(),
                output: json!({"output": "x".repeat(2048)}),
                is_error: false,
                attachments: vec![],
            },
        })
        .collect();
    JournalResponse {
        execution: "run".into(),
        events,
    }
}

#[tokio::test]
async fn journal_wire_format_is_unchanged() {
    for count in [0, 3] {
        let page = sample(count);
        let expected = json!({"execution":page.execution, "events":page.events});
        let response = Json(page).into_response();
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            expected
        );
    }
}

#[test]
#[ignore = "measure peak process memory on a synthetic 32 MiB journal"]
fn measure_journal_response() {
    let page = sample(16384);
    let response = if std::env::var_os("HP_BENCH_VALUE").is_some() {
        let value = json!({"execution":page.execution, "events":page.events});
        drop(page);
        Json(value).into_response()
    } else {
        Json(page).into_response()
    };
    assert!(response.status().is_success());
    std::hint::black_box(response);
}
