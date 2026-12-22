use super::*;

#[test]
fn markdown_is_read_as_paragraphs_and_bullets() {
    let lines = markdown_lines("# Title\n\nA paragraph.\n\n- one\n- two\n");
    assert_eq!(
        lines,
        vec![
            MdLine {
                bullet: false,
                text: "Title".into()
            },
            MdLine {
                bullet: false,
                text: "A paragraph.".into()
            },
            MdLine {
                bullet: true,
                text: "one".into()
            },
            MdLine {
                bullet: true,
                text: "two".into()
            },
        ]
    );
}

#[test]
fn the_review_leads_with_what_the_reviewer_asks() {
    use crate::style::BtnKind;
    assert_eq!(
        review_buttons(true),
        [
            (ReviewButton::RequestChanges, BtnKind::Primary),
            (ReviewButton::ApproveAnyway, BtnKind::Secondary)
        ]
    );
    assert_eq!(
        review_buttons(false)[0],
        (ReviewButton::Approve, BtnKind::Primary)
    );
    assert_eq!(
        changes_message(&["Use UTC".into(), "  ".into(), " Add a test ".into()]),
        "- Use UTC\n- Add a test"
    );
}
