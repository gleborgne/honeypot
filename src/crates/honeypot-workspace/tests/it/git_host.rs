//! Push and pull request, against a bare repository and stand-ins for `gh` and `az`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use honeypot_core::ExecutionId;
use honeypot_workspace::actions::{GitHost, Lack, PrRequest, PushRequest, RemoteAction};
use honeypot_workspace::git_host::CliGitHost;
use tempfile::TempDir;

use crate::fake_site::{Tool, git};

const GITHUB: &str = "https://github.com/acme/shop.git";
const AZURE: &str = "https://acme@dev.azure.com/acme/Big%20Shop/_git/web";
const BRANCH: &str = "hp/task/run-1";
/// What an agent may write: quotes, a variable, a command, a line break.
const TITLE: &str = "@evil \"quoted\" %PATH% & calc $(whoami) `id`";
const BODY: &str = "First \"line\"\n\n- 100% & more | > out.txt\n- $(whoami) é";

struct Place {
    tmp: TempDir,
    repo: PathBuf,
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn main_template() -> PathBuf {
    static TPL: OnceLock<TempDir> = OnceLock::new();
    TPL.get_or_init(|| {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        commit(&repo, "README.md");
        tmp
    })
    .path()
    .join("repo")
}

fn branch_template() -> PathBuf {
    static TPL: OnceLock<TempDir> = OnceLock::new();
    TPL.get_or_init(|| {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        copy_dir(&main_template(), &repo);
        git(&repo, &["switch", "-q", "-c", BRANCH]);
        commit(&repo, "feature.txt");
        tmp
    })
    .path()
    .join("repo")
}

fn bare_template() -> PathBuf {
    static TPL: OnceLock<TempDir> = OnceLock::new();
    TPL.get_or_init(|| {
        let tmp = tempfile::tempdir().unwrap();
        let bare = tmp.path().join("remote.git");
        std::fs::create_dir_all(&bare).unwrap();
        git(&bare, &["init", "-q", "--bare", "-b", "main"]);
        tmp
    })
    .path()
    .join("remote.git")
}

/// A repository on the branch of a run, with one commit to publish.
fn place(url: &str) -> Place {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    let bare = tmp.path().join("remote.git");
    copy_dir(&branch_template(), &repo);
    copy_dir(&bare_template(), &bare);
    let cfg = repo.join(".git/config");
    let mut text = std::fs::read_to_string(&cfg).unwrap();
    let bare_url = bare.display().to_string().replace('\\', "/");
    text.push_str(&format!(
        "\n[remote \"origin\"]\n\turl = {url}\n\tpushurl = {bare_url}\n"
    ));
    std::fs::write(&cfg, text).unwrap();
    Place { tmp, repo }
}

/// A repository with its first commit, without a remote.
fn bare_place() -> Place {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    copy_dir(&main_template(), &repo);
    Place { tmp, repo }
}

fn commit(repo: &Path, file: &str) {
    std::fs::write(repo.join(file), "text\n").unwrap();
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "-m", file]);
}

impl Place {
    fn push(&self) -> PushRequest {
        PushRequest {
            execution: ExecutionId::from("e1"),
            repo: "shop".into(),
            workdir: self.repo.clone(),
            branch: Some(BRANCH.into()),
        }
    }

    fn pr(&self) -> PrRequest {
        PrRequest {
            execution: ExecutionId::from("e1"),
            repo: "shop".into(),
            workdir: self.repo.clone(),
            branch: Some(BRANCH.into()),
            title: TITLE.into(),
            body: BODY.into(),
        }
    }

    fn remote(&self) -> PathBuf {
        self.tmp.path().join("remote.git")
    }

    fn remote_branches(&self) -> String {
        git(&self.remote(), &["branch", "--format=%(refname:short)"])
    }
}

#[tokio::test]
async fn the_branch_of_a_run_is_pushed_and_never_by_force() {
    let place = place(GITHUB);
    let host = Tool::gh().host();
    host.push(&place.push()).await.unwrap();
    assert_eq!(place.remote_branches(), BRANCH);
    let sent = git(&place.remote(), &["rev-parse", BRANCH]);
    assert_eq!(sent, git(&place.repo, &["rev-parse", "HEAD"]));

    // Another history of the same branch: git refuses, and the remote keeps what it had.
    git(&place.repo, &["reset", "-q", "--hard", "main"]);
    commit(&place.repo, "other.txt");
    host.push(&place.push()).await.unwrap_err();
    assert_eq!(git(&place.remote(), &["rev-parse", BRANCH]), sent);
}

