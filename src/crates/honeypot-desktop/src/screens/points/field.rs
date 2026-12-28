//! The text of a point being written, with its pictures: beside the words, not as links in them.
//! The pictures go to the service when the text does.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use crate::app::Shell;
use crate::dictation;
use crate::screens::description::{self, Incoming, Receive};
use honeypot_client::description as links;
use honeypot_client::{ClientResult, ServiceClient};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::points::{self as model, Done, Noting, PictureWords, PointDraft, pictures};

/// What Enter does, in the view that holds the field.
pub type Act<V = Shell> = fn(&mut V, &mut Window, &mut Context<V>);

/// How a field on screen is reached again: where its pictures go, and where it is held.
#[derive(Clone, Copy)]
pub struct Hold {
    pub receive: Receive,
    pub find: fn(&mut Shell) -> Option<&mut Field>,
}

pub struct Field {
    pub input: Entity<TextareaState>,
    /// Pictures the text had before.
    kept: Vec<String>,
    /// Pictures added here.
    files: Vec<Added>,
    pub error: Option<SharedString>,
    /// The words are on their way: they stay as they were sent, until the answer.
    sending: bool,
}

/// A picture added to the words.
struct Added {
    /// The name it will have.
    name: String,
    file: Incoming,
    /// Made once: drawing it again copies nothing.
    preview: Option<Arc<Image>>,
}

impl Added {
    fn new(name: String, file: Incoming) -> Self {
        Self {
            name,
            preview: file.preview_image(),
            file,
        }
    }
}

/// What to store: the text with its links, and the files to send first.
#[derive(Clone)]
pub struct Written {
    pub text: String,
    files: Vec<(String, Incoming)>,
}

impl Written {
    pub fn pictures(&self) -> Vec<String> {
        self.files.iter().map(|(name, _)| name.clone()).collect()
    }

    /// For a new task: its pictures are files of the task like any other, under the usual
    /// names, not those of the pictures of a point.
    pub fn of_task(self) -> (String, Vec<(String, Incoming)>) {
        let mut text = self.text;
        let mut taken: Vec<String> = Vec::new();
        let mut files = Vec::new();
        for (name, file) in self.files {
            let after = name.strip_prefix(links::POINT_FILE);
            let plain = after.and_then(|rest| rest.split_once('-'));
            let new = links::free_name(plain.map_or(name.as_str(), |(_, plain)| plain), &taken);
            text = links::rename_link(&text, &name, &new);
            taken.push(new.clone());
            files.push((new, file));
        }
        (text, files)
    }
}

