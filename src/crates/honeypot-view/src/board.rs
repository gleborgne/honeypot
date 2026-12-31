//! What the Board and the task list say about the tasks: the groups, one sentence per task, its
//! progress. Pure functions over the client data: the screens only draw the result, so both
//! show the same groups and the same numbers.
//!
//! The words of a card are here for every screen: the Board, its preview, the task list, the
//! head of a task and the phone. They say facts only: what HoneyPot does not know is absent.

mod action;
mod agent_words;
mod chips;
mod groups;
mod head;
mod kind_word;
mod known_state;
mod landed;
pub mod list;
mod measure;
mod moment;
mod names;
pub mod phone;
mod preview;
mod progress;
mod request;
mod results;
mod row;
pub use row::{changed_nothing, is_finished, is_landed, is_over};
pub mod resume;
mod scene;
mod sentence;
mod signs;
mod since;
mod squares;
pub mod synthesis;
mod told;
pub mod visits;
mod watch;

pub use crate::dependents::{Sort as Order, held_text};
pub(crate) use action::action_sentence;
pub use agent_words::{AgentLine, AgentWords, agent_words};
pub(crate) use agent_words::{agent_line, wait_words};
pub(crate) use chips::files_text;
pub use chips::{Chip, ChipKind, chips};
pub use groups::{Board, Group, Row, Tone, board};
pub use head::{RequestHead, TaskHead, request_head, standing, task_head};
pub use kind_word::{kind_icon, kind_since, kind_word};
pub use known_state::KnownState;
pub(crate) use measure::done_words;
pub use measure::{Measure, Segment, measure};
pub use moment::moment;
pub use names::{initials, launcher_name, linked_text};
pub use preview::{FactLine, FactSign, Led, Preview, preview, recap_lines};
pub use progress::progress_text;
pub use request::{decision_text, needs_you};
pub(crate) use results::{last_result, tests_standing, tests_text};
pub use scene::{
    Scene, agent_label, at_words, at_work, forgotten_points, holds, is_circles, is_held_by_you,
};
pub(crate) use scene::{agent_name, is_working, maybe_more_at_work, span_words};
pub use sentence::{Mood, Quoted, Say, SayKind, sentence};
pub(crate) use sentence::{full_stop, quoted, upper_first};
pub use signs::{Sign, chip_icon, sign};
pub use since::{Filter, Since, SinceItem, is_new, since};
pub use squares::{HeadTone, StepDetail, StepSquare, StepState, agent_squares, head_tone, squares};
pub use told::{Asked, Told, ToldState, told};
pub use watch::needs_watch;

#[cfg(test)]
pub(crate) mod tests;