#[tokio::test]
async fn github_gets_one_pull_request_with_the_texts_untouched() {
    let (place, gh) = (place(GITHUB), Tool::gh());
    let first = gh.host().create_pr(&place.pr()).await.unwrap().unwrap();
    assert_eq!(first.url, "https://github.com/acme/shop/pull/7");
    assert_eq!(gh.read("title.txt"), TITLE);
    assert_eq!(gh.read("body.txt"), BODY);
    let create = gh.calls("create").remove(0);
    assert!(create.contains("--repo=github.com/acme/shop"), "{create}");
    assert!(create.contains("--head=hp/task/run-1"), "{create}");

    // A second try finds the one that is open.
    let second = gh.host().create_pr(&place.pr()).await.unwrap().unwrap();
    assert_eq!(second, first);
    assert_eq!(gh.calls("create").len(), 1);
}

#[tokio::test]
async fn azure_devops_gets_one_pull_request_with_the_texts_untouched() {
    let (place, az) = (place(AZURE), Tool::az());
    let first = az.host().create_pr(&place.pr()).await.unwrap().unwrap();
    assert_eq!(
        first.url,
        "https://dev.azure.com/acme/Big%20Shop/_git/web/pullrequest/12"
    );
    assert_eq!(az.read("title.txt"), TITLE);
    assert_eq!(az.read("body.txt"), BODY);
    let create = az.calls("create").remove(0);
    for part in [
        "--organization=https://dev.azure.com/acme",
        "--project=Big Shop",
        "--repository=web",
        "--source-branch=hp/task/run-1",
    ] {
        assert!(create.contains(part), "{part}: {create}");
    }

    let second = az.host().create_pr(&place.pr()).await.unwrap().unwrap();
    assert_eq!(second, first);
    assert_eq!(az.calls("create").len(), 1);
}

#[tokio::test]
async fn a_branch_of_the_same_name_in_a_fork_is_not_ours() {
    let (place, gh) = (place(GITHUB), Tool::gh());
    let fork = r#"[{"url":"https://github.com/acme/shop/pull/1","isCrossRepository":true}]"#;
    gh.write("open.json", fork);
    let pr = gh.host().create_pr(&place.pr()).await.unwrap().unwrap();
    assert_eq!(pr.url, "https://github.com/acme/shop/pull/7");
}

#[tokio::test]
async fn what_the_tool_refuses_is_said() {
    let (place, gh) = (place(GITHUB), Tool::gh());
    gh.write("refuse.txt", "To get started, please run: gh auth login");
    let why = gh.host().create_pr(&place.pr()).await.unwrap_err();
    assert!(why.contains("gh auth login"), "{why}");
}

#[tokio::test]
async fn a_repository_the_run_did_not_touch_is_left_alone() {
    let (place, gh) = (place(GITHUB), Tool::gh());
    git(&place.repo, &["reset", "-q", "--hard", "main"]);
    gh.host().push(&place.push()).await.unwrap();
    assert_eq!(gh.host().create_pr(&place.pr()).await.unwrap(), None);
    assert_eq!(place.remote_branches(), "");
    assert_eq!(gh.read("calls.txt"), "");

    // Work without any commit is not "nothing": it would be lost in silence.
    std::fs::write(place.repo.join("README.md"), "changed\n").unwrap();
    gh.host().push(&place.push()).await.unwrap_err();
    gh.host().create_pr(&place.pr()).await.unwrap_err();
}