impl Field {
    /// Enter calls `save`; Shift+Enter goes to the next line.
    pub fn new<V: 'static>(
        text: &str,
        placeholder: &str,
        lines: (usize, usize),
        save: Act<V>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let kept: Vec<String> = pictures(text).into_iter().map(|p| p.file).collect();
        let words = (kept.iter()).fold(text.to_owned(), |text, file| {
            links::remove_link_lines(&text, file)
        });
        let placeholder = placeholder.to_owned();
        let input = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx)
                .auto_grow(lines.0, lines.1)
                .submit_on_enter(true)
                .placeholder(placeholder);
            input.set_value(words.trim().to_owned(), window, cx);
            input
        });
        cx.subscribe_in(
            &input,
            window,
            move |view: &mut V, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => save(view, window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        )
        .detach();
        Self {
            input,
            kept,
            files: Vec::new(),
            error: None,
            sending: false,
        }
    }

    pub fn is_sending(&self) -> bool {
        self.sending
    }

    /// The words leave: nothing is added to them or taken from them, it would be lost.
    pub fn leaves(&mut self) {
        self.sending = true;
        self.error = None;
    }

    /// They were not taken: they can be written again.
    pub fn comes_back(&mut self, why: Option<SharedString>, window: &mut Window, cx: &mut App) {
        self.sending = false;
        self.error = why;
        self.focus(window, cx);
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The text with the links of its pictures. For each draw and each key: the pictures are not
    /// copied, as [`Field::written`] does.
    pub fn text(&self, cx: &App) -> String {
        let mut draft = PointDraft {
            text: self.input.read(cx).value().trim().to_owned(),
            ..PointDraft::default()
        };
        let added = self.files.iter().map(|added| &added.name);
        for file in self.kept.iter().chain(added) {
            draft.add_picture(file);
        }
        draft.text
    }

    /// What to send, with a copy of the pictures.
    pub fn written(&self, cx: &App) -> Written {
        Written {
            text: self.text(cx),
            files: self.added(),
        }
    }

    pub fn is_empty(&self, cx: &App) -> bool {
        self.text(cx).trim().is_empty()
    }

    /// Pictures pasted, dropped or picked. The other files have nothing to do in a point.
    pub fn receive(&mut self, files: Vec<Incoming>) {
        if self.sending {
            return;
        }
        self.error = None;
        for file in files {
            let taken: Vec<String> = self.files.iter().map(|f| f.name.clone()).collect();
            let name = file.name(&taken).filter(|_| file.is_image());
            let Some(name) = name else {
                self.error = Some(tr("ui.description.error.type"));
                continue;
            };
            // Free on the service too, whatever the other points already have.
            let stamp = jiff::Timestamp::now().as_nanosecond();
            let name = format!("hp-point-{stamp}-{name}");
            self.files.push(Added::new(name, file));
        }
    }

    /// The pictures added here: kept with the words of a note left for later.
    pub fn added(&self) -> Vec<(String, Incoming)> {
        let files = self.files.iter();
        files.map(|f| (f.name.clone(), f.file.clone())).collect()
    }

    pub fn restore(&mut self, files: Vec<(String, Incoming)>) {
        let files = files.into_iter();
        self.files = files.map(|(name, file)| Added::new(name, file)).collect();
    }

    /// The text is on the service as `stored`, with the pictures `sent`: they are among those it
    /// has now. The human may have written more, or removed one, meanwhile.
    pub fn stored(&mut self, stored: &str, sent: &[String]) {
        self.error = None;
        let known: Vec<String> = pictures(stored).into_iter().map(|p| p.file).collect();
        // The new ones are at the end, in the order they were added.
        let new = known.len().saturating_sub(sent.len());
        for (name, file) in sent.iter().zip(&known[new..]) {
            if let Some(ix) = self.files.iter().position(|added| added.name == *name) {
                self.files.remove(ix);
                self.kept.push(file.clone());
            }
        }
    }

    fn remove(&mut self, file: &str, cx: &mut App) {
        if self.sending {
            return;
        }
        self.kept.retain(|kept| kept != file);
        self.files.retain(|added| added.name != file);
        // For whoever saves as the human writes.
        self.input.update(cx, |_, cx| cx.emit(InputEvent::Change));
    }

    pub fn paperclip(
        id: &'static str,
        words: &PictureWords,
        receive: Receive,
        cx: &mut Context<Shell>,
    ) -> Stateful<Div> {
        icon_button(id, AppIcon::Attach, words.add.clone(), IconBtnKind::Ghost).on_click(
            cx.listener(move |_, _, window, cx| {
                description::pick_files(receive, window, cx);
            }),
        )
    }

    /// The same, off while the words are on their way.
    pub fn clip(
        &self,
        id: &'static str,
        words: &PictureWords,
        receive: Receive,
        cx: &mut Context<Shell>,
    ) -> Stateful<Div> {
        if self.sending {
            let add = words.add.clone();
            return disabled(icon_button(id, AppIcon::Attach, add, IconBtnKind::Ghost));
        }
        Self::paperclip(id, words, receive, cx)
    }

    pub fn microphone(&self, id: &'static str, cx: &mut Context<Shell>) -> Stateful<Div> {
        if self.sending {
            let start = tr("ui.dictation.start");
            return disabled(icon_button(id, AppIcon::Mic, start, IconBtnKind::Ghost));
        }
        dictation::button(id, self.input.clone(), cx)
    }

    /// The words being written, with no frame around them.
    pub fn editor(&self, label: &str) -> Textarea {
        Textarea::new(&self.input)
            .appearance(false)
            .bordered(false)
            .disabled(self.sending)
            .aria_label(SharedString::from(label.to_owned()))
    }

    /// The frame around the editor, weaker while the words are on their way: the editor fades them.
    pub fn frame_now(&self) -> Div {
        let frame = Self::frame();
        if self.sending {
            return frame.border_color(c(theme::BORDER));
        }
        frame
    }

    /// The frame around the editor.
    pub fn frame() -> Div {
        div()
            .w_full()
            .min_h(px(44.))
            .px(px(6.))
            .py_1()
            .rounded(theme::radius_small())
            .border(px(1.5))
            .border_color(c(theme::FOCUS_RING))
            .bg(c(theme::SURFACE))
    }

    /// Why the words were not taken.
    pub fn refusal(&self) -> Option<Div> {
        self.error.clone().map(|error| {
            div()
                .text_size(theme::text_meta())
                .text_color(c(theme::DANGER))
                .child(error)
        })
    }

    /// The pictures beside the words, each with its "Remove". `seen`: those already on the
    /// task, drawn. `show`: a click shows one large; `None` where there is no room for it.
    pub fn chips<V: 'static>(
        &self,
        seen: &HashMap<String, Arc<Image>>,
        words: &PictureWords,
        find: fn(&mut V) -> Option<&mut Field>,
        show: Option<fn(&mut V, Arc<Image>)>,
        cx: &mut Context<V>,
    ) -> Option<Div> {
        let chip = |file: &str, n: usize, image: Option<Arc<Image>>, cx: &mut Context<V>| {
            let name = trf("ui.points.picture", &[("n", n.to_string())]);
            let gone = file.to_owned();
            let remove = format!("{} ({name})", words.remove);
            let remove = icon_button(
                SharedString::from(format!("point-picture-remove-{n}")),
                AppIcon::Close,
                remove,
                IconBtnKind::Ghost,
            );
            let large = show.zip(image.clone());
            let mut chip = description::file_chip(
                SharedString::from(format!("point-picture-{n}")),
                &name,
                image,
            );
            if let Some((show, large)) = large {
                chip = focusable(chip.cursor_pointer().role(Role::Button).aria_label(name))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        cx.stop_propagation();
                        show(view, Arc::clone(&large));
                        cx.notify();
                    }));
            }
            if self.sending {
                return chip.child(disabled(remove));
            }
            chip.child(remove.on_click(cx.listener(move |view, _, _, cx| {
                cx.stop_propagation();
                if let Some(field) = find(view) {
                    field.remove(&gone, cx);
                }
                cx.notify();
            })))
        };
        let kept = (self.kept.iter()).map(|file| (file.as_str(), seen.get(file).cloned()));
        let added = (self.files.iter()).map(|added| (added.name.as_str(), added.preview.clone()));
        let chips: Vec<_> = (kept.chain(added).enumerate())
            .map(|(ix, (file, image))| chip(file, ix + 1, image, cx))
            .collect();
        (!chips.is_empty()).then(|| div().flex().flex_wrap().gap_2().children(chips))
    }

    /// The box to write in. `place`: whose pictures those already there are.
    pub fn view(
        &self,
        shell: &Shell,
        label: &str,
        place: Option<(&ProjectId, &TaskId)>,
        words: &PictureWords,
        hold: Hold,
        cx: &mut Context<Shell>,
    ) -> Div {
        let Hold { receive, find } = hold;
        let seen = place.map_or_else(HashMap::new, |(project, task)| {
            let kept = self.kept.iter().map(|file| links::image_link(file));
            let text: Vec<String> = kept.collect();
            description::pictures(shell, project, task, &text.join("\n"))
        });
        let chips = self.chips(&seen, words, find, Some(show_large), cx);
        let paste = description::on_paste(receive, cx);
        let editor = self
            .editor(label)
            .on_paste(move |item, window, app| paste(item, window, app));
        let error = self.refusal();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .min_w_0()
            .child(
                self.frame_now()
                    .on_drop(
                        cx.listener(move |shell, paths: &ExternalPaths, window, cx| {
                            cx.stop_propagation();
                            description::take_drop(shell, paths, receive, window, cx);
                        }),
                    )
                    .child(editor),
            )
            .children(chips)
            .children(error)
    }
}

