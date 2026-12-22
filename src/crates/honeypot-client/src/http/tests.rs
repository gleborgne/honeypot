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
