//! The open pull requests of the tasks (spec §7, "Publication and PR tracking"): what the site
//! says of them, and what HoneyPot does about it. Merging is always the decision of the user.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::TaskId;

/// Tries of an agent on tests that fail. After that, the question comes back to the user.
pub const MAX_FIXES: u32 = 3;

/// A pull request, as its site describes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequest {
    pub number: u64,
    pub url: String,
    pub title: String,
    pub branch: String,
    /// The branch it goes to.
    pub target: String,
    /// The last commit the site has.
    pub head: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub tests: PullTests,
    #[serde(default)]
    pub review: PullReview,
    /// What the reviewers wrote and nobody settled.
    #[serde(default)]
    pub remarks: Vec<PullRemark>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PullTests {
    /// The site runs none.
    #[default]
    None,
    Running,
    Passed,
    Failed {
        failed: Vec<FailedTest>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedTest {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullReview {
    #[default]
    Waiting,
    Approved,
    ChangesRequested,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRemark {
    pub id: String,
    pub author: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Its author may write in the repository. On a public repository anybody can leave a remark:
    /// those of the others never reach an agent without a click of the user.
    #[serde(default)]
    pub trusted: bool,
}

/// What the agents repair without a click, for one project. Nothing, unless the user says so:
/// a repair spends quota and pushes on the site.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PullRules {
    pub fix_tests: bool,
    pub fix_remarks: bool,
}

/// An agent repairs the pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullFix {
    pub since: Timestamp,
    /// The commit the site had: another one there means that the repair arrived.
    pub head: String,
}

/// A pull request HoneyPot follows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowedPull {
    pub task: TaskId,
    pub task_title: String,
    #[serde(flatten)]
    pub pull: PullRequest,
    /// Tries on the tests since they last passed.
    #[serde(default)]
    pub tries: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<PullFix>,
    /// The commit the last try started from: one try per commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tried_head: Option<String>,
    /// The remarks already given to an agent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handed: Vec<String>,
    /// Why the last repair did not go on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
}

/// What an agent is asked to repair.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Repair {
    pub tests: Vec<FailedTest>,
    pub remarks: Vec<PullRemark>,
}

impl Repair {
    pub fn is_empty(&self) -> bool {
        self.tests.is_empty() && self.remarks.is_empty()
    }
}

impl FollowedPull {
    pub fn new(task: TaskId, task_title: String, pull: PullRequest) -> Self {
        Self {
            task,
            task_title,
            pull,
            tries: 0,
            fix: None,
            tried_head: None,
            handed: Vec::new(),
            trouble: None,
        }
    }

    /// Takes what the site says now.
    pub fn update(&mut self, pull: PullRequest) {
        if self.fix.as_ref().is_some_and(|fix| fix.head != pull.head) {
            self.fix = None;
        }
        if pull.tests == PullTests::Passed {
            self.tries = 0;
        }
        if self.pull.head != pull.head {
            self.trouble = None;
        }
        self.handed
            .retain(|id| pull.remarks.iter().any(|r| r.id == *id));
        self.pull = pull;
    }

    /// The remarks no agent got.
    pub fn new_remarks(&self) -> impl Iterator<Item = &PullRemark> {
        self.pull
            .remarks
            .iter()
            .filter(|r| !self.handed.contains(&r.id))
    }

    fn failed(&self) -> &[FailedTest] {
        match &self.pull.tests {
            PullTests::Failed { failed } => failed,
            _ => &[],
        }
    }

    /// Tests fail on a commit no agent tried to repair.
    fn untried_failure(&self) -> bool {
        matches!(self.pull.tests, PullTests::Failed { .. })
            && self.tried_head.as_deref() != Some(self.pull.head.as_str())
    }

    /// What an agent repairs now without a click.
    pub fn automatic(&self, rules: PullRules) -> Repair {
        let mut repair = Repair::default();
        if self.fix.is_some() {
            return repair;
        }
        if rules.fix_tests && self.untried_failure() && self.tries < MAX_FIXES {
            repair.tests = self.failed().to_vec();
        }
        if rules.fix_remarks {
            repair.remarks = self.new_remarks().filter(|r| r.trusted).cloned().collect();
        }
        repair
    }

    /// What an agent repairs when the user asks for it: all that is left.
    pub fn everything(&self) -> Repair {
        Repair {
            tests: self.failed().to_vec(),
            remarks: self.pull.remarks.clone(),
        }
    }

    /// An agent got this repair.
    pub fn started(&mut self, repair: &Repair, at: Timestamp) {
        if !repair.tests.is_empty() {
            self.tries += 1;
            self.tried_head = Some(self.pull.head.clone());
        }
        for remark in &repair.remarks {
            if !self.handed.contains(&remark.id) {
                self.handed.push(remark.id.clone());
            }
        }
        self.trouble = None;
        self.fix = Some(PullFix {
            since: at,
            head: self.pull.head.clone(),
        });
    }

