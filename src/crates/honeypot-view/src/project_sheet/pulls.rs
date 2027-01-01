//! The words of a pull request the project follows.

use honeypot_core::pull_request::{FollowedPull, MAX_FIXES, PullRemark, PullReview, PullTests};
use honeypot_i18n::{tr, trf, trn};

use super::overview::host_name;
use crate::style::AppIcon;
use crate::viewmodel::TagKind;

/// A short word on a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sign {
    pub icon: AppIcon,
    pub text: String,
    pub kind: TagKind,
}

fn sign(icon: AppIcon, text: String, kind: TagKind) -> Sign {
    Sign { icon, text, kind }
}

/// Its tests, then where it stands.
pub fn signs(pull: &FollowedPull) -> Vec<Sign> {
    let tests = match &pull.pull.tests {
        PullTests::None => None,
        PullTests::Running => Some(sign(
            AppIcon::Spinner,
            tr("ui.sheet.pull.tests.running"),
            TagKind::Info,
        )),
        PullTests::Passed => Some(sign(
            AppIcon::Check,
            tr("ui.sheet.pull.tests.passed"),
            TagKind::Ok,
        )),
        PullTests::Failed { failed } => Some(sign(
            AppIcon::CircleAlert,
            trn("ui.sheet.pull.tests.failed", failed.len().max(1)),
            TagKind::Bad,
        )),
    };
    tests.into_iter().chain(standing(pull)).collect()
}

fn standing(pull: &FollowedPull) -> Option<Sign> {
    let failing = matches!(pull.pull.tests, PullTests::Failed { .. });
    if pull.fix.is_some() {
        let text = match pull.tries {
            tries if tries > 0 && failing => trf(
                "ui.sheet.pull.fixing.try",
                &[("n", tries.to_string()), ("max", MAX_FIXES.to_string())],
            ),
            _ => tr("ui.sheet.pull.fixing"),
        };
        return Some(sign(AppIcon::Spinner, text, TagKind::Run));
    }
    let remarks = pull.new_remarks().count();
    if remarks > 0 {
        let text = trn("ui.sheet.pull.remarks", remarks);
        return Some(sign(AppIcon::Chat, text, TagKind::Info));
    }
    if failing {
        return None;
    }
    let (icon, key, kind) = match pull.pull.review {
        _ if pull.pull.draft => (AppIcon::Edit, "ui.sheet.pull.draft", TagKind::Info),
        PullReview::Approved => (AppIcon::Check, "ui.sheet.pull.approved", TagKind::Ok),
        PullReview::ChangesRequested => (AppIcon::Chat, "ui.sheet.pull.changes", TagKind::Info),
        PullReview::Waiting => (AppIcon::Clock, "ui.sheet.pull.waiting", TagKind::Info),
    };
    Some(sign(icon, tr(key), kind))
}

/// Why it waits for the user, in one sentence.
pub fn why(pull: &FollowedPull) -> String {
    if let Some(trouble) = trouble(pull) {
        return trouble;
    }
    let mut parts = Vec::new();
    if let PullTests::Failed { failed } = &pull.pull.tests {
        let failed = failed.len().max(1);
        parts.push(match pull.tries >= MAX_FIXES {
            true => trf(
                "ui.sheet.pull.why.given_up",
                &[("max", MAX_FIXES.to_string())],
            ),
            false => trn("ui.sheet.pull.why.tests", failed),
        });
    }
    match pull.new_remarks().count() {
        0 => {}
        n => parts.push(trn("ui.sheet.pull.why.remarks", n)),
    }
    parts.join(" ")
}

/// Why the last repair did not go on.
pub fn trouble(pull: &FollowedPull) -> Option<String> {
    let key = match pull.trouble.as_deref()? {
        "nothing_changed" => "ui.sheet.pull.trouble.nothing_changed",
        "not_committed" => "ui.sheet.pull.trouble.not_committed",
        "push_failed" => "ui.sheet.pull.trouble.push_failed",
        "code_lost" => "ui.sheet.pull.trouble.code_lost",
        _ => "ui.sheet.pull.trouble.other",
    };
    Some(tr(key))
}

/// The names of the tests that fail.
pub fn failed_names(pull: &FollowedPull) -> Option<String> {
    let PullTests::Failed { failed } = &pull.pull.tests else {
        return None;
    };
    let names: Vec<&str> = failed.iter().map(|test| test.name.as_str()).collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// "src/cache.rs, line 42".
pub fn remark_place(remark: &PullRemark) -> Option<String> {
    let file = remark.file.clone()?;
    Some(match remark.line {
        Some(line) => trf(
            "ui.sheet.pull.remark_line",
            &[("file", file), ("line", line.to_string())],
        ),
        None => file,
    })
}

/// The user can ask an agent to repair it now.
pub fn can_repair(pull: &FollowedPull) -> bool {
    pull.fix.is_none() && !pull.everything().is_empty()
}

/// "Open on GitHub".
pub fn open_words(pull: &FollowedPull) -> String {
    open_words_of(&pull.pull.url)
}

pub fn open_words_of(url: &str) -> String {
    let site = url.split("//").nth(1).unwrap_or_default();
    let site = site.split('/').next().unwrap_or_default();
    trf("ui.sheet.pull.open", &[("site", host_name(site))])
}