fn show_large(shell: &mut Shell, image: Arc<Image>) {
    shell.lightbox = Some(image);
}

/// Writes a note on its task, for the task or for the human alone. Blocks, as [`store`] does.
pub fn store_note(
    client: &dyn ServiceClient,
    (project, task): (&ProjectId, &TaskId),
    written: Written,
    noting: Noting,
) -> Result<Done, SharedString> {
    store(client, (project, task), written, |text| match noting {
        Noting::Shared(mut point) => {
            point.text = text.to_owned();
            client.new_point(task, &point).map(|p| model::noted(&p))
        }
        Noting::Private { place, .. } => client
            .add_private_point(task, text, place.as_ref())
            .map(|p| model::noted_private(&p)),
    })
}

/// Sends the pictures, then the text that shows them. Blocks: call it off the UI thread. The
/// pictures do not stay behind when the text is refused. They stay when nobody knows whether it
/// was: the text may be there, and show them.
pub fn store<T>(
    client: &dyn ServiceClient,
    (project, task): (&ProjectId, &TaskId),
    written: Written,
    call: impl FnOnce(&str) -> ClientResult<T>,
) -> Result<T, SharedString> {
    let mut text = written.text;
    let mut sent: Vec<String> = Vec::new();
    let clean = |sent: &[String]| {
        for name in sent {
            let _ = client.delete_task_attachment(project, task, name);
        }
    };
    for (name, file) in written.files {
        match description::upload(client, project, task, &name, file) {
            Ok(stored) => {
                text = links::rename_link(&text, &name, &stored);
                sent.push(stored);
            }
            Err(key) => {
                clean(&sent);
                return Err(tr(key));
            }
        }
    }
    call(&text).map_err(|error| {
        if error.is_refusal() {
            clean(&sent);
        }
        error.to_string().into()
    })
}

