//! Which site hosts a repository, read from the URL of its remote.

/// A site HoneyPot can open a pull request on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteSite {
    GitHub {
        /// `github.com`, or the host of a GitHub Enterprise.
        host: String,
        owner: String,
        repo: String,
    },
    AzureDevOps {
        /// `https://dev.azure.com/<organization>`.
        organization: String,
        project: String,
        repo: String,
    },
}

/// The host of a remote, without the user or the token the URL may hold. `None` for a folder.
pub fn host_of(url: &str) -> Option<String> {
    split(url).map(|(host, _)| host)
}

/// The online repository behind a remote, the same on every machine that has a copy of it,
/// whatever way it is reached: `github.com/acme/app`. No user, no token. `None` for a folder.
///
/// Hosts do not agree on capitals: compare two of them without.
pub fn origin_of(url: &str) -> Option<String> {
    match RemoteSite::of(url) {
        Some(RemoteSite::GitHub { host, owner, repo }) => Some(format!("{host}/{owner}/{repo}")),
        Some(RemoteSite::AzureDevOps {
            organization,
            project,
            repo,
        }) => {
            let organization = organization.strip_prefix("https://")?;
            Some(if project == repo {
                format!("{organization}/{repo}")
            } else {
                format!("{organization}/{project}/{repo}")
            })
        }
        None => {
            let (host, path) = split(url)?;
            let path = decoded(path.trim_matches('/'));
            let path = path.strip_suffix(".git").unwrap_or(&path);
            (!path.is_empty()).then(|| format!("{host}/{path}"))
        }
    }
}

impl RemoteSite {
    /// `None`: another host, or a folder.
    pub fn of(url: &str) -> Option<Self> {
        let (host, path) = split(url)?;
        let parts: Vec<String> = path
            .split('/')
            .filter(|p| !p.is_empty())
            .map(decoded)
            .collect();
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        if let Some(host) = github_host(&host) {
            let [owner, repo] = parts[..] else {
                return None;
            };
            return Some(Self::GitHub {
                host,
                owner: owner.to_owned(),
                repo: repo.strip_suffix(".git").unwrap_or(repo).to_owned(),
            });
        }
        let azure = |organization: &str, project: &str, repo: &str| {
            Some(Self::AzureDevOps {
                organization: format!("https://dev.azure.com/{}", encoded(organization)),
                project: project.to_owned(),
                repo: repo.to_owned(),
            })
        };
        match host.as_str() {
            "dev.azure.com" => match parts[..] {
                [organization, project, "_git", repo] => azure(organization, project, repo),
                // A repository with the name of its project.
                [organization, "_git", repo] => azure(organization, repo, repo),
                _ => None,
            },
            "ssh.dev.azure.com" | "vs-ssh.visualstudio.com" => match parts[..] {
                ["v3", organization, project, repo] => azure(organization, project, repo),
                _ => None,
            },
            _ => {
                let organization = host.strip_suffix(".visualstudio.com")?;
                let parts = match &parts[..] {
                    [first, rest @ ..] if first.eq_ignore_ascii_case("DefaultCollection") => rest,
                    all => all,
                };
                match parts {
                    [project, "_git", repo] => azure(organization, project, repo),
                    ["_git", repo] => azure(organization, repo, repo),
                    _ => None,
                }
            }
        }
    }

    /// The command line tool that opens a pull request there.
    pub fn program(&self) -> &'static str {
        match self {
            Self::GitHub { .. } => "gh",
            Self::AzureDevOps { .. } => "az",
        }
    }
}

/// The host (lower case) and the path of `https://user@host:port/path`, `ssh://…` or
/// `user@host:path`.
pub(crate) fn split(url: &str) -> Option<(String, String)> {
    let url = url.trim();
    let (host, path) = match url.split_once("://") {
        Some((scheme, _)) if scheme.eq_ignore_ascii_case("file") => return None,
        Some((_, rest)) => {
            let (authority, path) = rest.split_once('/')?;
            let host = authority.rsplit('@').next()?;
            (host.split(':').next()?, path)
        }
        None => {
            let (authority, path) = url.split_once(':')?;
            // `C:\repo`, `C:/repo` and `./a:b` are folders.
            if authority.len() < 2 || authority.contains(['/', '\\']) {
                return None;
            }
            (authority.rsplit('@').next()?, path)
        }
    };
    (!host.is_empty()).then(|| (host.to_ascii_lowercase(), path.to_owned()))
}

