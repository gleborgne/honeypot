//! The pictures of the documents of a task, in their text. One alone on its line shows whole, and
//! large when clicked; one among words stays there.

use std::sync::{Arc, LazyLock};

use gpui_kit::component::text::{
    MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView, markdown_ast as ast,
};
use gpui_kit::*;
use honeypot_client::AttachmentSource;
use honeypot_core::TaskId;
use honeypot_core::pictures::{kept_file, media_type};

use crate::components::{focusable, muted, with_tooltip};
use crate::i18n::{tr, trf};
use crate::images::{Thumb, Thumbs};
use crate::markdown::{TALLEST, enlarge};
use crate::theme::{self, c};

/// Where the pictures of the documents of one task are read.
#[derive(Clone)]
pub struct DocumentPictures {
    thumbs: Arc<Thumbs>,
    source: AttachmentSource,
}

impl DocumentPictures {
    pub fn new(thumbs: &Thumbs, task: &TaskId) -> Self {
        Self {
            thumbs: Arc::new(thumbs.shared()),
            source: AttachmentSource::Documents(task.clone()),
        }
    }

    fn get(&self, file: &str) -> Thumb {
        self.thumbs.get(&self.source, file, media_type(file))
    }

    /// The picture of an address, once fetched. `None`: not one of the documents.
    pub fn image(&self, address: &str) -> Option<Option<Arc<Image>>> {
        kept_file(address).map(|file| match self.get(file) {
            Thumb::Ready(image) => Some(image),
            Thumb::Loading | Thumb::Failed => None,
        })
    }

    /// The same, for a text that needs something to draw meanwhile.
    pub fn image_source(&self, address: &str) -> Option<ImageSource> {
        static NOTHING: LazyLock<Arc<Image>> = LazyLock::new(|| {
            let empty = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#;
            Arc::new(Image::from_bytes(ImageFormat::Svg, empty.to_vec()))
        });
        let image = self.image(address)?;
        Some(image.unwrap_or_else(|| Arc::clone(&NOTHING)).into())
    }

    /// Shows them in `view`.
    pub fn dress(&self, view: TextView) -> TextView {
        view.plugin(Alone(self.clone()))
    }
}

/// A picture that is the whole paragraph.
struct Alone(DocumentPictures);

struct Picture {
    file: String,
    words: String,
}

const NODE: &str = "document-picture";

impl MarkdownPlugin for Alone {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        NODE
    }

    fn parse(&self, node: &ast::Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let ast::Node::Paragraph(paragraph) = node else {
            return None;
        };
        let [ast::Node::Image(image)] = paragraph.children.as_slice() else {
            return None;
        };
        let picture = Picture {
            file: kept_file(&image.url)?.to_owned(),
            words: image.alt.clone(),
        };
        Some(
            MarkdownNode::new(NODE, picture)
                .text(image.alt.clone())
                .markdown(cx.node_source(node)?.to_owned()),
        )
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, _: &mut App) -> impl IntoElement {
        let block = div().w_full().min_w_0().py_2().flex().flex_col().gap_1();
        let Some(Picture { file, words }) = node.data::<Picture>() else {
            return block;
        };
        match self.0.get(file) {
            Thumb::Ready(image) => block.child(framed(file, words, image)),
            Thumb::Loading => block.child(muted(tr("ui.markdown.picture_loading"))),
            Thumb::Failed => block.child(muted(trf(
                "ui.markdown.no_picture",
                &[("name", words.clone())],
            ))),
        }
    }
}

fn framed(file: &str, words: &str, image: Arc<Image>) -> AnyElement {
    let large = Arc::clone(&image);
    let tip = tr("ui.markdown.enlarge_picture");
    let label = if words.is_empty() {
        tip.to_string()
    } else {
        words.to_owned()
    };
    let frame = focusable(
        div()
            .id(SharedString::from(format!("picture-{file}")))
            .max_w_full()
            .border_1()
            .border_color(c(theme::BORDER))
            .rounded(theme::radius_small())
            .overflow_hidden()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label)
            .on_click(move |_, window, cx| enlarge(Arc::clone(&large), window, cx)),
    );
    let picture = img(image)
        .max_w_full()
        .max_h(px(TALLEST))
        .rounded(theme::radius_small())
        .object_fit(ObjectFit::Contain);
    div()
        .flex()
        .child(with_tooltip(frame.child(picture), tip))
        .into_any_element()
}
