//! The real [`GitHost`]: pushes with git, opens pull requests with the command line tool the
//! human is already signed in to (`gh` for GitHub, `az` for Azure DevOps). HoneyPot stores no
//! token, and never pushes by force.
//!
//! The agents write the title and the text of a pull request: they reach the tools as one
//! argument or through a file, never through a shell.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use honeypot_core::pull_request::{PullEnd, PullRequest};
use honeypot_git::Repo;
use honeypot_i18n::{trf, trn};
use honeypot_process::{SpawnSpec, SupervisedChild, find_program};
use serde_json::Value;
use tempfile::NamedTempFile;
use tokio::io::AsyncReadExt;

use crate::actions::{GitHost, Lack, PrInfo, PrRequest, PushRequest, RemoteAction};
use crate::remote::{RemoteSite, encoded, host_of};

const LIMIT: Duration = Duration::from_secs(2 * 60);
/// What the sites accept, in characters: the rest is cut.
const TITLE_CHARS: usize = 250;
const GITHUB_BODY_CHARS: usize = 60_000;
const AZURE_BODY_CHARS: usize = 4_000;
/// Lines of a tool's output kept in an error.
const ERROR_LINES: usize = 20;

#[derive(Debug, Clone)]
pub struct CliGitHost {
    gh: String,
    az: String,
    limit: Duration,
}

impl Default for CliGitHost {
    fn default() -> Self {
        Self::with_programs("gh", "az")
    }
}

/// What the branch of a run has to offer.
struct Work {
    branch: String,
    /// Commits the main branch does not have.
    commits: bool,
    uncommitted: usize,
}

impl CliGitHost {
    /// Names looked for on the `PATH`, or full paths.
    pub fn with_programs(gh: impl Into<String>, az: impl Into<String>) -> Self {
        Self {
            gh: gh.into(),
            az: az.into(),
            limit: LIMIT,
        }
    }

    fn program(&self, site: &RemoteSite) -> Option<PathBuf> {
        match site {
            RemoteSite::GitHub { .. } => self.gh(),
            RemoteSite::AzureDevOps { .. } => self.az(),
        }
    }

    pub(crate) fn gh(&self) -> Option<PathBuf> {
        find_program(&self.gh)
    }

    pub(crate) fn az(&self) -> Option<PathBuf> {
        find_program(&self.az)
    }

    /// The site of a repository and the tool that talks to it.
    fn site(&self, repo: &Repo, branch: Option<&str>) -> Result<(RemoteSite, PathBuf), Lack> {
        self.site_of(&remote_url(repo, branch)?)
    }

    /// The same for an address.
    fn site_of(&self, url: &str) -> Result<(RemoteSite, PathBuf), Lack> {
        let site = RemoteSite::of(url).ok_or_else(|| match host_of(url) {
            Some(host) => Lack::UnsupportedHost { host },
            None => Lack::LocalFolder,
        })?;
        match self.program(&site) {
            Some(program) => Ok((site, program)),
            None => Err(Lack::MissingProgram {
                program: site.program(),
            }),
        }
    }

    /// Runs a tool and gives what it wrote.
    pub(crate) async fn run(
        &self,
        program: &Path,
        args: Vec<String>,
        dir: &Path,
    ) -> Result<String, String> {
        self.run_with(program, args, dir, &[]).await
    }

    /// [`Self::run`] with more environment variables.
    pub(crate) async fn run_with(
        &self,
        program: &Path,
        args: Vec<String>,
        dir: &Path,
        env: &[(&str, String)],
    ) -> Result<String, String> {
        let mut spec = SpawnSpec::new(program)
            .args(args)
            .cwd(dir)
            // Nobody is there to answer a question.
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("NO_COLOR", "1")
            .env("AZURE_CORE_NO_COLOR", "true");
        for (key, value) in crate::git_env::platform_git_config() {
            spec = spec.env(key, value);
        }
        for (key, value) in env {
            spec = spec.env(*key, value);
        }
        let mut child = SupervisedChild::spawn(&spec).map_err(|e| e.to_string())?;
        drop(child.stdin.take());
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let work = async {
            let (out, err) = tokio::join!(read(stdout), read(stderr));
            (child.wait().await, out, err)
        };
        let name = program.file_stem().unwrap_or_default().to_string_lossy();
        let Ok((status, out, err)) = tokio::time::timeout(self.limit, work).await else {
            let args = [
                ("program", name.into_owned()),
                ("seconds", self.limit.as_secs().to_string()),
            ];
            return Err(trf("engine.git_host.too_long", &args));
        };
        if status.map_err(|e| e.to_string())?.success() {
            return Ok(out);
        }
        let said = if err.trim().is_empty() { &out } else { &err };
        let lines: Vec<&str> = said.trim().lines().collect();
        let kept = lines[lines.len().saturating_sub(ERROR_LINES)..].join("\n");
        Err(format!("{name}: {kept}"))
    }

