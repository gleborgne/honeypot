//! Writing a point from anywhere, with its place already there: for the task, or for the human
//! alone.

use honeypot_client::board::BoardTask;
use honeypot_client::description::{image_link, line_insertion, remove_link_lines};
use honeypot_client::points::{NewPoint, PointEdit};
use honeypot_core::projection::PointView;
use honeypot_core::{PointPlace, PrivatePoint};
use honeypot_i18n::{tr, trf};

use super::gestures::{Done, UndoWords, Undoing};
use super::place::{PlaceWords, place_words};
use super::words::{Picture, pictures, point_name, private_word};

/// Who the point is for. The last choice is proposed again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum For {
    #[default]
    Task,
    Me,
}

/// The point being written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PointDraft {
    pub text: String,
    pub place: Option<PointPlace>,
    pub keep: For,
}

impl PointDraft {
    /// From a line of code, a message, a passage of a document or a terminal. A place nothing
    /// can be made of is left out: the point is still worth writing.
    pub fn at(place: PointPlace, keep: For) -> Self {
        Self {
            place: place.bounded(),
            keep,
            ..Self::default()
        }
    }

    /// From a picture already sent to the files of the task.
    pub fn with_picture(file: &str, keep: For) -> Self {
        let mut draft = Self {
            keep,
            ..Self::default()
        };
        draft.add_picture(file);
        draft
    }

    /// Puts the picture on a line of its own, after the text.
    pub fn add_picture(&mut self, file: &str) {
        let line = image_link(file);
        let end = self.text.len();
        self.text.push_str(&line_insertion(&self.text, end, &line));
    }

    pub fn remove_picture(&mut self, file: &str) {
        self.text = remove_link_lines(&self.text, file);
    }

    /// What to send, or why it cannot be sent yet. `task`: `None` when none is chosen.
    pub fn ready(&self, task: Option<&BoardTask>) -> Result<Noting, String> {
        let Some(task) = task else {
            return Err(tr("ui.points.note.no_task"));
        };
        let text = self.text.trim().to_owned();
        if text.is_empty() {
            return Err(tr("api.error.empty_point"));
        }
        let place = self.place.clone();
        Ok(match self.keep {
            For::Task => Noting::Shared(NewPoint {
                text,
                review: super::review(task),
                place,
            }),
            For::Me => Noting::Private { text, place },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Noting {
    /// `new_point`.
    Shared(NewPoint),
    /// `add_private_point`.
    Private {
        text: String,
        place: Option<PointPlace>,
    },
}

/// The words of the form, in the order of the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteForm {
    /// "New point".
    pub title: String,
    /// "Note a point", for the small window opened from anywhere.
    pub quick_title: String,
    /// "in Menu on mobile"; `None` when no task is chosen.
    pub task: Option<String>,
    /// "In", in front of the task to choose.
    pub into: String,
    /// "Change task".
    pub change_task: String,
    pub place: Option<PlaceWords>,
    /// "Remove the place".
    pub remove_place: String,
    /// In the empty field.
    pub placeholder: String,
    /// The pictures of the text, each with its "Remove".
    pub pictures: Vec<Picture>,
    pub picture: PictureWords,
    /// "Write more".
    pub longer: String,
    /// The two choices, and which one is on.
    pub choices: [(For, String); 2],
    pub keep: For,
    /// "Save", and its key.
    pub save: String,
    pub save_key: String,
    /// "The point becomes available. No agent starts."
    pub foot: String,
    /// "Close (Esc)".
    pub close: String,
}

/// The words around the pictures of a form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureWords {
    /// "Attach a picture".
    pub add: String,
    /// On the phone: "Photo", then "Another photo" once there is one.
    pub photo: String,
    /// "Remove".
    pub remove: String,
}

pub(super) fn picture_words(some: bool) -> PictureWords {
    PictureWords {
        add: tr("ui.points.picture.add"),
        photo: tr(match some {
            true => "ui.points.picture.other",
            false => "ui.points.picture.short",
        }),
        remove: tr("ui.points.picture.remove"),
    }
}

pub fn note_form(draft: &PointDraft, task: Option<&BoardTask>) -> NoteForm {
    let place = draft.place.as_ref().zip(task);
    let pictures = pictures(&draft.text);
    NoteForm {
        title: tr("ui.points.note.title"),
        quick_title: tr("ui.points.note.quick"),
        task: task.map(|t| trf("ui.points.note.in", &[("task", t.title.clone())])),
        into: tr("ui.points.note.into"),
        change_task: tr("ui.points.change"),
        place: place.map(|(place, task)| place_words(task, place, None)),
        remove_place: tr("ui.points.note.no_place"),
        placeholder: tr("ui.points.note.text"),
        picture: picture_words(!pictures.is_empty()),
        pictures,
        longer: tr("ui.points.note.longer"),
        choices: [
            (For::Task, tr("ui.points.note.share")),
            (For::Me, tr("ui.points.note.private")),
        ],
        keep: draft.keep,
        save: tr("ui.points.note.save"),
        save_key: tr(match cfg!(target_os = "macos") {
            true => "ui.points.note.save_key.mac",
            false => "ui.points.note.save_key",
        }),
        foot: tr(match draft.keep {
            For::Task => "ui.points.note.foot.share",
            For::Me => "ui.points.note.foot.private",
        }),
        close: tr("ui.points.note.close"),
    }
}

/// What to say once `new_point` answered. "Undo" takes the point away.
pub fn noted(point: &PointView) -> Done {
    let say = |key: &str| trf(key, &[("n", point.number.to_string())]);
    Done {
        text: say("ui.points.done.note"),
        undo: Some(UndoWords::new(
            Undoing::Delete(point.id),
            say("ui.points.undone.note"),
        )),
    }
}

/// The same after `add_private_point`.
pub fn noted_private(point: &PrivatePoint) -> Done {
    Done {
        text: tr("ui.points.done.note_private"),
        undo: Some(UndoWords::new(
            Undoing::DeletePrivate(point.id.clone()),
            tr("ui.points.undone.note_private"),
        )),
    }
}

/// Changing a point nobody has read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditForm {
    /// "Point 14", or "For me".
    pub title: String,
    /// The text to start from.
    pub text: String,
    pub placeholder: String,
    pub picture: PictureWords,
    /// "Save changes".
    pub save: String,
    pub cancel: String,
    pub foot: String,
}

pub fn edit_form(point: &PointView) -> EditForm {
    let foot = tr("ui.points.edit.unread");
    editing(point_name(point.number), &point.text, foot)
}

pub fn edit_private_form(point: &PrivatePoint) -> EditForm {
    let foot = tr("ui.points.note.foot.private");
    editing(private_word(), &point.text, foot)
}

fn editing(title: String, text: &str, foot: String) -> EditForm {
    EditForm {
        title,
        text: text.to_owned(),
        placeholder: tr("ui.points.note.text"),
        picture: picture_words(!pictures(text).is_empty()),
        save: tr("ui.points.update"),
        cancel: tr("ui.points.cancel"),
        foot,
    }
}

/// What `edit_point` needs. `None` when nothing changed or nothing is left: close the form, or
/// leave its button off.
pub fn edited(before: &str, text: &str) -> Option<PointEdit> {
    let text = text.trim();
    let changed = !text.is_empty() && text != before.trim();
    changed.then(|| PointEdit {
        text: text.to_owned(),
        ..PointEdit::default()
    })
}
