//! The Markdown editor of the app: formatting buttons, lists that go on by themselves, and the
//! pictures of the text drawn right under their link while it is written.
//!
//! The pictures stand on blank rows the editor keeps under a line ([`SpacerProvider`]); a layer
//! over the editor paints them there, once the editor has said where its lines are.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

#[cfg(windows)]
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::input::{Editor, EditorState, Enter, Spacer, SpacerProvider};
use gpui_kit::*;
use honeypot_client::description::{ATTACHMENTS_DIR, line_insertion};
use honeypot_view::markdown_edit::{self as edit, Edit, Format};

use crate::components::*;
use crate::i18n::{tr, trf};
use crate::markdown::{enlarge, markdown};
use crate::theme::{self, c};

mod colours;

/// Height of a row of text.
const ROW: f32 = 24.;
/// Space of the editor above and under its text, together.
const PADDING: f32 = 20.;
/// Largest picture in the text; a click shows it whole.
const WIDEST: f32 = 520.;
const TALLEST: f32 = 240.;
/// Space the editor leaves before its text, inside its text area.
const BEFORE_TEXT: f32 = 6.;
/// Space around a picture, above and under it together.
const AROUND: f32 = 16.;
/// The editor grows with its text up to this part of the window, then scrolls.
const TALLEST_EDITOR: f32 = 0.62;

const KEY_CONTEXT: &str = "MarkdownBox";

actions!(markdown_box, [Bold, Italic]);

/// Ctrl+B and Ctrl+I (Cmd on macOS).
pub fn key_bindings() -> Vec<KeyBinding> {
    let (bold, italic) = if cfg!(target_os = "macos") {
        ("cmd-b", "cmd-i")
    } else {
        ("ctrl-b", "ctrl-i")
    };
    vec![
        KeyBinding::new(bold, Bold, Some(KEY_CONTEXT)),
        KeyBinding::new(italic, Italic, Some(KEY_CONTEXT)),
    ]
}

/// The pictures to draw, by file name.
pub type Pictures = HashMap<String, Arc<Image>>;

/// Told of each paste, see [`BoxView::on_paste`].
pub type OnPaste = Rc<dyn Fn(&ClipboardItem, &mut Window, &mut App) -> bool>;

/// A picture where it was last painted.
#[derive(Clone)]
struct Placed {
    bounds: Bounds<Pixels>,
    image: Arc<Image>,
}

impl PartialEq for Placed {
    fn eq(&self, other: &Self) -> bool {
        self.bounds == other.bounds && self.image.id() == other.image.id()
    }
}

/// What the editor, its blank rows and the layer of pictures tell each other.
#[derive(Default)]
struct Shared {
    /// Size of each picture on screen, by file.
    sizes: RefCell<HashMap<String, Size<Pixels>>>,
    placed: RefCell<Vec<Placed>>,
    /// Rows of the editor, blank ones included.
    rows: Cell<usize>,
    /// The text is shown as a page.
    preview: Cell<bool>,
}

/// Blank rows under each line that shows a picture.
struct Room {
    editor: WeakEntity<EditorState>,
    shared: Rc<Shared>,
}

impl SpacerProvider for Room {
    fn spacers(&self, lines: Range<usize>, cx: &App) -> Vec<Spacer> {
        let Some(editor) = self.editor.upgrade() else {
            return Vec::new();
        };
        let sizes = self.shared.sizes.borrow();
        if sizes.is_empty() {
            return Vec::new();
        }
        edit::pictures(&editor.read(cx).value())
            .into_iter()
            .filter(|(line, _)| lines.contains(line))
            .filter_map(|(line, file)| {
                let height = f32::from(sizes.get(&file)?.height);
                Some(Spacer::below(line, rows_for(height)))
            })
            .collect()
    }
}

fn rows_for(height: f32) -> usize {
    ((height + AROUND) / ROW).ceil() as usize
}

/// The size of a picture in the text: its own, or less to stay in [`WIDEST`] x [`TALLEST`].
fn shown_size(width: f32, height: f32) -> (f32, f32) {
    let scale = (WIDEST / width.max(1.))
        .min(TALLEST / height.max(1.))
        .min(1.);
    (width * scale, height * scale)
}

