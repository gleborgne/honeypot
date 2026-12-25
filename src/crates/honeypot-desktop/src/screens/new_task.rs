//! New task: a dialog over any screen, to write a task down without leaving what one was doing.
//! One box to say what to do, the files that go with it, the projects, who does it and how
//! ([`options`]). "Create" keeps it for later, "Create and launch" starts it at once; both close the dialog and stay on
//! the screen, where a card says what was done ([`created`]). Closed before that, the dialog keeps
//! what was written. Everything else (name, criteria, planning) is on the page of the task
//! ([`super::prepare`]).

use std::sync::Arc;

use gpui_kit::component::input::InputEvent;
use gpui_kit::*;
use honeypot_core::{MachineId, ProjectId, TaskId};

use crate::app::Shell;
use crate::screens::description::{self, Incoming};
use crate::screens::launch::{self, LaunchDialog};
use crate::screens::launch_checks;
use crate::screens::link_picker;
use crate::screens::pickers::{self, Place};
use crate::service_process::ServiceState;
use crate::store::{Side, Store};
use honeypot_client::board::NewTask;
use honeypot_client::description as model;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::layers;
use honeypot_ui::markdown_box::{BoxView, MarkdownBox, Pictures};
use honeypot_ui::theme::{self, c};
use honeypot_view::launch_checks::Gate;
use honeypot_view::viewmodel;

mod created;
mod options;
mod place;

pub use created::render as said;
pub use place::demo as demo_machine;

/// Most of the window's height the launch options may take.
const OPTIONS_SHARE: f32 = 0.5;

/// Widest the dialog gets: a line of text must stay easy to read.
const WIDTH: f32 = 860.;

/// Longest name taken from the text, in characters.
const TITLE_CHARS: usize = 80;

