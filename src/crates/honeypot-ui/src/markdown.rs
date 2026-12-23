//! Markdown as the app shows it everywhere: gpui-kit's text view, and Mermaid diagrams drawn as
//! pictures. A click on a diagram shows it large.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use gpui_kit::component::text::{
    FrontmatterPlugin, MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
    TextView, markdown_ast as ast,
};
use gpui_kit::*;

use crate::components::{focusable, mono_block, muted, with_tooltip};
use crate::i18n::{tr, trf};
use crate::theme::{self, c};

/// Tallest diagram in a page; a click shows it whole.
const TALLEST: f32 = 560.;
/// Diagrams kept drawn. A text being written leaves one behind at each change.
const KEPT: usize = 200;

/// A Markdown text, its Mermaid diagrams drawn.
pub fn markdown(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    TextView::markdown(id, text).plugin(Mermaid)
}

/// The text of a Markdown file: the YAML header it may start with shows as a list.
pub fn markdown_file(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    TextView::markdown(id, text)
        .markdown_extensions(MarkdownExtensions::default().frontmatter())
        .plugin(FrontmatterPlugin)
        .plugin(Mermaid)
}

/// Shows a picture over the window.
struct Enlarge(Show);

type Show = Rc<dyn Fn(Arc<Image>, &mut App)>;

impl Global for Enlarge {}

/// What a click on a diagram does.
pub fn on_enlarge(cx: &mut App, show: impl Fn(Arc<Image>, &mut App) + 'static) {
    cx.set_global(Enlarge(Rc::new(show)));
}

/// Shows a picture large, over the window.
pub fn enlarge(image: Arc<Image>, cx: &mut App) {
    let show = cx.try_global::<Enlarge>().map(|e| Rc::clone(&e.0));
    if let Some(show) = show {
        show(image, cx);
    }
}

#[derive(Clone)]
enum Drawing {
    Pending,
    Ready {
        image: Arc<Image>,
        width: f32,
        height: f32,
    },
    Failed(String),
}

/// The diagrams drawn so far, by source.
#[derive(Default)]
struct Drawings {
    slots: HashMap<String, (Drawing, u64)>,
    /// Counts the reads: the diagram not read for the longest time goes first.
    clock: u64,
}

impl Drawings {
    fn get(&mut self, source: &str) -> Option<Drawing> {
        self.clock += 1;
        let (drawing, read) = self.slots.get_mut(source)?;
        *read = self.clock;
        Some(drawing.clone())
    }

    fn put(&mut self, source: &str, drawing: Drawing) {
        self.clock += 1;
        if self.slots.len() >= KEPT && !self.slots.contains_key(source) {
            let oldest = self.slots.iter().min_by_key(|(_, (_, read))| *read);
            if let Some(oldest) = oldest.map(|(source, _)| source.clone()) {
                self.slots.remove(&oldest);
            }
        }
        self.slots.insert(source.to_owned(), (drawing, self.clock));
    }
}

fn drawings() -> MutexGuard<'static, Drawings> {
    static DRAWINGS: LazyLock<Mutex<Drawings>> = LazyLock::new(Mutex::default);
    DRAWINGS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The drawing of a diagram; the first time, starts it off the UI thread.
