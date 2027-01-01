//! Reads the open pull requests on their site, with the tool the user is signed in to: tests,
//! review and remarks. Nothing is written there.

use std::path::Path;

use honeypot_core::pull_request::{
    FailedTest, PullEnd, PullRemark, PullRequest, PullReview, PullTests,
};
use serde_json::Value;

use crate::git_host::{CliGitHost, array, json, owned};
use crate::remote::{RemoteSite, encoded};

/// Branches asked about in one call.
const BRANCHES_PER_CALL: usize = 20;
/// Longest remark kept, in characters.
const REMARK_CHARS: usize = 4_000;

/// What GitHub is asked of one branch.
const GITHUB_PULL: &str = "nodes{number title url isDraft isCrossRepository headRefName \
headRefOid baseRefName reviewDecision commits(last:1){nodes{commit{statusCheckRollup{state \
contexts(first:100){nodes{__typename ... on CheckRun{name conclusion detailsUrl} ... on \
StatusContext{context state targetUrl}}}}}}} reviewThreads(first:100){nodes{id isResolved path \
line comments(first:20){nodes{author{login} authorAssociation body}}}} \
latestReviews(first:20){nodes{id state body authorAssociation author{login}}}}";

impl CliGitHost {
    pub(crate) async fn github_pulls(
        &self,
        gh: &Path,
        (host, owner, repo): (&str, &str, &str),
        branches: &[String],
        dir: &Path,
    ) -> Result<Vec<PullRequest>, String> {
        let mut found = Vec::new();
        for some in branches.chunks(BRANCHES_PER_CALL) {
            let mut declared = String::from("$owner:String!,$name:String!");
            let mut asked = String::new();
            let mut args = owned(&["api", "graphql"]);
            args.push(format!("--hostname={host}"));
            args.push(format!("--raw-field=owner={owner}"));
            args.push(format!("--raw-field=name={repo}"));
            for (n, branch) in some.iter().enumerate() {
                declared.push_str(&format!(",$b{n}:String!"));
                asked.push_str(&format!(
                    " b{n}:pullRequests(states:OPEN,first:5,headRefName:$b{n}){{{GITHUB_PULL}}}"
                ));
                args.push(format!("--raw-field=b{n}={branch}"));
            }
            args.push(format!(
                "--raw-field=query=query({declared}){{repository(owner:$owner,name:$name){{{asked}}}}}"
            ));
            let said = json(&self.run(gh, args, dir).await?)?;
            let repository = &said["data"]["repository"];
            for n in 0..some.len() {
                let pulls = array(&repository[format!("b{n}")]["nodes"]);
                // A branch of the same name in somebody's copy of the repository is another one.
                let ours = pulls.iter().find(|p| p["isCrossRepository"] != true);
                found.extend(ours.and_then(github_pull));
            }
        }
        Ok(found)
    }

    pub(crate) async fn azure_pulls(
        &self,
        az: &Path,
        (organization, project, repo): (&str, &str, &str),
        branches: &[String],
        dir: &Path,
    ) -> Result<Vec<PullRequest>, String> {
        let common = [
            format!("--organization={organization}"),
            "--detect=false".to_owned(),
            "--output=json".to_owned(),
            "--only-show-errors".to_owned(),
        ];
        let mut list = owned(&["repos", "pr", "list", "--status=active", "--top=500"]);
        list.push(format!("--project={project}"));
        list.push(format!("--repository={repo}"));
        list.extend(common.clone());
        let open = json(&self.run(az, list, dir).await?)?;
        let mut found = Vec::new();
        for pr in array(&open).iter().filter(|p| p["forkSource"].is_null()) {
            let (Some(id), Some(branch)) = (
                pr["pullRequestId"].as_u64(),
                branch_name(&pr["sourceRefName"]),
            ) else {
                continue;
            };
            if !branches.contains(&branch) {
                continue;
            }
            let mut policies = owned(&["repos", "pr", "policy", "list"]);
            policies.push(format!("--id={id}"));
            policies.extend(common.clone());
            let policies = json(&self.run(az, policies, dir).await?)?;
            let mut threads = owned(&["devops", "invoke", "--area=git"]);
            threads.push("--resource=pullRequestThreads".to_owned());
            threads.push("--api-version=7.0".to_owned());
            threads.push("--route-parameters".to_owned());
            threads.push(format!("project={project}"));
            threads.push(format!("repositoryId={repo}"));
            threads.push(format!("pullRequestId={id}"));
            threads.extend(common.clone());
            let threads = json(&self.run(az, threads, dir).await?)?;
            let url = format!(
                "{organization}/{}/_git/{}/pullrequest/{id}",
                encoded(project),
                encoded(repo)
            );
            found.push(PullRequest {
                number: id,
                url,
                title: text(&pr["title"]),
                branch,
                target: branch_name(&pr["targetRefName"]).unwrap_or_default(),
                head: text(&pr["lastMergeSourceCommit"]["commitId"]),
                draft: pr["isDraft"] == true,
                tests: azure_tests(array(&policies)),
                review: azure_review(array(&pr["reviewers"])),
                remarks: azure_remarks(array(&threads["value"])),
            });
        }
        Ok(found)
    }