    async fn github(
        &self,
        gh: &Path,
        slug: &str,
        branch: &str,
        request: &PrRequest,
    ) -> Result<String, String> {
        let dir = &request.workdir;
        let list = [
            "pr",
            "list",
            &format!("--repo={slug}"),
            &format!("--head={branch}"),
            "--state=open",
            "--json=url,isCrossRepository",
        ];
        let open = json(&self.run(gh, owned(&list), dir).await?)?;
        // A branch of the same name in somebody's copy of the repository is another one.
        let ours = array(&open)
            .iter()
            .find(|pr| pr["isCrossRepository"] != Value::Bool(true));
        if let Some(url) = ours.and_then(|pr| pr["url"].as_str()) {
            return Ok(url.to_owned());
        }
        let body = text_file(&cut(&request.body, GITHUB_BODY_CHARS))?;
        let create = [
            "pr",
            "create",
            &format!("--repo={slug}"),
            &format!("--head={branch}"),
            &format!("--title={}", title(request)),
            &format!("--body-file={}", body.path().display()),
        ];
        let said = self.run(gh, owned(&create), dir).await?;
        said.lines()
            .rev()
            .map(str::trim)
            .find(|line| line.starts_with("https://"))
            .map(str::to_owned)
            .ok_or_else(|| unreadable(&said))
    }

    async fn azure(
        &self,
        az: &Path,
        (organization, project, repo): (&str, &str, &str),
        branch: &str,
        request: &PrRequest,
    ) -> Result<String, String> {
        let dir = &request.workdir;
        let place = [
            format!("--organization={organization}"),
            format!("--project={project}"),
            format!("--repository={repo}"),
            format!("--source-branch={branch}"),
            "--detect=false".to_owned(),
            "--output=json".to_owned(),
            "--only-show-errors".to_owned(),
        ];
        let url = |pr: &Value| {
            let id = pr["pullRequestId"].as_u64()?;
            let (project, repo) = (encoded(project), encoded(repo));
            Some(format!(
                "{organization}/{project}/_git/{repo}/pullrequest/{id}"
            ))
        };
        let mut list = owned(&["repos", "pr", "list", "--status=active"]);
        list.extend(place.clone());
        let open = json(&self.run(az, list, dir).await?)?;
        let ours = array(&open).iter().find(|pr| pr["forkSource"].is_null());
        if let Some(url) = ours.and_then(url) {
            return Ok(url);
        }
        // `az` is a script on Windows, where an argument cannot hold a line break; and it reads
        // a value starting with `@` as the name of a file. So both texts go through a file.
        let (title, body) = (
            text_file(&title(request))?,
            cut(&request.body, AZURE_BODY_CHARS),
        );
        let body = (!body.trim().is_empty())
            .then(|| text_file(&body))
            .transpose()?;
        let mut create = owned(&["repos", "pr", "create"]);
        create.push(format!("--title=@{}", title.path().display()));
        if let Some(body) = &body {
            create.push(format!("--description=@{}", body.path().display()));
        }
        create.extend(place);
        let said = self.run(az, create, dir).await?;
        url(&json(&said)?).ok_or_else(|| unreadable(&said))
    }
}

#[async_trait]
impl GitHost for CliGitHost {
    async fn push(&self, request: &PushRequest) -> Result<(), String> {
        let (dir, own_branch) = (request.workdir.clone(), request.branch.is_some());
        blocking(move || {
            let repo = open(&dir)?;
            // The branch of a run that changed nothing here stays out of the remote.
            if own_branch && !has_work(&work(&repo)?)? {
                return Ok(());
            }
            repo.push_branch().map_err(|e| e.to_string())
        })
        .await
    }

    async fn create_pr(&self, request: &PrRequest) -> Result<Option<PrInfo>, String> {
        let (host, dir) = (self.clone(), request.workdir.clone());
        let found = blocking(move || {
            let repo = open(&dir)?;
            let work = work(&repo)?;
            if !has_work(&work)? {
                return Ok(None);
            }
            let site = host.site(&repo, Some(&work.branch));
            Ok(Some((site.map_err(|lack| lack.text())?, work.branch)))
        })
        .await?;
        let Some(((site, program), branch)) = found else {
            return Ok(None);
        };
        let url = match &site {
            RemoteSite::GitHub { host, owner, repo } => {
                let slug = format!("{host}/{owner}/{repo}");
                self.github(&program, &slug, &branch, request).await?
            }
            RemoteSite::AzureDevOps {
                organization,
                project,
                repo,
            } => {
                let place = (organization.as_str(), project.as_str(), repo.as_str());
                self.azure(&program, place, &branch, request).await?
            }
        };
        Ok(Some(PrInfo { url }))
    }

