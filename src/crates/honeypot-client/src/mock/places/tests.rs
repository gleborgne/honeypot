use super::*;

fn big() -> TaskId {
    TaskId::from(BIG_TASK)
}

fn git(client: &MockClient, id: &str) -> PlaceGit {
    let places = client.places(&big()).unwrap();
    let place = places.into_iter().find(|p| p.id == id).unwrap();
    place.git.unwrap()
}

fn code<T: std::fmt::Debug>(result: ClientResult<T>) -> String {
    match result.unwrap_err() {
        ClientError::Api { code, .. } => code,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_big_task_has_two_projects_then_three_worktrees() {
    let client = MockClient::new();
    let places = client.places(&big()).unwrap();
    let kinds: Vec<_> = places.iter().map(|p| p.kind).collect();
    use PlaceKind::{Project, Worktree};
    assert_eq!(kinds, [Project, Project, Worktree, Worktree, Worktree]);
    let lot_5 = git(&client, "w-lot-5");
    let changes: Vec<_> = lot_5.files.iter().map(|f| f.change).collect();
    assert!(changes.contains(&FileChange::Added));
    assert!(changes.contains(&FileChange::Modified));
    assert!(changes.contains(&FileChange::Deleted));
    assert_eq!((lot_5.unpushed, lot_5.pushed, lot_5.to_merge), (2, 2, 4));
    // The agents of the places are live agents of the task, in that worktree.
    let runs = client.task_agents(&big()).unwrap();
    for place in &places {
        for agent in &place.git.as_ref().unwrap().agents {
            let known = runs.iter().flat_map(|r| &r.agents);
            let found = known.into_iter().find(|a| a.id == agent.agent).unwrap();
            assert!(found.status.is_live());
            assert_eq!(found.worktree.as_deref(), Some(place.name.as_str()));
        }
    }
}

#[test]
fn a_saved_file_is_a_change_to_commit() {
    let client = MockClient::new();
    let (task, id, path) = (big(), "w-lot-6", "docs/perf/audit.md");
    let Ok(FileContent::Text { text }) = client.file(&task, id, path) else {
        panic!("a text");
    };
    let before = git(&client, id).files.len();
    let save = |was: &str| client.save_file(&task, id, path, was, "# Audit\n");
    save(&text).unwrap();
    assert_eq!(git(&client, id).files.len(), before + 1);
    assert_eq!(code(save(&text)), "file_changed");
    let saved = client.file(&task, id, path).unwrap();
    assert_eq!(
        saved,
        FileContent::Text {
            text: "# Audit\n".into()
        }
    );
}

#[test]
fn work_goes_from_the_files_to_main() {
    let client = MockClient::new();
    let (task, id) = (big(), "w-lot-6");
    assert_eq!(
        code(client.merge_place(&task, "p-front", &BeforeLeaving::default())),
        "on_main"
    );
    let merged = client
        .merge_place(&task, id, &BeforeLeaving::default())
        .unwrap();
    assert!(matches!(merged, MergeOutcome::Merged { .. }));
    let lot = git(&client, id);
    assert_eq!((lot.to_merge, lot.unpushed), (0, 0));
    assert_eq!(git(&client, "p-front").unpushed, 5);
    let file = client.file(&task, "p-front", "src/sessions/cache.ts");
    assert!(matches!(file, Ok(FileContent::Text { .. })));
    assert_eq!(
        client.merge_place(&task, id, &BeforeLeaving::default()),
        Ok(MergeOutcome::UpToDate)
    );
    client.push_place(&task, "p-front").unwrap();
    assert_eq!(git(&client, "p-front").unpushed, 0);
}

#[test]
fn a_commit_empties_the_files_then_the_merge_meets_a_conflict() {
    let client = MockClient::new();
    let (task, id) = (big(), "w-lot-5");
    assert_eq!(
        code(client.merge_place(&task, id, &BeforeLeaving::default())),
        "uncommitted_changes"
    );
    assert_eq!(code(client.commit_place(&task, id, " ")), "empty_message");
    client.commit_place(&task, id, "Range le menu").unwrap();
    let lot = git(&client, id);
    assert!(lot.files.is_empty());
    assert_eq!(
        (lot.commits[0].title.as_str(), lot.unpushed),
        ("Range le menu", 3)
    );
    let again = client.commit_place(&task, id, "encore");
    assert_eq!(code(again), "nothing_to_commit");
    client.push_place(&task, id).unwrap();
    assert_eq!(git(&client, id).unpushed, 0);
    let files = vec![CONFLICT.to_owned()];
    assert_eq!(
        client.merge_place(&task, id, &BeforeLeaving::default()),
        Ok(MergeOutcome::Conflict { files })
    );
}

#[test]
fn folders_come_first_and_files_have_their_diff() {
    let client = MockClient::new();
    let task = big();
    let root = client.folder(&task, "w-lot-6", "").unwrap();
    let first_file = root.iter().position(|e| !e.is_dir).unwrap();
    assert!(root[first_file..].iter().all(|e| !e.is_dir));
    assert!(root.iter().any(|e| e.name == "node_modules" && e.ignored));
    let sessions = client.folder(&task, "w-lot-6", "src/sessions").unwrap();
    assert_eq!(sessions[0].path, "src/sessions/cache.ts");

    let diff = client.file_diff(&task, "w-lot-6", "src/sessions/loader.ts");
    let diff = diff.unwrap();
    assert!(diff.files[0].added > 0 && diff.files[0].removed > 0);
    let found = client.find_files(&task, "LOADER").unwrap();
    assert_eq!(found.len(), 4);
    assert!(client.find_files(&task, "node_modules").unwrap().is_empty());
}

#[test]
fn the_other_tasks_have_the_clean_folder_of_their_project() {
    let client = MockClient::new();
    for task in ["t-azure", "t-codex"] {
        let places = client.places(&TaskId::from(task)).unwrap();
        assert_eq!(places.len(), 1, "{task}");
        let git = places[0].git.as_ref().unwrap();
        assert!(git.files.is_empty() && git.commits.is_empty());
    }
    let elsewhere = client.file(&TaskId::from("t-azure"), "w-lot-5", "README.md");
    assert_eq!(code(elsewhere), "unknown_place");
}
