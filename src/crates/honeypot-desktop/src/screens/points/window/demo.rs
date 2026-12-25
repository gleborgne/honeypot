//! `--screen quick-note…`: the window in a state. The mock only.

use std::sync::Arc;

use gpui_kit::*;
use honeypot_core::{MachineId, ProjectId};

use super::{Done, Kept, NoteWindow, open};
use crate::screens::points::pick::{self, Chooser};
use honeypot_client::ServiceClient;
use honeypot_view::points::{self as model, For};
use honeypot_view::quick_note::{self, Mode, Spot, destination};
use honeypot_view::task_title::title_of;

pub fn demo(client: Arc<dyn ServiceClient>, name: &str, cx: &mut App) {
    open(client, cx);
    let Some((handle, view)) = cx.default_global::<Kept>().window.clone() else {
        return;
    };
    let name = name.to_owned();
    let _ = handle.update(cx, |_, window, cx| {
        let _ = view.update(cx, |this, cx| this.demo_state(&name, window, cx));
    });
}

impl NoteWindow {
    fn demo_state(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let english = honeypot_i18n::current_locale() == "en";
        let point = if english {
            "The save button stays grey after an error: I have to reload the page."
        } else {
            "Le bouton Enregistrer reste grisé après une erreur : il faut recharger la page."
        };
        let task = if english {
            "The menu sticks out on the right of a narrow screen.\n\
             Seen on the sign-up page, at 360 px."
        } else {
            "Le menu dépasse à droite sur un écran étroit.\n\
             Vu sur la page d'inscription, à 360 px."
        };
        if name != "quick-note-pick" && self.task.is_none() {
            let first = self.store.board.iter().find(|t| t.closed_at.is_none());
            if let Some(task) = first.map(|t| t.id.clone()) {
                self.choose(task, window, cx);
            }
        }
        let new = [
            "quick-note-task",
            "quick-note-projects",
            "quick-note-machines",
            "quick-note-machine-away",
            "quick-note-project-gone",
            "quick-note-sending",
            "quick-note-created",
            "quick-note-missing",
        ]
        .contains(&name);
        if new {
            self.switch_mode(Mode::Task, window, cx);
        }
        if name != "quick-note-empty" {
            let text = if new { task } else { point };
            self.field.input.update(cx, |input, cx| {
                input.set_value(text, window, cx);
            });
        }
        self.keep = if name == "quick-note-mine" {
            For::Me
        } else {
            For::Task
        };
        match name {
            "quick-note-pick" => self.pick = Some(pick::open(window, cx)),
            "quick-note-projects" | "quick-note-machines" => self.pick_project(window, cx),
            // A project of the silent machine.
            "quick-note-machine-away" => {
                self.spot = Some(Spot {
                    machine: Some(MachineId::from("demo-macbook")),
                    project: Some(ProjectId::from("site-web")),
                });
            }
            "quick-note-project-gone" => {
                self.spot = Some(Spot {
                    machine: None,
                    project: Some(ProjectId::from("gone")),
                });
            }
            "quick-note-task-gone" => self.task = Some("gone".into()),
            "quick-note-unsaved" => crate::prefs::write_nowhere(),
            "quick-note-sending" => {
                self.busy = true;
                self.field.leaves();
            }
            "quick-note-failed" => {
                let away =
                    honeypot_client::ClientError::Unavailable("http://127.0.0.1:8123".into());
                self.field.error = Some(away.to_string().into());
            }
            "quick-note-done" => {
                let noted = honeypot_core::PrivatePoint {
                    id: "quick".into(),
                    at: jiff::Timestamp::now(),
                    text: point.into(),
                    place: None,
                };
                self.done = Some(Done::Point(model::noted_private(&noted).text.into()));
            }
            "quick-note-created" | "quick-note-missing" => {
                let shelves = self.shelves();
                let spot = Spot {
                    machine: None,
                    project: Some(ProjectId::from("inwink-front")),
                };
                let to = destination(&spot, &shelves);
                let made = quick_note::created(&to, &title_of(task), name.ends_with("missing"));
                self.done = Some(Done::Task(made));
            }
            _ => {}
        }
        cx.notify();
    }
}
