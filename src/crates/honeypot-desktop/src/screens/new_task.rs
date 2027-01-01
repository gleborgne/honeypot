//! New task: a dialog over any screen, to write a task down without leaving what one was doing.
//! A name when the human wants one, a box to say what to do, the files that go with it, the projects, who does it and how
//! ([`options`]). "Create" keeps it for later, "Create and launch" starts it at once; both close the dialog as soon as
//! the task exists and stay on the screen, where a card says what was done ([`created`]) and how the launch goes
//! ([`launching`]). Closed before that, the dialog keeps
//! what was written. Everything else (criteria, planning) is on the page of the task
//! ([`super::prepare`]).

use std::sync::Arc;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::{MachineId, ProjectId, TaskId};

use crate::app::Shell;
use crate::dictation;
use crate::screens::description::{self, Incoming};
use crate::screens::launch;
use crate::screens::launch_checks;
use crate::screens::link_picker;
use crate::screens::pickers::{self, Place};
use crate::service_process::ServiceState;
use crate::store::{Side, Store};
use honeypot_client::description as model;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::layers;
use honeypot_ui::markdown_box::{BoxView, MarkdownBox, Pictures};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel;

mod created;
mod creation;
mod launching;
mod options;
mod place;
mod ticket;

pub use created::render as said;
pub(crate) use creation::create;
pub use creation::create_from_guide;
use creation::submit;
pub use launching::is_launching;
pub use place::{demo as demo_machine, demo_code};
pub(crate) use ticket::label as ticket_account_label;
pub use ticket::{back, demo as demo_ticket};

/// Most of the window's height the launch options may take.
const OPTIONS_SHARE: f32 = 0.6;

/// Widest the dialog gets: a line of text must stay easy to read.
const WIDTH: f32 = 860.;
/// The tools of the text and a few lines of it, even in a low window.
const TEXT_LEAST: f32 = 120.;

pub struct NewTaskState {
    /// The dialog is on screen.
    open: bool,
    said: created::Said,
    /// The name the human gives; empty, the task takes the first words of the text.
    name: Entity<InputState>,
    text: MarkdownBox,
    /// Where the task goes; `None`: this computer. Its links, its agents and its repos are of
    /// that machine.
    machine: Option<MachineId>,
    links: Links,
    /// The human chose the links: the default no longer changes them.
    links_chosen: bool,
    /// What the human picked in the "who does it" menu.
    launcher: Option<String>,
    options: options::Options,
    /// Files given before the task exists, uploaded right after its creation.
    pending: Vec<Pending>,
    ticket: ticket::TicketState,
    /// What is missing or went wrong, under the box.
    notice: Option<SharedString>,
    /// The creation is on its way.
    busy: bool,
    /// The tasks just created whose run is being prepared.
    launching: Vec<TaskId>,
}

struct Pending {
    name: String,
    file: Incoming,
    preview: Option<Arc<Image>>,
    /// Shown in the text, by a link: taken out of the text, it is not sent. It is kept all the
    /// same, for an undo that brings the link back.
    inline: bool,
}

impl Pending {
    fn is_sent(&self, text: &str) -> bool {
        !self.inline || model::is_referenced(text, &self.name)
    }
}