#[test]
fn what_is_missing_is_known_before_the_run() {
    let push = RemoteAction::Push;
    let pr = RemoteAction::PullRequest;
    let gh = Tool::gh();
    let lacks = |url: Option<&str>, host: &CliGitHost, action| {
        let place = bare_place();
        if let Some(url) = url {
            git(&place.repo, &["remote", "add", "origin", url]);
        }
        let found = host.lacks(action, &place.repo, true);
        // Read from the repository, or known already.
        assert_eq!(host.lacks_for(action, url), found);
        found
    };
    assert_eq!(lacks(None, &gh.host(), push), Some(Lack::NoRemote));
    assert_eq!(lacks(None, &gh.host(), pr), Some(Lack::NoRemote));
    assert_eq!(lacks(Some(GITHUB), &gh.host(), pr), None);

    let gitlab = Some("git@gitlab.com:acme/shop.git");
    let host = "gitlab.com".to_owned();
    assert_eq!(
        lacks(gitlab, &gh.host(), pr),
        Some(Lack::UnsupportedHost { host })
    );
    // A plain push works on any host.
    assert_eq!(lacks(gitlab, &gh.host(), push), None);
    assert_eq!(
        lacks(Some("../elsewhere"), &gh.host(), pr),
        Some(Lack::LocalFolder)
    );

    let none = CliGitHost::with_programs("no-such-gh", "no-such-az");
    for (url, program) in [(GITHUB, "gh"), (AZURE, "az")] {
        assert_eq!(
            lacks(Some(url), &none, pr),
            Some(Lack::MissingProgram { program })
        );
        assert_eq!(lacks(Some(url), &none, push), None);
    }
}

#[tokio::test]
async fn github_is_asked_about_the_branches_in_one_call() {
    let (place, gh) = (place(GITHUB), Tool::gh());
    let pull = |number: u32, fork: bool| {
        format!(
            r#"{{"number":{number},"title":"T","url":"u{number}","isCrossRepository":{fork},
            "headRefName":"{BRANCH}","headRefOid":"abc","baseRefName":"main"}}"#
        )
    };
    let nodes = format!("{},{}", pull(1, true), pull(2, false));
    gh.write(
        "graphql.json",
        &format!(
            r#"{{"data":{{"repository":{{"b0":{{"nodes":[{nodes}]}},"b1":{{"nodes":[]}}}}}}}}"#
        ),
    );
    let branches = [BRANCH.to_owned(), "hp/other".to_owned()];
    let host = gh.host();
    let pulls = host.open_pulls(&place.repo, &branches).await.unwrap();
    assert_eq!(pulls.len(), 1, "the one of the fork is not ours");
    assert_eq!((pulls[0].number, pulls[0].target.as_str()), (2, "main"));
    let calls = gh.calls("graphql");
    assert_eq!(calls.len(), 1);
    for part in ["owner=acme", "name=shop", "b0=hp/task/run-1", "b1=hp/other"] {
        assert!(calls[0].contains(part), "{part}: {}", calls[0]);
    }
}

#[tokio::test]
async fn azure_devops_is_asked_about_the_tests_and_the_remarks() {
    let (place, az) = (place(AZURE), Tool::az());
    az.write(
        "open.json",
        &format!(
            r#"[{{"pullRequestId":12,"title":"T","sourceRefName":"refs/heads/{BRANCH}",
            "targetRefName":"refs/heads/main","lastMergeSourceCommit":{{"commitId":"abc"}}}},
            {{"pullRequestId":13,"sourceRefName":"refs/heads/other"}}]"#
        ),
    );
    az.write(
        "policies.json",
        r#"[{"status":"approved","configuration":{"type":{"displayName":"Build"}}}]"#,
    );
    az.write(
        "threads.json",
        r#"{"value":[{"id":3,"status":"active","comments":[{"content":"Why?"}]}]}"#,
    );
    let host = az.host();
    let pulls = host
        .open_pulls(&place.repo, &[BRANCH.to_owned()])
        .await
        .unwrap();
    assert_eq!(pulls.len(), 1);
    let pull = &pulls[0];
    assert_eq!((pull.head.as_str(), pull.remarks.len()), ("abc", 1));
    let url = "https://dev.azure.com/acme/Big%20Shop/_git/web/pullrequest/12";
    assert_eq!(pull.url, url);
    let threads = az.calls("--resource=pullRequestThreads").remove(0);
    for part in [
        "\"project=Big Shop\"",
        "\"repositoryId=web\"",
        "\"pullRequestId=12\"",
    ] {
        assert!(threads.contains(part), "{part}: {threads}");
    }
}
