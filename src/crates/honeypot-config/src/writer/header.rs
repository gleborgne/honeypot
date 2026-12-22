//! The published schemas and the header line that points a file to its schema.

use std::path::Path;

use super::{FileKind, SCHEMA_HEADER, SCHEMAS_DIR, WriteError, read_text, write_atomic};

/// Writes the published JSON schemas to `<root>/schemas/` when they are missing or out of date,
/// so the header of the files the app creates points to something.
pub fn ensure_schemas(root: &Path) -> Result<(), WriteError> {
    let dir = root.join(SCHEMAS_DIR);
    for (name, schema) in crate::schema::all() {
        let path = dir.join(name);
        let text = crate::schema::render(&schema);
        if read_text(&path)?.is_none_or(|f| f.text != text) {
            write_atomic(&path, &text)?;
        }
    }
    Ok(())
}

/// The header line for a new file at `path`: a relative link to `<root>/schemas/<kind>`.
pub fn schema_header(root: &Path, path: &Path, kind: FileKind) -> String {
    let depth = path
        .parent()
        .and_then(|dir| dir.strip_prefix(root).ok())
        .map_or(0, |rel| rel.components().count());
    format!(
        "{SCHEMA_HEADER}{}{SCHEMAS_DIR}/{}",
        "../".repeat(depth),
        kind.schema_file()
    )
}

/// Puts `header` on top of `text`: replaces a relative schema header (it points to the
/// managed `schemas/` folder from another depth), keeps an absolute one, adds one when missing.
pub fn with_header(text: &str, header: &str) -> String {
    let mut lines = text.split_inclusive('\n');
    let first = text.lines().next().unwrap_or("");
    if let Some(target) = first.strip_prefix(SCHEMA_HEADER) {
        let absolute = target.contains("://") || Path::new(target.trim()).is_absolute();
        if absolute {
            return text.to_owned();
        }
        lines.next();
        let rest: String = lines.collect();
        return format!("{header}\n{rest}");
    }
    format!("{header}\n{text}")
}
