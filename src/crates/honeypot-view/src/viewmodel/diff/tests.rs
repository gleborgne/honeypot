use super::*;

#[test]
fn diff_flattening_and_totals() {
    let line = |kind| DiffLine {
        kind,
        old_no: None,
        new_no: None,
        text: "x".into(),
    };
    let diff = DiffData {
        files: vec![
            DiffFile {
                repo: String::new(),
                path: "a.rs".into(),
                added: 2,
                removed: 1,
                lines: vec![
                    line(DiffKind::Added),
                    line(DiffKind::Added),
                    line(DiffKind::Removed),
                ],
            },
            DiffFile {
                repo: String::new(),
                path: "b.rs".into(),
                added: 1,
                removed: 0,
                lines: vec![line(DiffKind::Added)],
            },
        ],
    };
    let flat = flatten_diff(&diff);
    assert_eq!(flat.len(), 6, "4 lines + 2 file headers");
    assert_eq!(flat[0].text, "a.rs");
    assert_eq!(
        diff_totals(&diff),
        DiffStats {
            files: 2,
            added: 3,
            removed: 1
        }
    );
}