pub struct NewTaskState {
    /// The dialog is on screen.
    open: bool,
    said: created::Said,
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
    /// What is missing or went wrong, under the box.
    notice: Option<SharedString>,
    /// The creation is on its way.
    busy: bool,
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
        cx.subscribe_in(
            text.editor(),
            window,
            |shell: &mut Shell, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    shell.new_task.notice = None;
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            open: false,
            said: created::Said::default(),
            text,
            machine: None,
            links: Links::default(),
            links_chosen: false,
            launcher: None,
            options: options::Options::new(window, cx),
            pending: Vec::new(),
            notice: None,
            busy: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Called when the dialog opens: what the filter shows. What was being written stays, with
    /// its links.
    fn prepare(&mut self, filter: Links, store: &Store, cx: &App) {
        self.notice = None;
        let written = !self.text.value(cx).trim().is_empty() || !self.pending.is_empty();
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
        self.text.set_value(text, window, cx);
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
    was_open
}

/// The name of a task from what the human wrote: its first line with words, without its
/// Markdown marks, cut at a word.
fn title_of(text: &str) -> String {
    let text = model::without_images(text).replace("**", "");
    let line = text
        .lines()
        .map(|l| {
            let l = l.trim().trim_start_matches(['#', '-', '*', '>', ' ']);
            l.strip_prefix("[ ] ").unwrap_or(l).trim()
        })
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    if line.chars().count() <= TITLE_CHARS {
        return line.to_owned();
    }
    let cut: String = line.chars().take(TITLE_CHARS).collect();
    let cut = match cut.rsplit_once(' ') {
        Some((words, _)) if words.chars().count() > TITLE_CHARS / 2 => words.to_owned(),
        _ => cut,
    };
    format!("{}…", cut.trim_end_matches([',', ';', ':', ' ', '.']))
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

/// What the creation did. The task exists whatever happens next.
struct Outcome {
    task: TaskId,
    /// `(file, reason key)` of those that did not go through.
    failed: Vec<(String, &'static str)>,
    /// `None`: no launch asked.
    launched: Option<ClientResult<()>>,
}

/// `project`: the main one, whose folder keeps the files.
fn create(
    client: &dyn ServiceClient,
    new: NewTask,
    project: Option<ProjectId>,
    files: Vec<(String, Incoming)>,
    launch: Option<LaunchOptions>,
) -> ClientResult<Outcome> {
    let project = project.unwrap_or_else(|| ProjectId::from(api::NO_PROJECT));
    let written = new.description.clone();
    let mut text = written.clone();
    let task = client.add_task(new)?;
    let mut failed = Vec::new();
    let mut renamed = Vec::new();
    for (name, file) in files {
        match description::upload(client, &project, &task, &name, file) {
            Ok(stored) if stored == name => {}
            Ok(stored) => {
                text = model::rename_link(&text, &name, &stored);
                renamed.push(stored);
            }
            Err(reason) => {
                text = model::remove_link_lines(&text, &name);
                failed.push((name, reason));
            }
        }
    }
    // The task exists: an error here would have the human create it a second time. The pictures
    // whose link stays wrong are reported with the others.
    if text != written && client.set_task_description(&project, &task, &text).is_err() {
        let reason = "ui.description.error.upload";
        failed.extend(renamed.into_iter().map(|name| (name, reason)));
    }
    // A run copies the files when it starts: they go first. One is missing: the human decides.
    let launched = launch
        .filter(|_| failed.is_empty())
        .map(|options| client.start_execution(&task, options).map(|_| ()));
    Ok(Outcome {
        task,
        failed,
        launched,
    })
}

fn submit(shell: &mut Shell, launch: bool, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.new_task;
    if st.busy {
        return;
    }
    let text = st.text.value(cx).trim().to_owned();
    let title = title_of(&text);
    if title.is_empty() {
        st.notice = Some(tr("ui.new.need_text"));
        cx.notify();
        return;
    }
    if place::blocked(shell) {
        return;
    }
    let st = &mut shell.new_task;
    let scope = st.links.scope(&st.side(&shell.store).tree);
    if launch && scope.is_empty() {
        st.notice = Some(tr("ui.new.need_project"));
        link_picker::open(shell, Place::NewTask, window, cx);
        return;
    }
    let side = st.side(&shell.store);
    let launcher = pickers::chosen(side, &scope, st.launcher.as_deref());
    let subject = options::subject(shell, &scope, launcher.as_deref());
    let gate = launch_checks::gate(shell, subject.as_ref());
    let repos = launch::repos_of(Place::NewTask.side(shell), &scope);
    let st = &mut shell.new_task;
    let launch = match (launch, launcher) {
        (false, _) => None,
        (true, Some(orchestration)) => {
            // The line above the buttons says why.
            let Gate::Open(end) = gate else {
                return;
            };
            Some(st.options.of_launch(orchestration, &repos, end, cx))
        }
        (true, None) => {
            st.notice = Some(tr("ui.new.need_agent"));
            cx.notify();
            return;
        }
    };
    st.busy = true;
    st.notice = None;
    shell.store.error = None;
    let project = scope.first().cloned();
    let files = st
        .pending
        .iter()
        .filter(|p| p.is_sent(&text))
        .map(|p| (p.name.clone(), p.file.clone()))
        .collect();
    let new = NewTask {
        title: title.clone(),
        description: text,
        links: st.links.clone(),
    };
    let wanted = launch.clone();
    let machine = st.machine.clone();
    description::spawn_on(
        Arc::clone(&shell.store.side(machine.as_ref()).client),
        window,
        cx,
        move |client| create(client, new, project, files, launch),
        move |shell, result, window, cx| {
            // The dialog cannot change meanwhile.
            if let Ok(outcome) = &result {
                shell.store.settle(&outcome.task, machine.as_ref());
            }
            finish(shell, title, wanted, result, window, cx)
        },
    );
    cx.notify();
}

/// The first task, written in the first-launch guide, which is over. The dialog opens only when
/// something is missing.
pub fn create_from_guide(
    shell: &mut Shell,
    links: Links,
    text: String,
    launch: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.new_task.link_to(links);
    shell.new_task.text.set_value(text, window, cx);
    submit(shell, launch, window, cx);
    if !shell.new_task.busy {
        let notice = shell.new_task.notice.take();
        open(shell, window, cx);
        shell.new_task.notice = notice;
    }
}

/// `wanted`: the launch the human asked for.
fn finish(
    shell: &mut Shell,
    title: String,
    wanted: Option<LaunchOptions>,
    result: ClientResult<Outcome>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.new_task.busy = false;
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(error) => {
            // Nothing exists: the form stays as it was, and says why. The red line of the
            // window, behind it, has the details.
            let machine = shell.new_task.machine.as_ref();
            let Some(problem) = shell.store.refusal(error, machine) else {
                return;
            };
            // Asked from the first-launch guide: the dialog was not there.
            open(shell, window, cx);
            shell.new_task.notice = Some(problem.text.clone().into());
            shell.store.error = Some(problem);
            cx.notify();
            return;
        }
    };
    let st = &mut shell.new_task;
    st.links_chosen = false;
    st.machine = None;
    let links = std::mem::take(&mut st.links);
    st.options.reset();
    st.text.set_value("", window, cx);
    for pending in std::mem::take(&mut st.pending) {
        if let Some(image) = pending.preview {
            description::remember(shell, &outcome.task, &pending.name, image);
        }
    }
    for (file, reason) in &outcome.failed {
        description::fail(shell, &outcome.task, file, reason);
    }
    shell.checks.done();
    shell.store.refresh();
    // The human stays where they were, and is told what was done.
    close(shell);
    let asked = wanted.is_some();
    // The task exists: the next try starts that one, with the same choices.
    if let (Some(options), Some(Err(error))) = (wanted, &outcome.launched) {
        let recipe = Some(options.orchestration.clone());
        let task = outcome.task.clone();
        let dialog = LaunchDialog::new(task, title.clone(), links, recipe, &shell.store);
        shell.launch = Some(dialog.refused(options, error));
    }
    let done = created::Done {
        files_missing: !outcome.failed.is_empty(),
        wanted: asked,
        launched: matches!(outcome.launched, Some(Ok(()))),
    };
    created::say(shell, outcome.task, title, done, window, cx);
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
            chip = chip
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
    let side = shell.new_task.side(&shell.store);
    let scope = shell.new_task.links.scope(&side.tree);
    let picked = shell.new_task.launcher.as_deref();
    let launcher = pickers::chosen(side, &scope, picked);
    options::sync(shell, &scope, launcher.as_deref(), window, cx);
    let shell: &Shell = shell;
    let st = &shell.new_task;
    let subject = options::subject(shell, &scope, launcher.as_deref());
    let checks = launch_checks::view(shell, subject.as_ref(), cx);
    let blocked = place::blocked(shell);
    let open = matches!(launch_checks::gate(shell, subject.as_ref()), Gate::Open(_));
    let trouble = place::trouble(shell);
    let how = options::section(shell, &scope, cx);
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
        tools: vec![description::attach_tool("new-attach", receive, cx)],
        toggle: true,
        framed: false,
        rows: 8,
    };
    let text = st.text.view(view, window, cx);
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
        .min_h_0()
        .gap(px(14.))
        .overflow_y_scroll()
        .child(text)
        .child(files(shell, cx));
    // In a low window the options scroll on their own, so that the text keeps some room.
    let how = div()
        .id("new-options-box")
        .flex()
        .flex_col()
        .flex_none()
        .gap_2()
        .max_h(window.viewport_size().height * OPTIONS_SHARE)
        .overflow_y_scroll()
        .children(trouble.map(Div::flex_none))
        .children(checks.map(Div::flex_none))
        .child(how.flex_none());
    let foot = div().flex().flex_none().flex_wrap().gap(px(10.));
    let foot = match place::field(shell, &scope, cx) {
        // Several machines: a row says what is worked on, where and by whom.
        Some(field) => foot
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(18.))
                    .child(
                        place::labelled("ui.machines.where.project", links)
                            .flex_1()
                            .min_w(px(200.)),
                    )
                    .child(place::labelled("ui.machines.where", field))
                    .child(place::labelled("ui.pick.tip", picker)),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(10.))
                    .child(later)
                    .child(now),
            ),
        None => foot.items_center().child(links).child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .child(picker)
                .child(later)
                .child(now),
        ),
    };
    let panel = modal_panel(WIDTH)
        .max_h(relative(0.94))
        .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(c(theme::SURFACE_SOFT)))
        .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
            description::take_drop(this, paths, receive, window, cx)
        }))
        .child(dialog_title(tr("ui.new.title"), close).flex_none())
        .child(writing)
        .child(div().h(px(1.)).flex_none().bg(c(theme::BORDER)))
        .child(how)
        .child(foot)
        .children(notice.map(|notice| notice.flex_none()));
    modal(LAYER, panel)
}