impl NewTaskState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let text = MarkdownBox::new(tr("ui.new.placeholder"), window, cx);
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.new.name_hint")));
        let typed = |shell: &mut Shell, event: &InputEvent, cx: &mut Context<Shell>| {
            if matches!(event, InputEvent::Change) {
                shell.typed_in_editor();
                if shell.new_task.notice.take().is_some() {
                    cx.notify();
                }
            }
        };
        cx.subscribe_in(text.editor(), window, move |shell, _, event, _, cx| {
            typed(shell, event, cx)
        })
        .detach();
        cx.subscribe_in(&name, window, move |shell, _, event, _, cx| {
            typed(shell, event, cx)
        })
        .detach();
        Self {
            open: false,
            said: created::Said::default(),
            name,
            text,
            machine: None,
            links: Links::default(),
            links_chosen: false,
            launcher: None,
            options: options::Options::new(),
            pending: Vec::new(),
            ticket: ticket::TicketState::default(),
            notice: None,
            busy: false,
            launching: Vec::new(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    #[cfg(test)]
    pub fn written(&self, cx: &App) -> String {
        self.text.value(cx)
    }

    /// Called when the dialog opens: what the filter shows. What was being written stays, with
    /// its links.
    fn prepare(&mut self, filter: Links, store: &Store, cx: &App) {
        self.notice = None;
        let written = !self.text.value(cx).trim().is_empty()
            || !self.name.read(cx).value().trim().is_empty()
            || !self.pending.is_empty();
        if written && (self.links_chosen || !self.links.is_empty()) {
            return;
        }
        // The filter shows the projects of this computer.
        self.machine = None;
        let scope = self.links.scope(&store.tree);
        let linked = filter.projects.iter().all(|p| scope.contains(p))
            && filter.groups.iter().all(|g| self.links.groups.contains(g));
        if !linked {
            self.links = filter;
        }
        self.fill(store);
    }

    /// The only project there is needs no choice (the list may come after the dialog).
    pub fn fill(&mut self, store: &Store) {
        let gone = |id: &MachineId| store.machine(id).is_none();
        if self.machine.as_ref().is_some_and(gone) {
            self.machine = None;
            self.links = Links::default();
        }
        if let [only] = self.side(store).projects.as_slice()
            && self.links.is_empty()
            && !self.links_chosen
        {
            self.links = vec![only.id.clone()].into();
        }
    }

    /// What the machine of the task said.
    pub fn side<'a>(&self, store: &'a Store) -> &'a Side {
        store.side(self.machine.as_ref())
    }

    /// Fills the box with a task drafted from a chat (§9): the human reads and corrects it.
    pub fn prefill(
        &mut self,
        project: ProjectId,
        draft: &viewmodel::TaskDraft,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        self.machine = None;
        self.links = vec![project].into();
        let text = if draft.description.starts_with(&draft.title) {
            draft.description.clone()
        } else {
            format!("{}\n\n{}", draft.title, draft.description)
        };
        self.ticket.forget();
        self.text.set_value(text, window, cx);
        self.set_name(draft.title.clone(), window, cx);
    }

    fn set_name(&self, name: String, window: &mut Window, cx: &mut Context<Shell>) {
        self.name
            .update(cx, |input, cx| input.set_value(name, window, cx));
    }

    /// The human asked for a task there: the filter no longer says where.
    pub fn link_to(&mut self, links: Links) {
        self.machine = None;
        self.links = links;
        self.links_chosen = true;
    }
}

pub const LAYER: &str = "new-task-scrim";

/// Opens the dialog over the current screen, the cursor in its box. Not before the first run is
/// over: the start-up screens have no tasks.
pub fn open(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.hand_over(cx, open) {
        return;
    }
    let running = matches!(shell.service.state(), ServiceState::Running { .. });
    if !running || shell.startup.ready {
        return;
    }
    if !shell.new_task.open {
        shell.project_menu = false;
        shell.open_menu = None;
        let filter = shell.filter_links();
        let st = &mut shell.new_task;
        st.prepare(filter, &shell.store, cx);
        st.open = true;
        layers::remember(window, cx);
    }
    shell.new_task.text.focus(window, cx);
    cx.notify();
}

/// Closes the dialog; what was written stays for the next time. `false`: it was not open. While
/// the task is being created, it stays.
pub fn close(shell: &mut Shell) -> bool {
    let st = &mut shell.new_task;
    let was_open = st.open;
    st.open = was_open && st.busy;
    st.ticket.stop_picking();
    was_open
}

fn receive(shell: &mut Shell, files: Vec<Incoming>, window: &mut Window, cx: &mut Context<Shell>) {
    for file in files {
        let st = &mut shell.new_task;
        let taken: Vec<String> = st
            .pending
            .iter()
            .map(|p| p.name.clone())
            .chain(model::referenced_files(&st.text.value(cx)))
            .collect();
        let Some(name) = file.name(&taken) else {
            st.notice = Some(tr("ui.description.error.type"));
            continue;
        };
        let preview = file.preview_image();
        // An image of the disk is read in the background, to draw it.
        if preview.is_none() && file.is_image() {
            let (name, file) = (name.clone(), file.clone());
            description::spawn(
                shell,
                window,
                cx,
                move |_| file.read().ok(),
                move |shell, ready, _, cx| {
                    let Some(ready) = ready else { return };
                    let format =
                        ImageFormat::from_mime_type(&ready.media_type).unwrap_or(ImageFormat::Png);
                    if let Some(p) = shell.new_task.pending.iter_mut().find(|p| p.name == name) {
                        p.preview = Some(Arc::new(Image::from_bytes(format, ready.bytes)));
                    }
                    cx.notify();
                },
            );
        }
        let inline = file.is_image();
        if inline {
            let link = model::image_link(&name);
            shell.new_task.text.insert_line(&link, window, cx);
        }
        shell.new_task.pending.push(Pending {
            name,
            file,
            preview,
            inline,
        });
    }
    cx.notify();
}