/// The GitHub host behind the one of a URL: `github.com-work` is an SSH alias people make to
/// use two accounts.
pub(crate) fn github_host(host: &str) -> Option<String> {
    let public = ["github.com", "www.github.com", "ssh.github.com"].contains(&host)
        || host.starts_with("github.com-");
    if public {
        return Some("github.com".to_owned());
    }
    (host.starts_with("github.") || host.ends_with(".ghe.com")).then(|| host.to_owned())
}

/// `My%20project` gives "My project".
pub(crate) fn decoded(part: &str) -> String {
    let bytes = part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%')
            .then(|| part.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(hex.unwrap_or(bytes[at]));
        at += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One part of the path of a URL.
pub(crate) fn encoded(part: &str) -> String {
    use std::fmt::Write as _;
    part.bytes().fold(String::new(), |mut out, byte| {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn github(host: &str) -> Option<RemoteSite> {
        Some(RemoteSite::GitHub {
            host: host.into(),
            owner: "acme".into(),
            repo: "app".into(),
        })
    }

    fn azure(project: &str, repo: &str) -> Option<RemoteSite> {
        Some(RemoteSite::AzureDevOps {
            organization: "https://dev.azure.com/acme".into(),
            project: project.into(),
            repo: repo.into(),
        })
    }

    #[test]
    fn a_github_remote_is_read_in_all_its_forms() {
        for url in [
            "https://github.com/acme/app.git",
            "https://github.com/acme/app/",
            "https://someone:token@github.com/acme/app",
            "git@github.com:acme/app.git",
            "ssh://git@github.com/acme/app.git",
            "ssh://git@ssh.github.com:443/acme/app.git",
            "git@github.com-work:acme/app.git",
        ] {
            assert_eq!(RemoteSite::of(url), github("github.com"), "{url}");
        }
        let enterprise = RemoteSite::of("https://github.acme.example/acme/app.git");
        assert_eq!(enterprise, github("github.acme.example"));
    }

    #[test]
    fn an_azure_devops_remote_is_read_in_all_its_forms() {
        for url in [
            "https://dev.azure.com/acme/My%20project/_git/app",
            "https://acme@dev.azure.com/acme/My%20project/_git/app",
            "git@ssh.dev.azure.com:v3/acme/My%20project/app",
            "acme@vs-ssh.visualstudio.com:v3/acme/My%20project/app",
            "https://acme.visualstudio.com/My%20project/_git/app",
            "https://acme.visualstudio.com/DefaultCollection/My%20project/_git/app",
        ] {
            assert_eq!(RemoteSite::of(url), azure("My project", "app"), "{url}");
        }
        let short = RemoteSite::of("https://dev.azure.com/acme/_git/app");
        assert_eq!(short, azure("app", "app"));
    }

    #[test]
    fn other_hosts_and_folders_are_not_supported() {
        for url in [
            "https://gitlab.com/acme/app.git",
            "https://notgithub.com/acme/app.git",
            "C:/repos/app.git",
            r"C:\repos\app.git",
            "/srv/git/app.git",
            "file:///srv/git/app.git",
            "../app.git",
            "",
        ] {
            assert_eq!(RemoteSite::of(url), None, "{url}");
        }
    }

    #[test]
    fn every_way_to_reach_a_repository_gives_the_same_origin() {
        let same = |urls: &[&str], origin: &str| {
            for url in urls {
                assert_eq!(origin_of(url).as_deref(), Some(origin), "{url}");
            }
        };
        same(
            &[
                "https://someone:token@github.com/acme/app.git",
                "git@github.com-work:acme/app.git",
                "ssh://git@ssh.github.com:443/acme/app",
            ],
            "github.com/acme/app",
        );
        same(
            &[
                "https://acme.visualstudio.com/My%20project/_git/app",
                "git@ssh.dev.azure.com:v3/acme/My%20project/app",
            ],
            "dev.azure.com/acme/My project/app",
        );
        same(
            &[
                "https://me:secret@GitLab.com/group/sub/app.git",
                "git@gitlab.com:group/sub/app.git/",
                "ssh://git@gitlab.com:2222/group/sub/app",
            ],
            "gitlab.com/group/sub/app",
        );
        assert_eq!(origin_of("C:/repos/app.git"), None);
        assert_eq!(origin_of("/srv/git/app.git"), None);
    }

    #[test]
    fn the_host_is_told_without_the_secret_of_the_url() {
        let host = host_of("https://me:secret@gitlab.com/acme/app");
        assert_eq!(host.as_deref(), Some("gitlab.com"));
        assert_eq!(host_of("C:/repos/app.git"), None);
    }
}
