//! The diff of the demo review.

use super::*;

pub(in crate::mock) fn sample_diff(path: &str, added: u32, removed: u32) -> DiffFile {
    let mut lines = vec![DiffLine {
        kind: DiffKind::Hunk,
        old_no: None,
        new_no: None,
        text: format!("@@ -10,{} +10,{} @@", removed + 6, added + 6),
    }];
    let (mut old, mut new) = (10u32, 10u32);
    let mut push = |kind, text: String, lines: &mut Vec<DiffLine>| {
        let (o, n) = match kind {
            DiffKind::Context => {
                old += 1;
                new += 1;
                (Some(old - 1), Some(new - 1))
            }
            DiffKind::Added => {
                new += 1;
                (None, Some(new - 1))
            }
            _ => {
                old += 1;
                (Some(old - 1), None)
            }
        };
        lines.push(DiffLine {
            kind,
            old_no: o,
            new_no: n,
            text,
        });
    };
    for i in 0..3 {
        push(
            DiffKind::Context,
            format!("    // context line {i}"),
            &mut lines,
        );
    }
    for i in 0..removed {
        push(
            DiffKind::Removed,
            format!("    let old_value_{i} = legacy_call({i});"),
            &mut lines,
        );
    }
    for i in 0..added {
        push(
            DiffKind::Added,
            format!("    let value_{i} = ticket.field(\"System.Field{i}\")?;"),
            &mut lines,
        );
    }
    for i in 3..6 {
        push(
            DiffKind::Context,
            format!("    // context line {i}"),
            &mut lines,
        );
    }
    DiffFile {
        repo: String::new(),
        path: path.into(),
        added,
        removed,
        lines,
    }
}

pub(in crate::mock) fn theme_diff() -> DiffData {
    let l = |kind, old_no, new_no, text: &str| DiffLine {
        kind,
        old_no,
        new_no,
        text: text.into(),
    };
    let tokens = DiffFile {
        repo: String::new(),
        path: "src/theme/tokens.css".into(),
        added: 11,
        removed: 2,
        lines: vec![
            l(DiffKind::Hunk, None, None, "@@ -8,5 +8,14 @@"),
            l(DiffKind::Context, Some(8), Some(8), ":root {"),
            l(DiffKind::Removed, Some(9), None, "  --bg: #ffffff;"),
            l(DiffKind::Removed, Some(10), None, "  --text: #1a1a1a;"),
            l(DiffKind::Added, None, Some(9), "  --bg: var(--surface-0);"),
            l(DiffKind::Added, None, Some(10), "  --text: var(--ink-0);"),
            l(DiffKind::Context, Some(11), Some(11), "  --radius: 8px;"),
            l(DiffKind::Context, Some(12), Some(12), "}"),
            l(DiffKind::Added, None, Some(13), ""),
            l(DiffKind::Added, None, Some(14), "[data-theme=\"dark\"] {"),
            l(DiffKind::Added, None, Some(15), "  --surface-0: #15161a;"),
            l(DiffKind::Added, None, Some(16), "  --ink-0: #ececef;"),
            l(DiffKind::Added, None, Some(17), "  --focus: #8ab4ff;"),
            l(DiffKind::Added, None, Some(18), "}"),
        ],
    };
    let mut files = vec![tokens];
    for (path, add, del) in [
        ("src/theme/dark.css", 40, 0),
        ("src/layout/Sidebar.tsx", 22, 18),
        ("src/layout/Topbar.tsx", 18, 14),
        ("src/pages/Events.tsx", 31, 27),
        ("src/pages/Attendees.tsx", 29, 25),
        ("src/components/Table.tsx", 44, 30),
        ("src/components/Modal.tsx", 16, 9),
        ("src/settings/Theme.tsx", 58, 0),
        ("tests/theme.spec.ts", 72, 0),
    ] {
        files.push(sample_diff(path, add, del));
    }
    DiffData { files }
}

/// What changed in the first file of [`theme_diff`] since the first review.
pub(in crate::mock) fn tokens_since() -> DiffFile {
    let l = |kind, old_no, new_no, text: &str| DiffLine {
        kind,
        old_no,
        new_no,
        text: text.into(),
    };
    DiffFile {
        repo: String::new(),
        path: "src/theme/tokens.css".into(),
        added: 2,
        removed: 1,
        lines: vec![
            l(DiffKind::Hunk, None, None, "@@ -13,5 +13,6 @@"),
            l(DiffKind::Context, Some(13), Some(13), ""),
            l(
                DiffKind::Context,
                Some(14),
                Some(14),
                "[data-theme=\"dark\"] {",
            ),
            l(
                DiffKind::Context,
                Some(15),
                Some(15),
                "  --surface-0: #15161a;",
            ),
            l(DiffKind::Removed, Some(16), None, "  --ink-0: #b9b9c0;"),
            l(DiffKind::Added, None, Some(16), "  --ink-0: #ececef;"),
            l(DiffKind::Added, None, Some(17), "  --focus: #8ab4ff;"),
            l(DiffKind::Context, Some(17), Some(18), "}"),
        ],
    }
}