fn set_links(shell: &mut Shell, links: Links, _: &mut Window, _: &mut Context<Shell>) {
    shell.new_task.links = links;
    shell.new_task.links_chosen = true;
    shell.new_task.notice = None;
}

fn pick(shell: &mut Shell, id: String, _: &mut Window, _: &mut Context<Shell>) {
    crate::prefs::set_last_recipe(&id);
    shell.new_task.launcher = Some(id);
}

/// Demo: a piece of work written with some formatting, and a screenshot pasted in the middle.
pub fn demo_paste(shell: &mut Shell, png: Vec<u8>, window: &mut Window, cx: &mut Context<Shell>) {
    // Demo data, like the mock's tasks (not UI text).
    let before = "# Trier les sessions du programme\n\nLes sessions ne sont **pas triées** par \
                  heure de début quand on change de jour :\n";
    let after = "\nÀ faire :\n\n- [ ] trier par heure de début, *puis* par salle\n\
                 - [ ] garder le tri quand on change de jour";
    let text = shell.new_task.text.clone();
    text.set_value(format!("{before}{after}"), window, cx);
    text.editor().update(cx, |e, cx| {
        e.set_selected_range(before.len()..before.len(), cx)
    });
    receive(
        shell,
        vec![Incoming::Bytes {
            media_type: "image/png".into(),
            bytes: png,
        }],
        window,
        cx,
    );
}

/// Demo: a recipe that cannot run to its end in the repositories of the project.
pub fn demo_blocked(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let links = vec![ProjectId::from("api-events")].into();
    // Demo data, like the mock's tasks (not UI text).
    let text = "Ajouter l’export CSV des inscriptions".to_owned();
    shell.new_task.link_to(links);
    shell.new_task.text.set_value(text, window, cx);
    shell.new_task.launcher = Some("feature-standard".into());
}

