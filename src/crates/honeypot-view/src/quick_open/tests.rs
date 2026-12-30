use super::*;
use honeypot_client::board::DocumentName;
use honeypot_client::mock::MockClient;
use honeypot_client::{BoardClient, ServiceClient};
use honeypot_core::ProjectGroup;

fn task(id: &str, title: &str) -> BoardTask {
    let mut task = MockClient::new().board().unwrap().remove(0);
    task.id = TaskId::from(id);
    task.title = title.into();
    task.ticket_url = None;
    task.branches.clear();
    task.document_names.clear();
    task.closed_at = None;
    task.updated_at = Timestamp::UNIX_EPOCH;
    task
}

fn project(id: &str, name: &str) -> ProjectSummary {
    ProjectSummary {
        id: ProjectId::from(id),
        name: name.into(),
        repos: Vec::new(),
        folders: vec![],
        active_tasks: 0,
    }
}

fn names(tasks: &[BoardTask], query: &str) -> Vec<String> {
    let all = entries(tasks, &[], &ProjectTree::default(), &[]);
    let found = search(all, query).found;
    found.into_iter().map(|f| f.entry.name).collect()
}

#[test]
fn the_start_of_a_title_comes_before_its_middle() {
    let tasks = [
        task("1", "Réimporter les comptes"),
        task("2", "Un sous-import"),
        task("3", "Import des tickets"),
        task("4", "Import"),
    ];
    let expected = [
        "Import",
        "Import des tickets",
        "Un sous-import",
        "Réimporter les comptes",
    ];
    assert_eq!(names(&tasks, "import"), expected);
}

#[test]
fn closed_tasks_are_found_after_the_open_ones() {
    let mut closed = task("1", "Import A");
    closed.closed_at = Some(Timestamp::UNIX_EPOCH);
    let tasks = [closed, task("2", "Import B")];
    assert_eq!(names(&tasks, "import"), ["Import B", "Import A"]);
    assert_eq!(names(&tasks, "  "), ["Import B"]);
}

#[test]
fn a_ticket_or_a_branch_says_why_it_is_there() {
    let mut one = task("1", "Thème sombre");
    one.ticket_url = Some("https://acme.atlassian.net/browse/SHOP-12".into());
    one.branches = vec!["hp/dark".into()];
    let tasks = [one, task("2", "12 écrans")];
    let all = || entries(&tasks, &[], &ProjectTree::default(), &[]);
    let first = |query: &str| search(all(), query).found.remove(0);
    assert_eq!(first("shop-12").matched.as_deref(), Some("SHOP-12"));
    assert_eq!(first("dark").matched.as_deref(), Some("hp/dark"));
    assert_eq!(first("theme").matched, None);
    // The site of the ticket is not a word of the task.
    assert!(search(all(), "atlassian").found.is_empty());
}

#[test]
fn every_kind_is_found_with_its_scope() {
    let mut one = task("1", "Alpha task");
    one.document_names = vec![DocumentName {
        version: 1,
        execution: None,
        conclusion: String::new(),
        name: "plan.md".into(),
        title: "Alpha plan".into(),
        published_at: None,
        report: None,
    }];
    let group = |name: &str, parent: Option<&str>| ProjectGroup {
        name: name.into(),
        parent: parent.map(GroupId::from),
    };
    let tree = ProjectTree {
        groups: [
            (GroupId::from("g"), group("Clients", None)),
            (GroupId::from("h"), group("Alpha group", Some("g"))),
        ]
        .into(),
        placed: [(ProjectId::from("p"), GroupId::from("h"))].into(),
    };
    let mut agent = MockClient::new().agents(None).unwrap().remove(0);
    agent.name = "alpha-dev".into();
    let agents = [(Some(ProjectId::from("p")), agent.clone()), (None, agent)];
    let all = entries(&[one], &[project("p", "Alpha shop")], &tree, &agents);
    let found = search(all, "alpha").found;
    let seen: Vec<_> = found
        .iter()
        .map(|f| (f.entry.kind, f.entry.scope.as_str()))
        .collect();
    let everywhere = tr("ui.palette.every_project");
    assert_eq!(seen[1], (Kind::Project, "Clients / Alpha group"));
    assert_eq!(seen[2], (Kind::Group, "Clients"));
    assert!(seen.contains(&(Kind::Agent, "Alpha shop")));
    assert!(seen.contains(&(Kind::Agent, everywhere.as_str())));
    assert_eq!(seen[5], (Kind::Document, "Alpha task"));
    assert_eq!(found.len(), 6);
}

#[test]
fn a_scope_helps_but_never_answers_alone() {
    let mut one = task("1", "Import");
    one.own_projects = vec![ProjectId::from("p")];
    one.groups.clear();
    one.project_name = Some("Boutique".into());
    let tasks = [one];
    assert_eq!(names(&tasks, "import boutique"), ["Import"]);
    assert!(names(&tasks, "boutique").is_empty());
}

#[test]
fn many_tasks_give_a_short_list_and_the_rest_as_a_number() {
    let one = task("1", "Import");
    let tasks: Vec<BoardTask> = (0..2000)
        .map(|n| BoardTask {
            id: TaskId::from(format!("t{n}").as_str()),
            title: format!("Import des tickets numéro {n}"),
            ..one.clone()
        })
        .collect();
    let start = std::time::Instant::now();
    let all = entries(&tasks, &[], &ProjectTree::default(), &[]);
    let results = search(all, "import 19");
    let took = start.elapsed();
    assert_eq!(results.found.len(), SHOWN);
    assert!(results.more > 0);
    // Far above the real time, even in a debug build, and far below a freeze.
    assert!(took.as_millis() < 2000, "{took:?}");
    println!("2000 tasks: {took:?}");
}
