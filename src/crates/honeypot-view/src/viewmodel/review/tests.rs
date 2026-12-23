use super::*;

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
