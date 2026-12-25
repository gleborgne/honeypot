//! An answer is about what is on the screen: this request, this code, these documents. Never about
//! what was only just read, and the human has not seen.

use std::collections::BTreeMap;

use honeypot_client::board::DocumentSummary;
use honeypot_client::{
    ClientError, ClientResult, Decision, DecisionBody, DiffData, DiffFile, ReviewCode, ReviewView,
};
use honeypot_core::RequestId;
use honeypot_core::review_guide::ReviewGuide;

use crate::review_places::Changes;
use honeypot_client::ReviewBase;

/// Whether the review on the screen is the one that waits. Another one can wait for the same
/// task: what is said here is not about it.
pub fn answers(guide: &ReviewGuide, pending: Option<&RequestId>) -> bool {
    guide.request.is_some() && guide.request.as_ref() == pending
}

/// The request that the review on the screen answers. A task can have several runs that wait:
/// the one of another run is not about what is shown here. `None`: nothing can be answered from
/// this screen, or it is older than the request that waits.
pub fn pending(inbox: &[Decision], review: &ReviewView) -> Option<RequestId> {
    let is_review = |d: &&Decision| matches!(d.body, DecisionBody::DiffReview { .. });
    let mut ours = (inbox.iter())
        .filter(|d| d.task == review.task && d.execution == review.execution)
        .filter(is_review);
    // The code can be known for a question of the same run: this says nothing of its reviews.
    let named = review.code.request.as_ref();
    let named = named.filter(|id| !inbox.iter().any(|d| &d.id == *id && !is_review(&d)));
    let found = match named {
        Some(id) => ours.find(|d| &d.id == id),
        None => ours.next(),
    };
    found.map(|d| d.id.clone())
}

/// Whether an answer refused because the code changed can go with the code on the screen. `since`:
/// the code that was read and shown after the refusal. Until then the human said yes to changes
/// they could not see.
pub fn can_send_anyway(since: Option<&ReviewCode>, on_screen: &ReviewCode) -> bool {
    since.is_some_and(|since| same_code(since, on_screen))
}

/// Whether the two were read on the same state of the code, for the same request. If not, the
/// changes are read again with the revision that is theirs.
pub fn same_code(one: &ReviewCode, other: &ReviewCode) -> bool {
    one.is_same(other)
}

/// The versions that go with an answer: what was just read, else those known before. `Err`: none
/// is known yet, and an answer would say so.
pub fn known_documents(
    known: Option<&BTreeMap<String, u32>>,
    read: ClientResult<Vec<DocumentSummary>>,
) -> ClientResult<BTreeMap<String, u32>> {
    match (read, known) {
        (Ok(read), _) => Ok(read.into_iter().map(|d| (d.name, d.version)).collect()),
        (Err(_), Some(known)) => Ok(known.clone()),
        // This service keeps no document.
        (Err(ClientError::NotFound(_)), None) => Ok(BTreeMap::new()),
        (Err(error), None) => Err(error),
    }
}

/// The changes of these files, by repository and path, against what the guide compares them
/// with: the code of the last review, else the one before the run.
pub fn code_of_files(review: &ReviewView, files: &[(String, String)]) -> Changes {
    let of = |diff: &DiffData| {
        let wanted = |file: &&DiffFile| files.iter().any(|(repo, path)| is_of(file, repo, path));
        DiffData {
            files: diff.files.iter().filter(wanted).cloned().collect(),
        }
    };
    let last = review.code.last_review.as_ref();
    // Where the code of the last review is gone, its diff has all the changes of the run.
    let last = last.filter(|l| l.repos.iter().any(|r| r.base == ReviewBase::LastReview));
    match last {
        Some(last) => Changes::since(of(&last.diff), &last.repos),
        None => Changes::all(of(&review.diff)),
    }
}

/// The diff of a run with one repository does not name it.
pub fn is_of(file: &DiffFile, repo: &str, path: &str) -> bool {
    file.path == path && (file.repo == repo || file.repo.is_empty())
}