    /// The user has something to decide: nobody repairs what is wrong.
    pub fn waits_for_user(&self, rules: PullRules) -> bool {
        self.fix.is_none()
            && self.automatic(rules).is_empty()
            && (matches!(self.pull.tests, PullTests::Failed { .. })
                || self.new_remarks().next().is_some()
                || self.trouble.is_some())
    }
}

/// How a pull request ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullEnd {
    Merged,
    /// Closed without a merge.
    Closed,
}

/// A pull request that is no longer open: its task keeps the trace of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastPull {
    pub task: TaskId,
    pub number: u64,
    pub url: String,
    pub title: String,
    pub branch: String,
    pub target: String,
    /// `None`: the site did not say how.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<PullEnd>,
    /// When HoneyPot saw that it was over.
    pub at: Timestamp,
}

impl PastPull {
    pub fn new(pull: &FollowedPull, end: Option<PullEnd>, at: Timestamp) -> Self {
        let (task, pull) = (pull.task.clone(), pull.pull.clone());
        Self {
            task,
            number: pull.number,
            url: pull.url,
            title: pull.title,
            branch: pull.branch,
            target: pull.target,
            end,
            at,
        }
    }
}

/// The pull requests of a project, as the user reads them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectPulls {
    #[serde(default)]
    pub rules: PullRules,
    /// Those that wait for the user first.
    #[serde(default)]
    pub pulls: Vec<FollowedPull>,
    /// Those that are over, the last one first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub past: Vec<PastPull>,
    /// When the site was last read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<Timestamp>,
    /// Why the site could not be read the last time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ProjectPulls {
    /// How many wait for the user.
    pub fn waiting(&self) -> usize {
        self.pulls
            .iter()
            .filter(|p| p.waits_for_user(self.rules))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remark(id: &str, trusted: bool) -> PullRemark {
        PullRemark {
            id: id.into(),
            author: "ana".into(),
            text: "Why?".into(),
            file: None,
            line: None,
            trusted,
        }
    }

    fn failing(head: &str) -> PullRequest {
        PullRequest {
            head: head.into(),
            tests: PullTests::Failed {
                failed: vec![FailedTest {
                    name: "build".into(),
                    url: None,
                }],
            },
            ..PullRequest::default()
        }
    }

    fn followed(pull: PullRequest) -> FollowedPull {
        FollowedPull::new(TaskId::from("t"), "T".into(), pull)
    }

    const TESTS: PullRules = PullRules {
        fix_tests: true,
        fix_remarks: false,
    };
    const REMARKS: PullRules = PullRules {
        fix_tests: false,
        fix_remarks: true,
    };

    #[test]
    fn nothing_is_repaired_without_the_user() {
        let pull = followed(failing("a"));
        assert!(pull.automatic(PullRules::default()).is_empty());
        assert!(pull.waits_for_user(PullRules::default()));
        assert!(!pull.waits_for_user(TESTS), "an agent takes it");
    }

    #[test]
    fn one_try_per_commit_and_three_at_most() {
        let mut pull = followed(failing("c0"));
        for n in 1..=MAX_FIXES {
            let repair = pull.automatic(TESTS);
            assert!(!repair.is_empty(), "try {n}");
            pull.started(&repair, Timestamp::UNIX_EPOCH);
            assert!(pull.automatic(TESTS).is_empty(), "it is at work");
            assert!(!pull.waits_for_user(TESTS));
            pull.update(failing(&format!("c{n}")));
            assert!(pull.fix.is_none(), "the repair arrived");
        }
        assert!(pull.automatic(TESTS).is_empty());
        assert!(pull.waits_for_user(TESTS), "the question comes back");
        pull.update(PullRequest {
            tests: PullTests::Passed,
            head: "z".into(),
            ..PullRequest::default()
        });
        assert_eq!((pull.tries, pull.waits_for_user(TESTS)), (0, false));
    }

    #[test]
    fn the_same_commit_is_not_tried_twice() {
        let mut pull = followed(failing("a"));
        let repair = pull.automatic(TESTS);
        pull.started(&repair, Timestamp::UNIX_EPOCH);
        // The agent stopped and pushed nothing.
        pull.fix = None;
        assert!(pull.automatic(TESTS).is_empty());
        assert!(pull.waits_for_user(TESTS));
    }

    #[test]
    fn a_stranger_never_speaks_to_an_agent_alone() {
        let mut pull = followed(PullRequest {
            remarks: vec![remark("1", true), remark("2", false)],
            ..PullRequest::default()
        });
        let repair = pull.automatic(REMARKS);
        assert_eq!(repair.remarks, [remark("1", true)]);
        pull.started(&repair, Timestamp::UNIX_EPOCH);
        pull.fix = None;
        assert!(
            pull.waits_for_user(REMARKS),
            "the other one is for the user"
        );
        assert_eq!(pull.everything().remarks.len(), 2);
    }
}