fn files(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let mut row = div().flex().flex_wrap().items_center().gap_2();
    for pending in shell.new_task.pending.iter().filter(|p| !p.inline) {
        let name = pending.name.clone();
        let large = pending.preview.clone();
        let mut chip = description::file_chip(
            SharedString::from(format!("new-file-{name}")),
            &name,
            pending.preview.clone(),
        );
        if let Some(large) = large {
            chip = focusable(chip)
                .role(Role::Button)
                .aria_label(tr("ui.document.open.image"))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.lightbox = Some(large.clone());
                    cx.notify();
                }));
        }
        row = row.child(
            chip.child(
                icon_button(
                    SharedString::from(format!("new-file-remove-{name}")),
                    AppIcon::Close,
                    tr("ui.files.remove"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.new_task.pending.retain(|p| p.name != name);
                    cx.notify();
                })),
            ),
        );
    }
    row.child(muted(tr("ui.files.hint")))
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    if let Some(picking) = ticket::render(shell, cx) {
        return picking;
    }
    let side = shell.new_task.side(&shell.store);
    let scope = shell.new_task.links.scope(&side.tree);
    let picked = shell.new_task.launcher.as_deref();
    let launcher = pickers::chosen(side, &scope, picked);
    options::sync(shell, &scope, launcher.as_deref(), window, cx);
    let shell: &Shell = shell;
    let st = &shell.new_task;
    let subject = options::subject(shell, &scope, launcher.as_deref());
    let (checks, open) = launch_checks::view(shell, subject.as_ref(), cx);
    let blocked = place::blocked(shell);
    let trouble = place::trouble(shell);
    let how = options::section(shell, &scope, cx);
    let review = options::review(shell, &scope, cx);
    let links = link_picker::chips(shell, Place::NewTask, &st.links, set_links, cx).flex_1();
    let links = links.children(place::no_project(shell));
    let picker =
        pickers::launcher_picker(shell, Place::NewTask, &scope, launcher.as_deref(), pick, cx);
    let later = tall(button(
        "new-create",
        tr("ui.new.create"),
        BtnKind::Secondary,
    ));
    let now = tall(button_with_icon(
        "new-launch",
        AppIcon::Play,
        tr("ui.new.create_launch"),
        BtnKind::Primary,
    ));
    let (later, now) = if st.busy || blocked {
        (disabled(later), disabled(now))
    } else {
        (
            later.on_click(cx.listener(|this, _, window, cx| submit(this, false, window, cx))),
            if open {
                now.on_click(cx.listener(|this, _, window, cx| submit(this, true, window, cx)))
            } else {
                disabled(now)
            },
        )
    };
    let pictures: Pictures = st
        .pending
        .iter()
        .filter_map(|p| Some((p.name.clone(), p.preview.clone()?)))
        .collect();
    let view = BoxView {
        id: "new-text",
        label: tr("ui.new.title"),
        pictures,
        on_paste: description::on_paste(receive, cx),
        tools: description::tools("new-attach", receive, cx),
        voice: description::voice("new-dictate", &st.text, cx),
        toggle: true,
        framed: false,
        // What another machine needs to know takes the room.
        rows: if st.machine.is_some() { 4 } else { 8 },
        tallest: None,
        enlarges: true,
        busy: false,
    };
    let text = st.text.view(view, window, cx);
    let name = Input::new(&st.name).aria_label(tr("ui.prepare.title"));
    let name = dictation::beside(&st.name, name, cx);
    let notice = st.notice.clone().map(|text| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
            .text_size(theme::text_secondary())
            .child(icon(AppIcon::CircleAlert, ICON_SMALL))
            .child(div().min_w_0().child(text))
    });
    let close = dialog_close("new-task-x", !st.busy).on_click(cx.listener(|this, _, _, cx| {
        close(this);
        cx.notify();
    }));
    // The text and its files scroll in a low window: the buttons always show.
    let writing = div()
        .id("new-task-box")
        .flex()
        .flex_col()
        .flex_shrink_1()
        .min_h(px(TEXT_LEAST))
        .gap(px(14.))
        .overflow_y_scroll()
        .child(text)
        .child(files(shell, cx));
    // In a low window the options scroll on their own, so that the text keeps some room.
    let how = div()
        .id("new-options-box")
        .flex()
        .flex_col()
        .flex_shrink_1()
        .min_h_0()
        .gap_2()
        .max_h(window.viewport_size().height * OPTIONS_SHARE)
        // What scrolls is cut at its edge: room for the ring of the keyboard.
        .mx(px(-6.))
        .px(px(6.))
        .overflow_y_scroll()
        .children(trouble.map(Div::flex_none))
        .children(checks.map(Div::flex_none))
        .children(review)
        .child(how.flex_none());
    let foot = div().flex().flex_none().flex_wrap().gap(px(10.));
    // Several machines: a row says what is worked on, where and by whom, before what it means.
    let (who, foot) = match place::field(shell, &scope, cx) {
        Some(field) => {
            let who = div()
                .flex()
                .flex_none()
                .flex_wrap()
                .gap(px(18.))
                .child(
                    place::labelled("ui.machines.where.project", links)
                        .flex_1()
                        .min_w(px(200.)),
                )
                .child(place::labelled("ui.machines.where", field))
                .child(place::labelled("ui.pick.tip", picker));
            (Some(who), foot.justify_end().child(later).child(now))
        }
        None => {
            let buttons = div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .child(picker)
                .child(later)
                .child(now);
            (None, foot.items_center().child(links).child(buttons))
        }
    };
    let panel = modal_panel(WIDTH)
        .max_h(relative(0.94))
        .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(c(theme::SURFACE_SOFT)))
        .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
            description::take_drop(this, paths, receive, window, cx)
        }))
        .child(dialog_title(tr("ui.new.title"), close).flex_none())
        .child(ticket::row(shell, cx))
        .child(div().flex_none().child(name))
        .child(writing)
        .child(div().h(px(1.)).flex_none().bg(c(theme::BORDER)))
        .children(who)
        .child(how)
        .child(foot)
        .children(notice.map(|notice| notice.flex_none()));
    modal(LAYER, panel)
}
