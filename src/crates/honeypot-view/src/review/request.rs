//! One request opened: what the human asked, what the agent answers, its proof, what the
//! reviewing agent says, what the human said of it, and what they can do.

use honeypot_client::description::without_images;
use honeypot_core::Actor;
use honeypot_core::projection::PointView;
use honeypot_core::review_guide::{RequestState, ReviewRequest};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use super::criteria::{CriterionRow, only_reviewer, row};
use super::{Panel, Review, Selected, request_name, state_icon, state_word};
use crate::board::at_words;
use crate::points::{
    Picture, PlaceWords, PointGesture, RedoForm, RedoIn, Sight, pictures, place_words, redo_form,
    who, worded,
};
use crate::style::{AppIcon, BtnKind};
use crate::thread::excerpt;

#[derive(Debug, Clone, PartialEq)]
pub struct OpenRequest {
    pub point: u64,
    pub number: u32,
    /// "Point 14".
    pub name: String,
    /// "The menu stays open after a choice".
    pub title: String,
    pub state: RequestState,
    pub icon: AppIcon,
    pub word: String,
    /// "Your request", over what follows, on the phone.
    pub asked_title: String,
    /// What the human wrote when they sent it back: the first thing to read on a second pass.
    pub sent_back: Option<Said>,
    /// The request, without the line that is its title. `None`: the title says it all, or
    /// [`Self::sent_back`] took its place.
    pub asked: Option<Said>,
    pub place: Option<PlaceWords>,
    pub pictures: Vec<Picture>,
    pub answer: Option<Said>,
    /// "Answer from Dev"; "No agent answered this point." when there is no answer.
    pub answer_title: String,
    /// "Proof", and its Markdown.
    pub proof: Option<(String, String)>,
    /// The pictures of the answer and of its proof.
    pub shown: Vec<Picture>,
    pub agent: Option<AgentOpinion>,
    /// The criteria a reviewing agent tied to it.
    pub criteria: Vec<CriterionRow>,
    /// "You, just now: it stays open…".
    pub opinion: Option<Said>,
    /// The form of "do again" is open.
    pub form: Option<RedoForm>,
    /// The buttons, the main one last on the phone. Empty while the form is open.
    pub main: Vec<RequestGesture>,
    /// The menu "…" of the request.
    pub menu: Vec<RequestGesture>,
}

/// Somebody's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// "You", "Dev", "You, just now".
    pub who: String,
    /// Markdown.
    pub text: String,
    /// "You: when I choose a page…", on one text.
    pub whole: String,
}

impl Said {
    /// Without the pictures of the text: they are listed apart.
    fn new(who: String, text: &str) -> Self {
        let text = without_images(text).trim().to_owned();
        Self {
            whole: trf(
                "ui.points.said",
                &[("head", who.clone()), ("what", text.clone())],
            ),
            who,
            text,
        }
    }
}

/// What a reviewing agent says of a request: it never counts as the opinion of the human.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentOpinion {
    pub passed: bool,
    /// "Reader finds it done", "Reader finds that it is not done".
    pub text: String,
    /// Markdown.
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestGesture {
    /// `Good`: [`super::Writing::good`]. `Redo` and `Complete`: [`super::Writing::start_note`].
    /// `Recheck`: [`super::Writing::look_again`], then `restore_point`.
    pub kind: PointGesture,
    pub label: String,
    pub icon: AppIcon,
    pub look: BtnKind,
    /// Off while what was said a moment ago is on its way: one write at a time for one point.
    pub enabled: bool,
}