/// How one screen shows the editor.
pub struct BoxView {
    /// Starts the ids of the buttons; one per editor on screen.
    pub id: &'static str,
    pub label: SharedString,
    /// The pictures of the text, by file name.
    pub pictures: Pictures,
    /// Takes the pasted files and answers `true`; `false` leaves a paste of text alone.
    pub on_paste: OnPaste,
    /// Buttons of the screen, after the formatting ones.
    pub tools: Vec<AnyElement>,
    /// The button to dictate, apart from the tools, at the right of the bar.
    pub voice: AnyElement,
    /// The bar has a "page as read" button.
    pub toggle: bool,
    /// A border around the bar and the text.
    pub framed: bool,
    /// Fewest rows shown.
    pub rows: usize,
    /// Height the text stops growing at; `None`: a part of the window.
    pub tallest: Option<f32>,
    /// A click on a picture of the text shows it whole.
    pub enlarges: bool,
    /// The text is on its way: it stays as it is.
    pub busy: bool,
}

/// A Markdown text being written.
#[derive(Clone)]
pub struct MarkdownBox {
    editor: Entity<EditorState>,
    shared: Rc<Shared>,
}

impl MarkdownBox {
    pub fn new(placeholder: SharedString, window: &mut Window, cx: &mut App) -> Self {
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .language("markdown")
                .line_number(false)
                .folding(false)
                .indent_guides(false)
                .auto_close(false)
                .soft_wrap(true)
                .active_line_only_when_focused(true)
                .placeholder(placeholder);
            editor
                .set_highlighter_factory(Rc::new(|_| Some(Box::<colours::Colours>::default())), cx);
            editor
        });
        let shared = Rc::new(Shared::default());
        let room = Rc::new(Room {
            editor: editor.downgrade(),
            shared: Rc::clone(&shared),
        });
        editor.update(cx, |e, cx| e.set_spacer_provider(Some(room), cx));
        #[cfg(windows)]
        window
            .subscribe(&editor, cx, |editor, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change)
                    && editor.read(cx).focus_handle(cx).is_focused(window)
                {
                    request_paint(window);
                }
            })
            .detach();
        Self { editor, shared }
    }

    /// The editor itself, to follow what is typed.
    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    pub fn value(&self, cx: &App) -> String {
        self.editor.read(cx).text().to_string()
    }

    pub fn set_placeholder(&self, words: SharedString, window: &mut Window, cx: &mut App) {
        self.editor
            .update(cx, |e, cx| e.set_placeholder(words, window, cx));
    }

    /// Puts another text in, as if it had been there from the start.
    pub fn set_value(&self, text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        self.shared.preview.set(false);
        self.editor
            .update(cx, |e, cx| e.set_value(text.into(), window, cx));
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.editor.update(cx, |e, cx| e.focus(window, cx));
    }

    /// Adds `line` on a line of its own at the cursor, which goes to the line after it.
    pub fn insert_line(&self, line: &str, window: &mut Window, cx: &mut App) {
        self.shared.preview.set(false);
        self.editor.update(cx, |e, cx| {
            let text = e.value().to_string();
            let at = e.cursor();
            let insert = line_insertion(&text, at, line);
            let after = usize::from(!insert.ends_with('\n'));
            let end = at + insert.len() + after;
            change(
                e,
                Edit {
                    range: at..at,
                    text: insert,
                    select: end..end,
                },
                window,
                cx,
            );
        });
    }

    /// Changes the text from the outside (a link that moves or goes); the cursor stays.
    pub fn rewrite(&self, new: impl FnOnce(&str) -> String, window: &mut Window, cx: &mut App) {
        self.editor.update(cx, |e, cx| {
            let text = e.value().to_string();
            if let Some(edit) = edit::difference(&text, &new(&text), e.cursor()) {
                change(e, edit, window, cx);
            }
        });
    }

    fn format(&self, format: Format, window: &mut Window, cx: &mut App) {
        self.editor.update(cx, |e, cx| {
            let edit = edit::apply(&e.value(), &e.selected_range(), format);
            change(e, edit, window, cx);
            e.focus(window, cx);
        });
    }

    /// The bar, then the text being written or the page it gives.
    pub fn view(&self, view: BoxView, window: &mut Window, cx: &mut App) -> Div {
        let preview = view.toggle && self.shared.preview.get();
        let how = Writing::of(&view);
        let bar = self.bar(view.id, view.tools, view.voice, view.toggle, preview);
        let body = if preview {
            let text = self.value(cx);
            div()
                .min_h(px(view.rows as f32 * ROW + PADDING))
                .p_3()
                .child(page(view.id, &text, view.pictures, None))
                .into_any_element()
        } else {
            self.writing(how, view.pictures, view.on_paste, window, cx)
        };
        let this = self.clone();
        let italic = self.clone();
        let root = div()
            .key_context(KEY_CONTEXT)
            .on_action(move |_: &Bold, window, cx| this.format(Format::Bold, window, cx))
            .on_action(move |_: &Italic, window, cx| italic.format(Format::Italic, window, cx))
            .flex()
            .flex_col()
            .w_full()
            .min_w_0();
        if view.framed {
            root.border_1()
                .border_color(c(theme::BORDER_STRONG))
                .rounded(theme::radius_small())
                .bg(c(theme::SURFACE))
                .child(bar.px_2().py_1())
                .child(div().h(px(1.)).bg(c(theme::BORDER)))
                .child(body)
        } else {
            root.gap_1p5().child(bar).child(body)
        }
    }

    fn bar(
        &self,
        id: &'static str,
        tools: Vec<AnyElement>,
        voice: AnyElement,
        toggle: bool,
        preview: bool,
    ) -> Div {
        let groups: [&[(Format, AppIcon, &str, &str)]; 3] = [
            &[
                (Format::Heading, AppIcon::FormatHeading, "heading", ""),
                (Format::Bold, AppIcon::FormatBold, "bold", "B"),
                (Format::Italic, AppIcon::FormatItalic, "italic", "I"),
            ],
            &[
                (Format::Bullets, AppIcon::FormatBullets, "bullets", ""),
                (Format::Numbers, AppIcon::FormatNumbers, "numbers", ""),
                (Format::Tasks, AppIcon::FormatTasks, "tasks", ""),
            ],
            &[
                (Format::Quote, AppIcon::FormatQuote, "quote", ""),
                (Format::Code, AppIcon::FormatCode, "code", ""),
                (Format::Link, AppIcon::FormatLink, "link", ""),
            ],
        ];
        let mut bar = div().flex().flex_wrap().items_center().gap_0p5();
        if !preview {
            for (ix, group) in groups.into_iter().enumerate() {
                if ix > 0 {
                    bar = bar.child(separator());
                }
                for &(format, icon, name, key) in group {
                    let label = tr(&format!("ui.editor.{name}"));
                    let mut lines = vec![label];
                    if !key.is_empty() {
                        lines.push(trf("ui.header.shortcut", &[("key", key.to_owned())]));
                    }
                    let this = self.clone();
                    bar = bar.child(
                        icon_button_lines(
                            SharedString::from(format!("{id}-{name}")),
                            icon,
                            lines,
                            IconBtnKind::Ghost,
                        )
                        .on_click(move |_, window, cx| this.format(format, window, cx)),
                    );
                }
            }
            if !tools.is_empty() {
                bar = bar.child(separator()).children(tools);
            }
        }
        bar = bar.child(div().flex_1());
        // A page as read has no cursor to write at.
        if !preview {
            bar = bar.child(voice);
        }
        if toggle {
            let (icon, name) = if preview {
                (AppIcon::Edit, "write")
            } else {
                (AppIcon::Preview, "preview")
            };
            let this = self.clone();
            bar = bar.child(
                icon_button(
                    SharedString::from(format!("{id}-{name}")),
                    icon,
                    tr(&format!("ui.editor.{name}")),
                    IconBtnKind::Ghost,
                )
                .on_click(move |_, window, cx| {
                    this.shared.preview.set(!preview);
                    this.editor.update(cx, |_, cx| cx.notify());
                    window.refresh();
                    if preview {
                        this.focus(window, cx);
                    }
                }),
            );
        }
        bar
    }

    /// The text being written, its pictures under their links.
    fn writing(
        &self,
        how: Writing,
        pictures: Pictures,
        on_paste: OnPaste,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let drawn = self.measure(&pictures, window, cx);
        let window_height = f32::from(window.viewport_size().height);
        let most = how.tallest.unwrap_or(window_height * TALLEST_EDITOR);
        let height = editor_height(self.shared.rows.get(), how.rows, most);
        let editor = Editor::new(&self.editor)
            .appearance(false)
            .disabled(how.busy)
            .aria_label(how.label)
            .font_family(theme::sans())
            .text_size(theme::text_lead())
            .line_height(px(ROW))
            .h(px(height))
            .on_paste(move |item, window, cx| on_paste(item, window, cx));
        let this = self.clone();
        div()
            .relative()
            .w_full()
            .capture_action(move |enter: &Enter, window, cx| {
                if !enter.secondary && !enter.shift && this.go_on(window, cx) {
                    cx.stop_propagation();
                }
            })
            .child(editor)
            .child(self.layer(drawn, how.enlarges, how.rows, most))
            .into_any_element()
    }

    /// Enter in a list or a quote. `false`: Enter does what it always does.
    fn go_on(&self, window: &mut Window, cx: &mut App) -> bool {
        self.editor.update(cx, |e, cx| {
            // The search field of the editor has its own Enter.
            if !e.focus_handle(cx).is_focused(window) || !e.selected_range().is_empty() {
                return false;
            }
            let Some(edit) = edit::next_line(&e.value(), e.cursor()) else {
                return false;
            };
            change(e, edit, window, cx);
            true
        })
    }

    /// Decodes the pictures of the text and keeps their sizes for the blank rows.
    fn measure(
        &self,
        pictures: &Pictures,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<(usize, Drawn)> {
        if pictures.is_empty() && self.shared.sizes.borrow().is_empty() {
            return Vec::new();
        }
        let ratio = window.scale_factor().max(1.);
        let mut sizes = HashMap::new();
        let mut drawn = Vec::new();
        for (line, file) in edit::pictures(&self.editor.read(cx).value()) {
            let Some(image) = pictures.get(&file) else {
                continue;
            };
            let Some(render) = Arc::clone(image).use_render_image(window, cx) else {
                continue;
            };
            let own = render.size(0);
            let (width, height) = shown_size(
                i32::from(own.width) as f32 / ratio,
                i32::from(own.height) as f32 / ratio,
            );
            let size = size(px(width), px(height));
            sizes.insert(file, size);
            drawn.push((
                line,
                Drawn {
                    image: Arc::clone(image),
                    render,
                    size,
                },
            ));
        }
        if *self.shared.sizes.borrow() != sizes {
            self.shared.sizes.replace(sizes);
            self.editor.update(cx, |e, cx| e.refresh_spacers(cx));
        }
        drawn
    }

    /// Paints the pictures over the blank rows of the editor, painted just before.
    fn layer(
        &self,
        drawn: Vec<(usize, Drawn)>,
        enlarges: bool,
        least: usize,
        most: f32,
    ) -> impl IntoElement {
        let shared = Rc::clone(&self.shared);
        let editor = self.editor.clone();
        canvas(
            {
                let shared = Rc::clone(&shared);
                // Where they were at the last frame: a move draws another one.
                move |_, window, _| {
                    if !enlarges {
                        return Vec::new();
                    }
                    shared
                        .placed
                        .borrow()
                        .iter()
                        .map(|p| {
                            let hitbox = window.insert_hitbox(p.bounds, HitboxBehavior::Normal);
                            (hitbox, Arc::clone(&p.image))
                        })
                        .collect::<Vec<_>>()
                }
            },
            move |_, hitboxes, window, cx| {
                for (hitbox, image) in hitboxes {
                    window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble
                            && event.button == MouseButton::Left
                            && hitbox.is_hovered(window)
                        {
                            cx.stop_propagation();
                            enlarge(Arc::clone(&image), window, cx);
                        }
                    });
                }
                let placed = paint(&editor, drawn, window, cx);
                let rows = editor.read(cx).display_map().display_row_count();
                let old = shared.rows.replace(rows);
                if editor_height(rows, least, most) != editor_height(old, least, most)
                    || *shared.placed.borrow() != placed
                {
                    shared.placed.replace(placed);
                    let editor = editor.downgrade();
                    window.defer(cx, move |_, cx| {
                        let _ = editor.update(cx, |_, cx| cx.notify());
                    });
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

/// GPUI 0.3.15 on Windows normally waits for the next display tick to invalidate
/// the window. Queue the same WM_PAINT on input. Windows coalesces pending paints
/// and GPUI still decides whether to draw, including its power-saving limits.
#[cfg(windows)]
fn request_paint(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Gdi::InvalidateRect;

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    if let RawWindowHandle::Win32(win) = handle.as_raw() {
        // SAFETY: the live window owns this HWND. A null rect marks its client
        // area dirty without erasing it or synchronously entering the renderer.
        unsafe { InvalidateRect(win.hwnd.get() as _, std::ptr::null(), 0) };
    }
}

fn editor_height(rows: usize, least: usize, most: f32) -> f32 {
    let minimum = least as f32 * ROW + PADDING;
    (rows as f32 * ROW + PADDING).min(most).max(minimum)
}

/// How the text being written is shown.
struct Writing {
    label: SharedString,
    rows: usize,
    tallest: Option<f32>,
    enlarges: bool,
    busy: bool,
}

impl Writing {
    fn of(view: &BoxView) -> Self {
        Self {
            label: view.label.clone(),
            rows: view.rows,
            tallest: view.tallest,
            enlarges: view.enlarges,
            busy: view.busy,
        }
    }
}

/// A picture ready to paint.
struct Drawn {
    image: Arc<Image>,
    render: Arc<RenderImage>,
    size: Size<Pixels>,
}

/// Paints each picture under its line; the part of each that shows.
fn paint(
    editor: &Entity<EditorState>,
    drawn: Vec<(usize, Drawn)>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<Placed> {
    let editor = editor.read(cx);
    let view = editor.input_bounds();
    let Some(text) = editor.text_bounds() else {
        return Vec::new();
    };
    let lines: Vec<_> = drawn
        .into_iter()
        .filter_map(|(line, d)| Some((editor.row_bounds(line)?, d)))
        .collect();
    let mut placed = Vec::new();
    let radius = theme::radius_small();
    window.with_content_mask(Some(ContentMask { bounds: view }), |window| {
        for (line, d) in lines {
            // A narrow window: smaller, the room stays.
            let left = text.origin.x + px(BEFORE_TEXT);
            let room = view.right() - left - px(8.);
            let scale = (room / d.size.width).clamp(0., 1.);
            let bounds = Bounds::new(
                point(left, line.bottom() + px(AROUND / 2.)),
                size(d.size.width * scale, d.size.height * scale),
            );
            let shown = bounds.intersect(&view);
            if shown.size.width <= px(0.) || shown.size.height <= px(0.) {
                continue;
            }
            let corners = Corners::all(radius);
            let _ = window.paint_image(bounds, bounds, corners, d.render, 0, false);
            window.paint_quad(quad(
                bounds,
                corners,
                transparent_black(),
                px(1.),
                c(theme::BORDER),
                BorderStyle::Solid,
            ));
            placed.push(Placed {
                bounds: shown,
                image: d.image,
            });
        }
    });
    placed
}

fn change(e: &mut EditorState, edit: Edit, window: &mut Window, cx: &mut Context<EditorState>) {
    e.set_selected_range(edit.range, cx);
    e.replace(edit.text, window, cx);
    e.set_selected_range(edit.select, cx);
}

fn separator() -> Div {
    div()
        .flex_none()
        .w(px(1.))
        .h(px(18.))
        .mx_1()
        .bg(c(theme::BORDER))
}

/// A Markdown text as it reads, with the pictures of the task. `missing` stands for a picture
/// not there yet.
pub fn page(id: &str, text: &str, pictures: Pictures, missing: Option<Arc<Image>>) -> AnyElement {
    let text = edit::pictures_apart(text);
    markdown(SharedString::from(format!("{id}-page")), text)
        .selectable(true)
        .image_source(move |uri: &SharedUri| {
            let path = uri.as_ref();
            let file = path
                .strip_prefix("./")
                .unwrap_or(path)
                .strip_prefix(ATTACHMENTS_DIR);
            match (file.and_then(|f| pictures.get(f)), &missing) {
                (Some(image), _) => ImageSource::from(Arc::clone(image)),
                (None, Some(missing)) if file.is_some() => ImageSource::from(Arc::clone(missing)),
                _ => ImageSource::from(uri.clone()),
            }
        })
        .text_size(theme::text_body())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring GPUI's own `test` macro over `#[test]`.
    use super::{rows_for, shown_size};
    use gpui_kit::TestAppContext;

    #[test]
    fn wrapping_only_needs_another_frame_when_the_editor_grows() {
        let height = |rows| super::editor_height(rows, 4, 240.);
        assert_eq!(height(1), height(4));
        assert!(height(5) > height(4));
        assert_eq!(height(450), height(451));
        assert_eq!(height(450), 240.);
        assert_eq!(super::editor_height(1, 4, 20.), height(4));
    }

    #[gpui_kit::test]
    fn typing_never_uses_the_kits_synchronous_markdown_parser(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let page = super::MarkdownBox::new("".into(), window, cx);
            page.editor().update(cx, |editor, cx| {
                // This is where the kit installs its default when rendering an editor.
                editor
                    .ensure_highlighter_factory(std::rc::Rc::new(|_| panic!("synchronous parser")));
                editor.replace("**é**", window, cx);
            });
            assert_eq!(page.value(cx), "**é**");
        });
    }

    #[test]
    fn a_large_screenshot_shrinks_and_a_small_one_keeps_its_size() {
        assert_eq!(shown_size(300., 100.), (300., 100.));
        assert_eq!(shown_size(1040., 200.), (520., 100.));
        assert_eq!(shown_size(960., 480.), (480., 240.));
    }

    #[test]
    fn the_blank_rows_hold_the_picture() {
        assert_eq!(rows_for(8.), 1);
        assert_eq!(rows_for(9.), 2);
        assert_eq!(rows_for(240.), 11);
    }
}