fn drawing(source: &str, cx: &mut App) -> Drawing {
    let known = drawings().get(source);
    if let Some(drawing) = known {
        return drawing;
    }
    drawings().put(source, Drawing::Pending);
    let text = source.to_owned();
    let work = cx.background_executor().spawn(async move {
        let drawing = match honeypot_mermaid::draw(&text) {
            Ok(picture) => Drawing::Ready {
                image: Arc::new(Image::from_bytes(ImageFormat::Png, picture.png)),
                width: picture.width,
                height: picture.height,
            },
            Err(why) => Drawing::Failed(why),
        };
        drawings().put(&text, drawing);
    });
    cx.spawn(async move |cx| {
        work.await;
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
    Drawing::Pending
}

/// The code of a diagram, in the parsed text.
struct Diagram(String);

/// Draws the ```mermaid blocks.
struct Mermaid;

const NODE: &str = "mermaid";

impl MarkdownPlugin for Mermaid {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        NODE
    }

    fn parse(&self, node: &ast::Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let ast::Node::Code(code) = node else {
            return None;
        };
        let source = cx.node_source(node)?;
        if !is_diagram(code.lang.as_deref(), source) {
            return None;
        }
        Some(
            MarkdownNode::new(NODE, Diagram(code.value.clone()))
                .text(code.value.clone())
                .markdown(source.to_owned()),
        )
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let source = node.data::<Diagram>().map_or("", |d| d.0.as_str());
        let block = div().w_full().min_w_0().py_2();
        match drawing(source, cx) {
            Drawing::Pending => block.child(muted(tr("ui.markdown.drawing"))),
            Drawing::Ready {
                image,
                width,
                height,
            } => block.child(picture(source, image, width, height)),
            Drawing::Failed(why) => block
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .text_size(px(theme::TEXT_SECONDARY))
                        .text_color(c(theme::DANGER))
                        .child(trf("ui.markdown.not_drawn", &[("why", why)])),
                )
                .child(mono_block(source.to_owned())),
        }
    }
}

/// A Mermaid block closed by its fence: while an agent writes, half a diagram stays code.
fn is_diagram(lang: Option<&str>, source: &str) -> bool {
    let last = source.trim_end().rsplit_once('\n').map(|(_, last)| last);
    lang.is_some_and(|lang| lang.eq_ignore_ascii_case("mermaid"))
        && last.is_some_and(|last| last.ends_with("```") || last.ends_with("~~~"))
}

/// The size of a diagram in a page: its own, or less to stay under [`TALLEST`].
fn shown_size(width: f32, height: f32) -> (f32, f32) {
    let scale = (TALLEST / height.max(1.)).min(1.);
    (width * scale, height * scale)
}

fn picture(source: &str, image: Arc<Image>, width: f32, height: f32) -> Stateful<Div> {
    let (width, height) = shown_size(width, height);
    let large = Arc::clone(&image);
    let tip = tr("ui.markdown.enlarge");
    let frame = focusable(
        div()
            .id(SharedString::from(format!("diagram-{source}")))
            .w(px(width))
            .max_w_full()
            .aspect_ratio(width / height.max(1.))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(tip.clone())
            .on_click(move |_, _, cx| enlarge(Arc::clone(&large), cx)),
    );
    // The picture is out of the flow: its own pixels would make the frame taller.
    let picture = img(image).absolute().inset_0().size_full();
    with_tooltip(frame.relative().child(picture), tip)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring GPUI's own `test` macro over `#[test]`.
    use super::{Drawing, Drawings, KEPT, is_diagram, shown_size};

    #[test]
    fn only_a_closed_mermaid_block_is_a_diagram() {
        assert!(is_diagram(Some("mermaid"), "```mermaid\npie\n```"));
        assert!(is_diagram(Some("Mermaid"), "~~~Mermaid\npie\n~~~\n"));
        assert!(!is_diagram(Some("mermaid"), "```mermaid\nflowchart LR"));
        assert!(!is_diagram(Some("mermaid"), "```mermaid"));
        assert!(!is_diagram(Some("rust"), "```rust\nfn a() {}\n```"));
        assert!(!is_diagram(None, "```\npie\n```"));
    }

    #[test]
    fn a_tall_diagram_shrinks_and_a_small_one_keeps_its_size() {
        assert_eq!(shown_size(300., 200.), (300., 200.));
        assert_eq!(shown_size(400., 1120.), (200., 560.));
    }

    #[test]
    fn the_diagram_not_seen_for_the_longest_time_is_forgotten_first() {
        let mut all = Drawings::default();
        for n in 0..KEPT {
            all.put(&n.to_string(), Drawing::Failed(String::new()));
        }
        assert!(all.get("0").is_some());
        all.put("new", Drawing::Pending);
        assert_eq!(all.slots.len(), KEPT);
        assert!(all.get("0").is_some() && all.get("1").is_none());
    }
}