#[cfg(test)]
mod tests {
    use super::{Incoming, LaunchOptions, NewTask, ProjectId, TITLE_CHARS, create, mock, title_of};
    use honeypot_client::ServiceClient;
    use honeypot_client::task_attachments::TaskAttachmentClient;

    #[test]
    fn the_first_line_names_the_task() {
        assert_eq!(
            title_of("\n  # Trier les sessions\nsuite"),
            "Trier les sessions"
        );
        assert_eq!(title_of("- une puce"), "une puce");
        assert_eq!(title_of("- [ ] **trier** les dates"), "trier les dates");
        assert_eq!(
            title_of("![capture 1](attachments/capture-1.png)\nTrier"),
            "Trier"
        );
        assert_eq!(title_of("   \n"), "");
        let long = "Dans le programme, les sessions ne sont pas triées par heure de début quand \
                    on change de jour";
        assert_eq!(
            title_of(long),
            "Dans le programme, les sessions ne sont pas triées par heure de début quand on…"
        );
        assert!(title_of(&"é".repeat(200)).chars().count() <= TITLE_CHARS + 1);
    }

    #[test]
    fn a_task_is_created_then_gets_its_files_then_starts() {
        let client = mock::MockClient::new();
        let new = |title: &str| NewTask {
            title: title.into(),
            description: title.into(),
            links: vec![ProjectId::from("inwink-front")].into(),
        };
        let main = || Some(ProjectId::from("inwink-front"));
        let png = Incoming::Bytes {
            media_type: "image/png".into(),
            bytes: vec![1, 2, 3],
        };
        let launch = || {
            Some(LaunchOptions {
                orchestration: "feature-standard".into(),
                ..Default::default()
            })
        };
        let files = vec![("capture-1.png".to_owned(), png)];
        let done = create(&client, new("a"), main(), files, launch()).unwrap();
        assert!(done.failed.is_empty());
        assert!(matches!(done.launched, Some(Ok(()))));
        let project = ProjectId::from("inwink-front");
        let stored = client.task_attachments(&project, &done.task).unwrap();
        assert_eq!(stored[0].file, "capture-1.png");

        // A file that cannot be read: the task is there, not started.
        let files = vec![("x.md".to_owned(), Incoming::File("no/such/x.md".into()))];
        let done = create(&client, new("b"), main(), files, launch()).unwrap();
        assert_eq!(done.failed.len(), 1);
        assert!(done.launched.is_none());

        // A picture that cannot be read leaves no link behind.
        let link = honeypot_client::description::image_link("x.png");
        let task = NewTask {
            description: format!("avant\n{link}\naprès"),
            ..new("d")
        };
        let files = vec![("x.png".to_owned(), Incoming::File("no/such/x.png".into()))];
        let done = create(&client, task, main(), files, None).unwrap();
        let text = client.task_fields(&done.task).unwrap().description;
        assert_eq!(text, "avant\naprès");

        let done = create(&client, new("c"), main(), vec![], None).unwrap();
        assert!(done.launched.is_none());
    }
}
