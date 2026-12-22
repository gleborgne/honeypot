use super::*;

#[test]
fn write_outcomes_are_read_from_the_error_body() {
    let conflict = r#"{"error":{"code":"config_conflict","message":"x","current_hash":"abc"}}"#;
    assert_eq!(
        outcome::<Saved>((409, conflict.into())).unwrap(),
        WriteOutcome::Conflict {
            current_hash: Some("abc".into())
        }
    );
    let invalid = r#"{"error":{"code":"invalid_config","message":"x","diagnostics":[
            {"severity":"error","key":"config.diag.unknown_agent","args":{"name":"ghost"},
             "message":"agent \"ghost\" not found","path":"o.yaml","line":6,"column":5}]}}"#;
    let WriteOutcome::Invalid(diagnostics) = outcome::<Saved>((422, invalid.into())).unwrap()
    else {
        panic!("invalid expected");
    };
    assert_eq!(diagnostics[0].line, Some(6));
    assert_eq!(diagnostics[0].args["name"], "ghost");
    let other = r#"{"error":{"code":"config_exists","message":"x"}}"#;
    assert!(matches!(
        outcome::<Saved>((409, other.into())),
        Err(ClientError::Api { code, .. }) if code == "config_exists"
    ));
    let saved = r#"{"path":"a.yaml","hash":"h","warnings":[]}"#;
    assert!(matches!(
        outcome::<Saved>((200, saved.into())).unwrap(),
        WriteOutcome::Saved(Saved { hash, .. }) if hash == "h"
    ));
    let in_use = r#"{"error":{"code":"config_in_use","message":"x","used_by":[
            {"kind":"orchestration","name":"flow","project":null,"path":"o.yaml"}]}}"#;
    let DeleteOutcome::InUse(users) = delete_outcome((409, in_use.into())).unwrap() else {
        panic!("in use expected");
    };
    assert_eq!(users[0].kind, UsedByKind::Orchestration);
}

#[test]
fn drafts_keep_unknown_keys() {
    let json = r#"{"name":"dev","harness":"claude","model":"opus","permissions":{"git_push":"deny"},"user_settings":true}"#;
    let draft: AgentDraft = serde_json::from_str(json).unwrap();
    assert_eq!(draft.model.as_deref(), Some("opus"));
    let back = serde_json::to_value(&draft).unwrap();
    assert_eq!(back["permissions"]["git_push"], "deny");
    assert_eq!(back["user_settings"], true);
    let learned: LearnedPermissions = serde_json::from_str(
        r#"{"project":{"path":"p","rules":{"run_commands":["npm test"],"network":null}},"agents":[]}"#,
    )
    .unwrap();
    assert_eq!(learned.project.rules.len(), 1);
}

#[test]
fn mock_round_trip() {
    let mock = MockClient::new();
    let honeypot = ProjectId::from("honeypot");
    let file = mock.project_config(&honeypot).unwrap();
    let mut config = file.config.clone();
    config.max_agents = Some(2);
    assert!(matches!(
        mock.save_project_config(&honeypot, "stale", &config)
            .unwrap(),
        WriteOutcome::Conflict { .. }
    ));
    assert!(matches!(
        mock.save_project_config(&honeypot, &file.hash, &config)
            .unwrap(),
        WriteOutcome::Saved(_)
    ));

    // `dev` is used by `feature-standard`.
    let dev = mock.agent_file("dev", Some(&honeypot)).unwrap();
    assert_eq!(dev.scope, ConfigScope::Project);
    assert_eq!(dev.used_by[0].name, "feature-standard");
    assert!(matches!(
        mock.delete_agent("dev", Some(&honeypot), false).unwrap(),
        DeleteOutcome::InUse(_)
    ));

    let diagnostics = mock
        .validate_orchestration(None, None, "name: x\nsteps:\n  - id: a\n    agent: ghost\n")
        .unwrap();
    assert_eq!(diagnostics[0].line, Some(4));
    assert!(matches!(
        mock.create_orchestration(
            None,
            &NewOrchestrationSource::Template {
                template: "single-agent".into(),
                name: "quick".into(),
                agent: None
            }
        )
        .unwrap(),
        WriteOutcome::Saved(_)
    ));
    let created = mock
        .create_project(
            None,
            &ProjectConfigDraft {
                name: "Docs Site 2".into(),
                ..ProjectConfigDraft::default()
            },
        )
        .unwrap();
    assert_eq!(created, WriteOutcome::Saved(ProjectId::from("docs-site-2")));
    let rules = mock.learned_permissions(&honeypot).unwrap();
    assert!(rules.project.rules.contains_key("run_commands"));
}
