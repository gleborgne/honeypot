//! The ```diff blocks of a Markdown text: a line added is green, a line removed is red.

use gpui_kit::component::text::{
    MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast as ast,
};
use gpui_kit::*;

use crate::components::mono_block;
use crate::theme::{self, c};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    Added,
    Removed,
    /// Where the change is: `@@ -1,3 +1,4 @@`, `--- a/menu.rs`.
    Place,
    Same,
}

fn kind_of(line: &str) -> Line {
    let place = ["@@", "diff ", "index ", "+++ ", "--- "];
    if place.iter().any(|start| line.starts_with(start)) {
        Line::Place
    } else if line.starts_with('+') {
        Line::Added
    } else if line.starts_with('-') {
        Line::Removed
    } else {
        Line::Same
    }
}

pub(crate) struct Changes;

const NODE: &str = "diff";

impl MarkdownPlugin for Changes {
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
        let lang = code.lang.as_deref()?;
        lang.eq_ignore_ascii_case("diff").then_some(())?;
        Some(
            MarkdownNode::new(NODE, ())
                .text(code.value.clone())
                .markdown(cx.node_source(node)?.to_owned()),
        )
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, _: &mut App) -> impl IntoElement {
        let lines = node.as_text().split('\n').map(|line| {
            let row = div().px_3().min_w_0();
            let row = match kind_of(line) {
                Line::Added => row.bg(c(theme::DIFF_ADD_BG)),
                Line::Removed => row.bg(c(theme::DIFF_DEL_BG)),
                Line::Place => row.text_color(c(theme::TEXT_SUBTLE)),
                Line::Same => row,
            };
            // An empty line keeps its height.
            let text = if line.is_empty() { " " } else { line };
            row.child(SharedString::from(text.to_owned()))
        });
        let lines: Vec<Div> = lines.collect();
        mono_block(div().flex().flex_col().children(lines))
            .px_0()
            .w_full()
            .min_w_0()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring GPUI's own `test` macro over `#[test]`.
    use super::{Line, kind_of};

    #[test]
    fn the_first_letter_says_what_a_line_is() {
        assert_eq!(kind_of("+    <RunButton />"), Line::Added);
        assert_eq!(kind_of("-└── transport.ts"), Line::Removed);
        assert_eq!(kind_of("+++ b/menu.rs"), Line::Place);
        assert_eq!(kind_of("@@ -1,3 +1,4 @@"), Line::Place);
        assert_eq!(kind_of(" src/"), Line::Same);
        assert_eq!(kind_of(""), Line::Same);
    }
}