/// `None`: no request is selected, or its point is not known yet.
pub fn open_request(review: &Review<'_>) -> Option<OpenRequest> {
    let Some(Selected::Request(id)) = review.writing.selected else {
        return None;
    };
    let request = review.request(id)?;
    let point = review.point(id);
    let state = review.state(request);
    let you = || who(review.task, &Actor::Human);
    let answer = request.answer.as_ref();
    let text = answer.and_then(|answer| worded(answer.text.as_deref()));
    // The proof is what follows the first paragraph, as the service cuts it.
    let first = text.map(|text| match (&request.proof, text.split_once("\n\n")) {
        (Some(_), Some((first, _))) => first.trim(),
        _ => text,
    });
    let agent = answer.map(|answer| who(review.task, &answer.by));
    let form = review.writing.note(id).zip(point).map(|(note, point)| {
        let narrow = review.narrow;
        RedoForm {
            text: note.to_owned(),
            ..redo_form(point, RedoIn::Review { narrow })
        }
    });
    let (main, menu) = match form.is_some() {
        true => Default::default(),
        false => gestures(review, request, state, point),
    };
    let criteria = review.guide.criteria.iter();
    let criteria = criteria.filter(|c| request.criteria.contains(&c.id));
    // Said in this review, it is the opinion under the answer.
    let sent_back = worded(request.sent_back.as_deref())
        .filter(|_| state != RequestState::Redo && review.writing.judged(id).is_none())
        .filter(|_| request.round > 1 || answer.is_none())
        .map(|text| Said::new(you(), text));
    Some(OpenRequest {
        point: id,
        number: request.number,
        name: request_name(request),
        title: request.title.clone(),
        state,
        icon: state_icon(state),
        word: state_word(state),
        asked_title: tr("ui.points.ask"),
        // What was asked last is what the answer is about.
        asked: point
            .filter(|_| sent_back.is_none())
            .and_then(|point| body(&point.text, &request.title))
            .map(|text| Said::new(you(), text)),
        sent_back,
        place: point.and_then(|point| {
            let place = point.place.as_ref()?;
            Some(place_words(review.task, place, None))
        }),
        pictures: point.map(|p| pictures(&p.text)).unwrap_or_default(),
        answer_title: match &agent {
            Some(who) => trf("ui.points.answer", &[("who", who.clone())]),
            None => tr("ui.guided.no_answer"),
        },
        answer: agent.map(|who| match first {
            Some(text) => Said::new(who, text),
            None => Said::new(who, &tr("ui.points.no_words")),
        }),
        proof: (request.proof.clone()).map(|proof| (tr("ui.points.proof"), proof)),
        shown: text.map(pictures).unwrap_or_default(),
        agent: opinion_of_agent(review, request),
        // The request on screen is not one to open: only the other points are named.
        criteria: criteria
            .map(|criterion| {
                let mut others = criterion.clone();
                others.points.retain(|point| *point != id);
                row(review, &others)
            })
            .collect(),
        opinion: opinion(review, state, point),
        form,
        main,
        menu,
    })
}

/// The text under its title. `None` when there is nothing more than the title.
fn body<'a>(text: &'a str, title: &str) -> Option<&'a str> {
    let text = text.trim();
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    // A title that was cut does not say all of the line.
    match excerpt(first) == excerpt(title) {
        true => worded(Some(rest)),
        false => worded(Some(text)),
    }
    // A picture alone is in the list of the pictures.
    .filter(|text| !excerpt(text).is_empty())
}

fn when(at: Timestamp, now: Timestamp) -> String {
    match crate::viewmodel::seconds_since(at, now) {
        ..60 => tr("ui.guided.just_now"),
        _ => at_words(at, now),
    }
}

fn opinion(review: &Review<'_>, state: RequestState, point: Option<&PointView>) -> Option<Said> {
    use RequestState as S;
    let point = point?;
    let (at, good, note) = match (review.writing.judged(point.id), point.opinion()) {
        (Some(S::ToCheck), _) => return None,
        (Some(judged), _) => {
            let note = review.writing.said(point.id);
            (review.now, judged == S::Good, note)
        }
        (None, Some(opinion)) if matches!(state, S::Good | S::Redo | S::Unchanged) => {
            (opinion.at, opinion.good, opinion.note.as_deref())
        }
        _ => return None,
    };
    let head = trf(
        "ui.points.when",
        &[
            ("who", who(review.task, &Actor::Human)),
            ("when", when(at, review.now)),
        ],
    );
    let plain = || {
        tr(match good {
            true => "ui.points.opinion.good",
            false => "ui.points.opinion.redo",
        })
    };
    let text = worded(note).map_or_else(plain, str::to_owned);
    Some(Said::new(head, &text))
}

