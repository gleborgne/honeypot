//! New task: one box to say what to do, the files that go with it, the projects, who does it.
//! "Create" keeps it for later, "Create and launch" starts it at once. Everything else (name,
//! criteria, planning) is on the page of the task ([`super::prepare`]).

use std::sync::Arc;

use gpui_kit::component::input::InputEvent;
use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use crate::app::{Route, Shell};
use crate::screens::description::{self, Incoming};
use crate::screens::link_picker;
use crate::screens::pickers::{self, Place};
use crate::store::Store;
use honeypot_client::board::NewTask;
use honeypot_client::description as model;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::markdown_box::{BoxView, MarkdownBox, Pictures};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel;

/// Longest name taken from the text, in characters.
const TITLE_CHARS: usize = 80;

pub struct NewTaskState {
    text: MarkdownBox,
    links: Links,
    /// The human chose the links: the default no longer changes them.
    links_chosen: bool,
    /// What the human picked in the "who does it" menu.
    launcher: Option<String>,
    /// Files given before the task exists, uploaded right after its creation.
    pending: Vec<Pending>,
    /// What is missing, under the box.
    notice: Option<&'static str>,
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
            text,
            links: Links::default(),
            links_chosen: false,
            launcher: None,
            pending: Vec::new(),
            notice: None,
            busy: false,
        }
    }

    /// Called when the screen opens: what the filter shows. What was being written stays.
    pub fn prepare(&mut self, filter: Links, store: &Store) {
        self.notice = None;
        let scope = self.links.scope(&store.tree);
        let linked = filter.projects.iter().all(|p| scope.contains(p))
            && filter.groups.iter().all(|g| self.links.groups.contains(g));
        if !linked {
            self.links = filter;
        }
        self.fill(store);
    }

    /// The only project there is needs no choice (the list may come after the screen).
    pub fn fill(&mut self, store: &Store) {
        if let [only] = store.projects.as_slice()
            && self.links.is_empty()
            && !self.links_chosen
        {
            self.links = vec![only.id.clone()].into();
        }
    }

    /// Fills the box with a task drafted from a chat (§9): the human reads and corrects it.
    pub fn prefill(
        &mut self,
        project: ProjectId,
        draft: &viewmodel::TaskDraft,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        self.links = vec![project].into();
        let text = if draft.description.starts_with(&draft.title) {
            draft.description.clone()
        } else {
            format!("{}\n\n{}", draft.title, draft.description)
        };
        self.text.set_value(text, window, cx);
    }

    /// Goes on with a task begun in the Projects view.
    pub fn go_on(
        &mut self,
        links: Links,
        text: String,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        self.links = links;
        self.links_chosen = true;
        if !text.trim().is_empty() {
            self.text.set_value(text, window, cx);
        }
    }

    /// Puts the cursor in the box.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Shell>) {
        self.text.focus(window, cx);
    }
}

/// The name of a task from what the human wrote: its first line with words, without its
/// Markdown marks, cut at a word.
pub(super) fn title_of(text: &str) -> String {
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
            st.notice = Some("ui.description.error.type");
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
pub(super) struct Outcome {
    pub(super) task: TaskId,
    /// `(file, reason key)` of those that did not go through.
    failed: Vec<(String, &'static str)>,
    /// `None`: no launch asked.
    pub(super) launched: Option<ClientResult<()>>,
}

/// `project`: the main one, whose folder keeps the files.
pub(super) fn create(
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
        st.notice = Some("ui.new.need_text");
        cx.notify();
        return;
    }
    let scope = st.links.scope(&shell.store.tree);
    if launch && scope.is_empty() {
        st.notice = Some("ui.new.need_project");
        link_picker::open(shell, Place::NewTask, window, cx);
        return;
    }
    let launcher = pickers::chosen(&shell.store, &scope, st.launcher.as_deref());
    let launch = match (launch, launcher) {
        (false, _) => None,
        (true, Some(orchestration)) => Some(LaunchOptions {
            orchestration,
            ..Default::default()
        }),
        (true, None) => {
            st.notice = Some("ui.new.need_agent");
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
        title,
        description: text,
        links: st.links.clone(),
    };
    description::spawn(
        shell,
        window,
        cx,
        move |client| create(client, new, project, files, launch),
        finish,
    );
    cx.notify();
}

fn finish(
    shell: &mut Shell,
    result: ClientResult<Outcome>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.new_task.busy = false;
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(error) => {
            // Nothing exists: the form stays as it was.
            shell.store.error = Some(error.into());
            cx.notify();
            return;
        }
    };
    let st = &mut shell.new_task;
    st.links_chosen = false;
    st.links = Links::default();
    st.text.set_value("", window, cx);
    for pending in std::mem::take(&mut st.pending) {
        if let Some(image) = pending.preview {
            description::remember(shell, &outcome.task, &pending.name, image);
        }
    }
    let show = !outcome.failed.is_empty() || outcome.launched.is_some();
    for (file, reason) in &outcome.failed {
        description::fail(shell, &outcome.task, file, reason);
    }
    if let Some(Err(error)) = &outcome.launched {
        shell.store.error = Some(error.clone().into());
    }
    shell.store.refresh();
    // The human may have gone elsewhere meanwhile: they stay there.
    if shell.route == Route::NewTask {
        if show {
            shell.open_task(&outcome.task, window, cx);
        } else {
            shell.go(Route::Board, window, cx);
        }
    }
    cx.notify();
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
    let st = &shell.new_task;
    let scope = st.links.scope(&shell.store.tree);
    let launcher = pickers::chosen(&shell.store, &scope, st.launcher.as_deref());
    let links = link_picker::chips(shell, Place::NewTask, &st.links, set_links, cx).flex_1();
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
    let (later, now) = if st.busy {
        (disabled(later), disabled(now))
    } else {
        (
            later.on_click(cx.listener(|this, _, window, cx| submit(this, false, window, cx))),
            now.on_click(cx.listener(|this, _, window, cx| submit(this, true, window, cx))),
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
        rows: 10,
    };
    let text = st.text.view(view, window, cx);
    let notice = st.notice.map(|key| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
            .text_size(px(theme::TEXT_SECONDARY))
            .child(icon(AppIcon::CircleAlert, ICON_SMALL))
            .child(tr(key))
    });
    let form = div()
        .id("new-task-box")
        .flex()
        .flex_col()
        .gap(px(14.))
        .p(px(18.))
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .rounded(theme::radius_section())
        .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(c(theme::SURFACE_SOFT)))
        .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
            description::take_drop(this, paths, receive, window, cx)
        }))
        .child(text)
        .child(files(shell, cx))
        .child(div().h(px(1.)).bg(c(theme::BORDER)))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(links)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(10.))
                        .child(picker)
                        .child(later)
                        .child(now),
                ),
        );
    div()
        .id("new-task")
        .size_full()
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(18.))
                .w_full()
                .max_w(px(908.))
                .mx_auto()
                .px_6()
                .pt(px(48.))
                .pb_10()
                .child(
                    div()
                        .text_size(px(28.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(tr("ui.new.title")),
                )
                .child(form)
                .children(notice),
        )
        .into_any_element()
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