    /// How a pull request ended. `None`: it is still open.
    pub(crate) async fn end_of(
        &self,
        site: &RemoteSite,
        program: &Path,
        number: u64,
        dir: &Path,
    ) -> Result<Option<PullEnd>, String> {
        let (args, key) = match site {
            RemoteSite::GitHub { host, owner, repo } => {
                let mut args = owned(&["pr", "view"]);
                args.push(number.to_string());
                args.push(format!("--repo={host}/{owner}/{repo}"));
                args.push("--json=state".to_owned());
                (args, "state")
            }
            RemoteSite::AzureDevOps { organization, .. } => {
                let mut args = owned(&["repos", "pr", "show", "--detect=false"]);
                args.push(format!("--id={number}"));
                args.push(format!("--organization={organization}"));
                args.extend(owned(&["--output=json", "--only-show-errors"]));
                (args, "status")
            }
        };
        let said = json(&self.run(program, args, dir).await?)?;
        end_named(said[key].as_str().unwrap_or_default())
    }
}

/// The words of GitHub, then those of Azure DevOps.
fn end_named(state: &str) -> Result<Option<PullEnd>, String> {
    match state {
        "MERGED" | "completed" => Ok(Some(PullEnd::Merged)),
        "CLOSED" | "abandoned" => Ok(Some(PullEnd::Closed)),
        "OPEN" | "active" => Ok(None),
        other => Err(format!("unknown state of a pull request: {other:?}")),
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn cut(text: &str) -> String {
    text.trim().chars().take(REMARK_CHARS).collect()
}

fn branch_name(value: &Value) -> Option<String> {
    let name = value.as_str()?;
    Some(name.strip_prefix("refs/heads/").unwrap_or(name).to_owned())
}

fn github_pull(pr: &Value) -> Option<PullRequest> {
    let rollup = &pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"];
    let mut remarks: Vec<PullRemark> = array(&pr["reviewThreads"]["nodes"])
        .iter()
        .filter(|t| t["isResolved"] != true)
        .filter_map(|thread| {
            let comments = array(&thread["comments"]["nodes"]);
            let first = comments.first()?;
            let words: Vec<String> = comments.iter().map(|c| text(&c["body"])).collect();
            Some(PullRemark {
                // An answer in the thread is something new to handle.
                id: format!("{}:{}", text(&thread["id"]), comments.len()),
                author: text(&first["author"]["login"]),
                text: cut(&words.join("\n\n")),
                file: thread["path"].as_str().map(str::to_owned),
                line: line(&thread["line"]),
                trusted: comments.iter().all(github_member),
            })
        })
        .collect();
    let reviews = array(&pr["latestReviews"]["nodes"]).iter();
    remarks.extend(
        reviews
            .filter(|r| r["state"] == "CHANGES_REQUESTED" && !text(&r["body"]).trim().is_empty())
            .map(|review| PullRemark {
                id: text(&review["id"]),
                author: text(&review["author"]["login"]),
                text: cut(&text(&review["body"])),
                file: None,
                line: None,
                trusted: github_member(review),
            }),
    );
    Some(PullRequest {
        number: pr["number"].as_u64()?,
        url: text(&pr["url"]),
        title: text(&pr["title"]),
        branch: text(&pr["headRefName"]),
        target: text(&pr["baseRefName"]),
        head: text(&pr["headRefOid"]),
        draft: pr["isDraft"] == true,
        tests: github_tests(rollup),
        review: match pr["reviewDecision"].as_str() {
            Some("APPROVED") => PullReview::Approved,
            Some("CHANGES_REQUESTED") => PullReview::ChangesRequested,
            _ => PullReview::Waiting,
        },
        remarks,
    })
}

fn line(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|n| u32::try_from(n).ok())
}

/// May its author write in the repository?
fn github_member(said: &Value) -> bool {
    matches!(
        said["authorAssociation"].as_str(),
        Some("OWNER" | "MEMBER" | "COLLABORATOR")
    )
}

fn github_tests(rollup: &Value) -> PullTests {
    match rollup["state"].as_str() {
        None => PullTests::None,
        Some("SUCCESS") => PullTests::Passed,
        Some("FAILURE" | "ERROR") => {
            let failed = array(&rollup["contexts"]["nodes"])
                .iter()
                .filter_map(|c| {
                    let bad = |key: &str| {
                        matches!(
                            c[key].as_str(),
                            Some(
                                "FAILURE"
                                    | "ERROR"
                                    | "TIMED_OUT"
                                    | "STARTUP_FAILURE"
                                    | "ACTION_REQUIRED"
                                    | "CANCELLED"
                            )
                        )
                    };
                    let (name, url) = match c["__typename"].as_str() {
                        Some("CheckRun") if bad("conclusion") => ("name", "detailsUrl"),
                        Some("StatusContext") if bad("state") => ("context", "targetUrl"),
                        _ => return None,
                    };
                    Some(FailedTest {
                        name: text(&c[name]),
                        url: c[url].as_str().map(str::to_owned),
                    })
                })
                .collect();
            PullTests::Failed { failed }
        }
        Some(_) => PullTests::Running,
    }
}

/// The builds and the statuses the branch asks for; the other policies are about the review.
fn azure_tests(policies: &[Value]) -> PullTests {
    let tests: Vec<&Value> = policies
        .iter()
        .filter(|p| {
            let kind = p["configuration"]["type"]["displayName"].as_str();
            matches!(kind, Some("Build" | "Status")) && p["status"] != "notApplicable"
        })
        .collect();
    let failed: Vec<FailedTest> = tests
        .iter()
        .filter(|p| matches!(p["status"].as_str(), Some("rejected" | "broken")))
        .map(|p| {
            let settings = &p["configuration"]["settings"];
            let name = ["displayName", "defaultDisplayName", "statusName"]
                .iter()
                .find_map(|key| settings[*key].as_str())
                .or_else(|| p["context"]["buildDefinitionName"].as_str());
            FailedTest {
                name: name.unwrap_or("Build").to_owned(),
                url: None,
            }
        })
        .collect();
    if !failed.is_empty() {
        PullTests::Failed { failed }
    } else if tests.is_empty() {
        PullTests::None
    } else if tests.iter().all(|p| p["status"] == "approved") {
        PullTests::Passed
    } else {
        PullTests::Running
    }
}

/// 10 and 5 approve, -5 waits for the author, -10 rejects.
fn azure_review(reviewers: &[Value]) -> PullReview {
    let votes = || reviewers.iter().filter_map(|r| r["vote"].as_i64());
    if votes().any(|v| v < 0) {
        PullReview::ChangesRequested
    } else if votes().any(|v| v > 0) {
        PullReview::Approved
    } else {
        PullReview::Waiting
    }
}

/// Only the members of the organization write there: they are all trusted.
fn azure_remarks(threads: &[Value]) -> Vec<PullRemark> {
    threads
        .iter()
        .filter(|t| t["isDeleted"] != true)
        .filter(|t| matches!(t["status"].as_str(), Some("active" | "pending")))
        .filter_map(|thread| {
            let comments: Vec<&Value> = array(&thread["comments"])
                .iter()
                .filter(|c| c["isDeleted"] != true && c["commentType"] != "system")
                .collect();
            let first = comments.first()?;
            let words: Vec<String> = comments.iter().map(|c| text(&c["content"])).collect();
            let place = &thread["threadContext"];
            Some(PullRemark {
                id: format!("{}:{}", thread["id"], comments.len()),
                author: text(&first["author"]["displayName"]),
                text: cut(&words.join("\n\n")),
                file: place["filePath"]
                    .as_str()
                    .map(|f| f.trim_start_matches('/').to_owned()),
                line: line(&place["rightFileStart"]["line"]),
                trusted: true,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn each_site_says_how_a_pull_request_ended() {
        for (state, end) in [
            ("MERGED", Some(PullEnd::Merged)),
            ("completed", Some(PullEnd::Merged)),
            ("CLOSED", Some(PullEnd::Closed)),
            ("abandoned", Some(PullEnd::Closed)),
            ("OPEN", None),
            ("active", None),
        ] {
            assert_eq!(end_named(state), Ok(end), "{state}");
        }
        assert!(end_named("").is_err());
    }

    #[test]
    fn github_says_the_tests_the_review_and_what_is_not_settled() {
        let pr = json!({
            "number": 7, "title": "Keys", "url": "https://github.com/a/b/pull/7",
            "isDraft": false, "headRefName": "hp/x", "headRefOid": "abc", "baseRefName": "main",
            "reviewDecision": "CHANGES_REQUESTED",
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": {
                "state": "FAILURE",
                "contexts": { "nodes": [
                    { "__typename": "CheckRun", "name": "lint", "conclusion": "SUCCESS" },
                    { "__typename": "CheckRun", "name": "test", "conclusion": "FAILURE",
                      "detailsUrl": "https://x/1" },
                    { "__typename": "StatusContext", "context": "cov", "state": "ERROR" },
                ] },
            } } }] },
            "reviewThreads": { "nodes": [
                { "id": "T1", "isResolved": true, "comments": { "nodes": [{ "body": "old" }] } },
                { "id": "T2", "isResolved": false, "path": "a.rs", "line": 12, "comments": { "nodes": [
                    { "author": { "login": "ana" }, "authorAssociation": "MEMBER", "body": "Why?" },
                    { "author": null, "authorAssociation": "NONE", "body": "Me too" },
                ] } },
            ] },
            "latestReviews": { "nodes": [
                { "id": "R1", "state": "CHANGES_REQUESTED", "body": "Rename it.",
                  "authorAssociation": "OWNER", "author": { "login": "bob" } },
                { "id": "R2", "state": "COMMENTED", "body": "Nice." },
            ] },
        });
        let pull = github_pull(&pr).unwrap();
        let PullTests::Failed { failed } = &pull.tests else {
            panic!("{pull:?}")
        };
        let names: Vec<&str> = failed.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["test", "cov"]);
        assert_eq!(pull.review, PullReview::ChangesRequested);
        assert_eq!(pull.remarks.len(), 2);
        assert_eq!(pull.remarks[0].id, "T2:2");
        assert_eq!(pull.remarks[0].line, Some(12));
        assert!(!pull.remarks[0].trusted, "a stranger wrote in it");
        assert!(pull.remarks[1].trusted);
    }

    #[test]
    fn azure_devops_says_the_same() {
        let policy = |kind: &str, status: &str| {
            json!({ "status": status, "configuration": {
                "type": { "displayName": kind }, "settings": { "displayName": "CI" } } })
        };
        assert_eq!(
            azure_tests(&[policy("Work item linking", "rejected")]),
            PullTests::None
        );
        assert_eq!(
            azure_tests(&[policy("Build", "approved")]),
            PullTests::Passed
        );
        assert_eq!(
            azure_tests(&[policy("Build", "queued")]),
            PullTests::Running
        );
        assert!(matches!(
            azure_tests(&[policy("Build", "rejected"), policy("Build", "running")]),
            PullTests::Failed { failed } if failed[0].name == "CI"
        ));
        assert_eq!(azure_review(&[json!({ "vote": 10 })]), PullReview::Approved);
        let threads = json!([
            { "id": 1, "status": "fixed", "comments": [{ "content": "old" }] },
            { "id": 2, "comments": [{ "commentType": "system", "content": "voted" }] },
            { "id": 3, "status": "active", "threadContext": {
                "filePath": "/src/a.cs", "rightFileStart": { "line": 4 } },
              "comments": [{ "commentType": "text", "content": "Why?",
                "author": { "displayName": "Ana" } }] },
        ]);
        let remarks = azure_remarks(threads.as_array().unwrap());
        assert_eq!(remarks.len(), 1);
        assert_eq!(remarks[0].file.as_deref(), Some("src/a.cs"));
        assert_eq!(
            (remarks[0].line, remarks[0].author.as_str()),
            (Some(4), "Ana")
        );
    }
}