fn opinion_of_agent(review: &Review<'_>, request: &ReviewRequest) -> Option<AgentOpinion> {
    let verdict = request.verdict.as_ref()?;
    let name = review.verdict.map(|verdict| verdict.agent.clone());
    let who = name.or_else(|| only_reviewer(review));
    let who = who.unwrap_or_else(|| tr("ui.guided.reviewer"));
    let key = match verdict.passed {
        true => "ui.guided.agent.passed",
        false => "ui.guided.agent.failed",
    };
    Some(AgentOpinion {
        passed: verdict.passed,
        text: trf(key, &[("who", who)]),
        note: worded(verdict.note.as_deref()).map(str::to_owned),
    })
}

fn gestures(
    review: &Review<'_>,
    request: &ReviewRequest,
    state: RequestState,
    point: Option<&PointView>,
) -> (Vec<RequestGesture>, Vec<RequestGesture>) {
    use PointGesture as G;
    use RequestState as S;
    let enabled = !review.writing.is_sending(request.point);
    let gesture = |kind: PointGesture| {
        let (key, icon, look) = match kind {
            G::Good => {
                // One dark button at a time: the panel of the corrections has its own.
                let look = match review.writing.panel {
                    Some(Panel::Corrections | Panel::OpenPoints { .. }) => BtnKind::Secondary,
                    None => BtnKind::Primary,
                };
                ("ui.points.gesture.good", AppIcon::Check, look)
            }
            G::Redo => (
                "ui.points.gesture.redo",
                AppIcon::Rollback,
                BtnKind::Secondary,
            ),
            G::Complete => ("ui.points.gesture.edit", AppIcon::Edit, BtnKind::Secondary),
            // On a note, it takes the note back.
            _ if state == S::Redo => ("ui.points.undo", AppIcon::Close, BtnKind::Ghost),
            _ => ("ui.guided.look_again", AppIcon::Asking, BtnKind::Ghost),
        };
        RequestGesture {
            kind,
            label: tr(key),
            icon,
            look,
            enabled,
        }
    };
    // What was said a moment ago can be taken back as soon as the service has it.
    let undo = point.is_some_and(|point| !point.undo.is_empty())
        || review.writing.judged(request.point).is_some();
    let undo = |kinds: &mut Vec<G>| kinds.extend(undo.then_some(G::Recheck));
    let (mut main, mut menu) = (Vec::new(), Vec::new());
    match state {
        S::ToCheck => main.extend([G::Good, G::Redo]),
        S::Redo => {
            main.push(G::Complete);
            undo(&mut main);
        }
        S::Good | S::Unchanged => {
            main.push(G::Redo);
            undo(&mut menu);
        }
        // Refused before, or without an answer: there is nothing new to judge.
        S::ToResume => {}
    }
    let all = |kinds: Vec<G>| kinds.into_iter().map(gesture).collect();
    (all(main), all(menu))
}

impl OpenRequest {
    /// Whether this gesture can be made now, for the keyboard.
    pub fn offers(&self, kind: PointGesture) -> bool {
        let mut all = self.main.iter().chain(&self.menu);
        all.any(|gesture| gesture.kind == kind && gesture.enabled)
    }
}

/// The name of the agent that answered a point: "Dev".
pub(super) fn worker(review: &Review<'_>, id: u64) -> Option<String> {
    let sight = Sight::new(review.task, review.now);
    crate::points::answered_by(&sight, review.point(id)?)
}
