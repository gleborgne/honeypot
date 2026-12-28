use super::*;

#[test]
fn discovery_follows_the_cli_rules() {
    let layout = DataLayout::new("C:/data");
    let found = ServiceAddress::resolve(None, None, None, None, Some(layout.clone()));
    assert_eq!(found.base_url, "http://127.0.0.1:7420");
    assert_eq!(found.token, None);
    assert_eq!(found.token_file, Some(layout.api_token_file()));

    let env = ServiceAddress::resolve(
        None,
        None,
        Some("9001".into()),
        Some(PathBuf::from("D:/hp")),
        Some(layout),
    );
    assert_eq!(env.base_url, "http://127.0.0.1:9001");
    assert_eq!(
        env.token_file,
        Some(DataLayout::new("D:/hp").api_token_file())
    );

    let flags = ServiceAddress::resolve(
        Some("http://localhost:1234/".into()),
        Some("secret".into()),
        Some("9001".into()),
        None,
        None,
    );
    assert_eq!(flags.base_url, "http://localhost:1234");
    assert_eq!(flags.token.as_deref(), Some("secret"));
}

#[test]
fn attachments_are_read_from_their_conversation() {
    let chat = AttachmentSource::Chat(ChatId::from("c1"));
    assert_eq!(
        attachment_path(&chat, "a b.png"),
        "/chats/c1/attachments/a%20b.png"
    );
    let exec = AttachmentSource::Execution(ExecutionId::from("e1"));
    assert_eq!(
        attachment_path(&exec, "x.png"),
        "/executions/e1/attachments/x.png"
    );
}

#[test]
fn segments_are_percent_encoded() {
    assert_eq!(segment("t-1_a.b"), "t-1_a.b");
    assert_eq!(segment("a b/c"), "a%20b%2Fc");
}

#[test]
fn three_dashboard_reads_make_one_kanban_request() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let client = HttpClient::new(ServiceAddress {
        base_url: format!("http://{}", listener.local_addr().unwrap()),
        token: Some("t".into()),
        token_file: None,
    });
    let server = std::thread::spawn(move || {
        for (route, body) in [
            ("/projects", "[]"),
            ("/kanban?activity=true", r#"{"columns":[],"activity":[]}"#),
            ("/harnesses", r#"{"harnesses":[]}"#),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            assert_eq!(
                lines.next().unwrap().unwrap(),
                format!("GET /api/v1{route} HTTP/1.1")
            );
            lines
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .for_each(drop);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let batch = BoardReads::default();
    client.projects_in(&batch).unwrap();
    client.counters_in(&batch).unwrap();
    client.kanban_in(&batch).unwrap();
    server.join().unwrap();
}

/// A service that says one status after the other for the same run.
fn run_that_is(statuses: &'static [&'static str]) -> HttpClient {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for status in statuses {
            let (mut stream, _) = listener.accept().unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            lines
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .for_each(drop);
            let body = format!(r#"{{"id":"e1","task":"t1","status":"{status}"}}"#);
            let head = "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-type: application/json";
            let length = body.len();
            write!(stream, "{head}\r\ncontent-length: {length}\r\n\r\n{body}").unwrap();
        }
    });
    HttpClient::new(ServiceAddress {
        base_url: format!("http://127.0.0.1:{port}"),
        token: Some("t".into()),
        token_file: None,
    })
}

#[test]
fn an_interrupted_run_is_read_again_and_a_finished_one_is_kept() {
    let run = ExecutionId::from("e1");
    let status = |client: &HttpClient| client.api_execution(&run).unwrap().status;
    let client = run_that_is(&["interrupted", "running", "succeeded", "running"]);
    assert_eq!(status(&client), ExecutionStatus::Interrupted);
    assert_eq!(status(&client), ExecutionStatus::Running);
    assert_eq!(status(&client), ExecutionStatus::Succeeded);
    assert_eq!(status(&client), ExecutionStatus::Succeeded);
}

#[test]
fn unreachable_service_is_unavailable() {
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let client = HttpClient::new(ServiceAddress {
        base_url: format!("http://127.0.0.1:{port}"),
        token: Some("t".into()),
        token_file: None,
    });
    assert!(matches!(
        client.projects(),
        Err(ClientError::Unavailable(_))
    ));
}
