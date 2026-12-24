//! Diffs: colors, signs, flattened lines and totals.

use honeypot_client::*;
use honeypot_i18n::{tr, trf};

use crate::palette as theme;

/// `(background, foreground)` tokens of a diff line.
pub fn diff_colors(kind: DiffKind) -> (theme::Color, theme::Color) {
    match kind {
        DiffKind::Added => (theme::DIFF_ADD_BG, theme::DIFF_ADD_FG),
        DiffKind::Removed => (theme::DIFF_DEL_BG, theme::DIFF_DEL_FG),
        DiffKind::Hunk => (theme::SURFACE_MUTED, theme::TEXT_SUBTLE),
        DiffKind::Context => (theme::SURFACE, theme::TEXT),
    }
}

pub fn diff_sign(kind: DiffKind) -> &'static str {
    match kind {
        DiffKind::Added => "+",
        DiffKind::Removed => "−",
        _ => " ",
    }
}

/// All lines of all files, with a header line (`Hunk` kind, file path) before each file.
pub fn flatten_diff(diff: &DiffData) -> Vec<DiffLine> {
    let mut lines = Vec::new();
    for file in &diff.files {
        lines.push(DiffLine {
            kind: DiffKind::Hunk,
            old_no: None,
            new_no: None,
            text: crate::review_places::file_path(file),
        });
        lines.extend(file.lines.iter().cloned());
    }
    lines
}

pub fn diff_totals(diff: &DiffData) -> DiffStats {
    DiffStats {
        files: diff.files.len() as u32,
        added: diff.files.iter().map(|f| f.added).sum(),
        removed: diff.files.iter().map(|f| f.removed).sum(),
    }
}

/// What changed: `9 files · +214 −37`.
pub fn change_text(stats: &DiffStats) -> String {
    if stats.files == 0 {
        return tr("ui.lifecycle.meta.no_change");
    }
    trf(
        "ui.lifecycle.meta.changed",
        &[
            ("files", stats.files.to_string()),
            ("added", stats.added.to_string()),
            ("removed", stats.removed.to_string()),
        ],
    )
    .to_string()
}

#[cfg(test)]
mod tests;