#[cfg(test)]
mod tests {
    use super::{Incoming, Written, links, store};
    use honeypot_client::mock::MockClient;
    use honeypot_client::{ClientError, TaskAttachmentClient};
    use honeypot_core::{ProjectId, TaskId};

    /// What is left of the picture of a point, once the service answered `error` to its text.
    fn left_after(error: ClientError) -> usize {
        let client = MockClient::new();
        let (project, task) = (ProjectId::from("honeypot"), TaskId::from("t-azure"));
        let count = || client.task_attachments(&project, &task).unwrap().len();
        let before = count();
        let png = Incoming::Bytes {
            media_type: "image/png".into(),
            bytes: vec![0x89, b'P', b'N', b'G'],
        };
        let name = "hp-point-12-capture-1.png".to_owned();
        let written = Written {
            text: links::image_link(&name),
            files: vec![(name, png)],
        };
        let mut sent = 0;
        let stored = store(&client, (&project, &task), written, |_| {
            sent = count() - before;
            Err::<(), _>(error)
        });
        assert!(stored.is_err());
        assert_eq!(sent, 1);
        count() - before
    }

    #[test]
    fn a_picture_leaves_with_a_refused_text_and_stays_with_a_lost_answer() {
        let refused = ClientError::Api {
            code: "invalid".into(),
            message: "Too long.".into(),
        };
        assert_eq!(left_after(refused), 0);
        // The service may have written the text before the answer was lost.
        assert_eq!(left_after(ClientError::Unavailable("cut".into())), 1);
        assert_eq!(left_after(ClientError::BadResponse("cut".into())), 1);
    }

    #[test]
    fn a_new_task_gets_its_pictures_under_the_usual_names() {
        let names = ["hp-point-12-capture-1.png", "hp-point-13-capture-1.png"];
        let text = format!(
            "Menu\n{}\n{}",
            links::image_link(names[0]),
            links::image_link(names[1])
        );
        let file = || Incoming::File("x.png".into());
        let written = Written {
            text,
            files: names.map(|name| (name.to_owned(), file())).to_vec(),
        };
        let (text, files) = written.of_task();
        let new: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(new, ["capture-1.png", "capture-1-2.png"]);
        assert_eq!(links::referenced_files(&text), new);
        assert!(!text.contains("hp-point"));
    }
}
