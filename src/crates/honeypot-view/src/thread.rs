//! What the screen of one task says: its agents grouped by worktree, its thread as blocks, the
//! work of one agent as blocks, the points of a document. Pure functions over the client data:
//! `screens/thread` only draws the result.

mod agents;
mod asked;
mod background;
mod blocks;
mod documents;
mod edit_diff;
mod home;
mod logbook;
mod logbook_edit;
mod page;
mod pieces;
mod progress;
mod pulse;
mod recap;
mod report_card;
mod report_offer;
pub mod request_standing;
mod result;
pub mod session;
mod side;
mod side_lines;
mod standing;
mod talk;
mod timeline;
mod tool_line;
mod waits;
mod width;
mod work;

use honeypot_i18n::{tr, trf};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::viewmodel;

pub use agents::{
    AgentGroup, AgentRow, AgentState, Place, add_reviewer, agent_groups, agent_inbox, agent_places,
    agent_title, find_agent, harness_title, suggested_reply, take_archived, tell_agents,
};
pub use background::BackgroundLine;
pub use blocks::{Block, blocks};
pub use documents::{ItemFilter, author_name, counts_text, handled_text, item_note};
pub use home::{HomeLayout, HomeTalk, changed_files, excerpt, home_layout, home_talk};
pub use logbook::{
    BatchCard, BatchFact, CardRow, ConfirmRedo, CurrentBatch, Folded, IndexLine, LogbookView,
    Opens, Part, RowLine, Tools, file_in, logbook,
};
pub(crate) use logbook::{batch_facts, row as card_row};
pub use logbook_edit::{Kept, NoteDraft, NoteFault, NotePart};
pub use page::Page;
pub(crate) use page::{listed, written_by};
pub use pieces::{Fold, Piece, open_for, pieces};
pub use progress::{Segment, item_segments, step_segments};
pub use pulse::{Doing, Facts, at_work, tracking};
pub use recap::{
    Recap, asked_attention, attention_preview, recap, report_name, result_document,
    summary_document, without_title,
};
pub use report_card::{ReportCard, report_card, report_changed};
pub use report_offer::{ReportOffer, report_offer};
pub use result::{Depth, Failed, Report, report};
pub use session::Note;
pub use side::{Side, fit, fit_files, summary_width};
pub use side_lines::{DocumentLine, document_line, note_place, points_count, steps_count};
pub use standing::{Standing, StandingText, standing};
pub use talk::{Hit, Mark, Shown, Talk, Turn, WrittenFile, neighbours, talk};
pub use timeline::{Line, timeline};
pub use tool_line::{Detail, Outcome, Picture, ToolLine, Verb, failures, tools_title};
pub use waits::{
    DocumentAsks, Wait, WaitingCard, Waits, asks_the_same, fits_one_line, has_room_for_lines,
    holds_ask, question_parts, waiting_cards, waits,
};
pub use width::ReadingWidth;
pub use work::Work;

/// "9:14" today, "yesterday at 16:05", then the date.
pub fn stamp(at: Timestamp, now: Timestamp) -> String {
    stamp_in(at, now, &TimeZone::system())
}

fn stamp_in(at: Timestamp, now: Timestamp, tz: &TimeZone) -> String {
    let day = |t: Timestamp| t.to_zoned_datetime(tz.clone()).date();
    let local = at.to_zoned_datetime(tz.clone());
    let time = viewmodel::clock_text(local.hour(), local.minute());
    let today = day(now);
    if day(at) == today {
        return time;
    }
    if today.yesterday().is_ok_and(|d| d == day(at)) {
        return trf("ui.time.when.yesterday", &[("time", time)]);
    }
    viewmodel::relative_when(at, now, tz)
}

/// "4 min", "3 h", "yesterday", "5 d": how long ago, in a word.
fn age(at: Timestamp, now: Timestamp) -> String {
    let day = |t: Timestamp| t.to_zoned_datetime(TimeZone::system()).date();
    if day(now).yesterday().is_ok_and(|d| d == day(at)) {
        return tr("ui.time.yesterday");
    }
    viewmodel::format_span(viewmodel::seconds_since(at, now))
}

/// The first line that says something.
pub(crate) fn one_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod demo_tests;
#[cfg(test)]
mod logbook_tests;
#[cfg(test)]
pub(crate) mod sample;
#[cfg(test)]
mod standing_tests;
#[cfg(test)]
mod talk_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod waits_tests;