    async fn open_pulls(
        &self,
        repo: &Path,
        branches: &[String],
    ) -> Result<Vec<PullRequest>, String> {
        let (host, dir) = (self.clone(), repo.to_owned());
        let branch = branches.first().cloned();
        let (site, program) = blocking(move || {
            let repo = open(&dir)?;
            host.site(&repo, branch.as_deref()).map_err(|l| l.text())
        })
        .await?;
        match &site {
            RemoteSite::GitHub {
                host,
                owner,
                repo: name,
            } => {
                let place = (host.as_str(), owner.as_str(), name.as_str());
                self.github_pulls(&program, place, branches, repo).await
            }
            RemoteSite::AzureDevOps {
                organization,
                project,
                repo: name,
            } => {
                let place = (organization.as_str(), project.as_str(), name.as_str());
                self.azure_pulls(&program, place, branches, repo).await
            }
        }
    }

    async fn pull_end(&self, repo: &Path, number: u64) -> Result<Option<PullEnd>, String> {
        let (host, dir) = (self.clone(), repo.to_owned());
        let (site, program) = blocking(move || {
            let repo = open(&dir)?;
            host.site(&repo, None).map_err(|l| l.text())
        })
        .await?;
        self.end_of(&site, &program, number, repo).await
    }

    fn lacks(&self, action: RemoteAction, repo: &Path, own_branch: bool) -> Option<Lack> {
        let Ok(repo) = Repo::open(repo) else {
            return Some(Lack::NoRemote);
        };
        // The branch of a new worktree follows no remote yet.
        let branch = if own_branch {
            None
        } else {
            repo.current_branch().ok().flatten()
        };
        let url = remote_url(&repo, branch.as_deref()).ok();
        self.lacks_for(action, url.as_deref())
    }

    fn lacks_for(&self, action: RemoteAction, remote_url: Option<&str>) -> Option<Lack> {
        let Some(url) = remote_url else {
            return Some(Lack::NoRemote);
        };
        match action {
            RemoteAction::Push => None,
            RemoteAction::PullRequest => self.site_of(url).err(),
        }
    }
}

fn remote_url(repo: &Repo, branch: Option<&str>) -> Result<String, Lack> {
    match repo.remote_url(branch) {
        Ok(Some(url)) => Ok(url),
        Ok(None) | Err(_) => Err(Lack::NoRemote),
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

fn open(dir: &Path) -> Result<Repo, String> {
    Repo::open(dir).map_err(|e| e.to_string())
}

fn work(repo: &Repo) -> Result<Work, String> {
    let state = repo.work_state().map_err(|e| e.to_string())?;
    Ok(Work {
        // The same words as the push, for the same situation.
        branch: state
            .branch
            .ok_or_else(|| honeypot_git::ActionError::DetachedHead.to_string())?,
        commits: state.to_merge > 0,
        uncommitted: state.files.len(),
    })
}

/// Is there something to publish? Files changed and never committed are work left behind: an
/// error, so that nobody believes they were sent.
fn has_work(work: &Work) -> Result<bool, String> {
    if !work.commits && work.uncommitted > 0 {
        return Err(trn("engine.git_host.not_committed", work.uncommitted));
    }
    Ok(work.commits)
}

async fn read(source: Option<impl tokio::io::AsyncRead + Unpin>) -> String {
    let mut bytes = Vec::new();
    if let Some(mut source) = source {
        // What was read before an error still says something.
        let _ = source.read_to_end(&mut bytes).await;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(crate) fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

/// The title on one line.
fn title(request: &PrRequest) -> String {
    let line = request.title.split_whitespace().collect::<Vec<_>>();
    cut(&line.join(" "), TITLE_CHARS)
}

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max - 1).collect();
    format!("{kept}…")
}

/// A file only for the tool, removed when dropped.
pub(crate) fn text_file(text: &str) -> Result<NamedTempFile, String> {
    let write = || {
        let mut file = tempfile::Builder::new()
            .prefix("honeypot-")
            .suffix(".md")
            .tempfile()?;
        file.write_all(text.as_bytes())?;
        file.flush()?;
        Ok(file)
    };
    write().map_err(|e: std::io::Error| e.to_string())
}

pub(crate) fn json(text: &str) -> Result<Value, String> {
    serde_json::from_str(text.trim()).map_err(|_| unreadable(text))
}

pub(crate) fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn unreadable(said: &str) -> String {
    let said = cut(said.trim(), 300);
    trf("engine.git_host.unreadable", &[("text", said)])
}
