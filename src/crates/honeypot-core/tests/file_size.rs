//! No source file grows past [`MAX_LINES`], in any crate, the desktop app included. A file that
//! gets there holds several subjects: give each its own module.

use std::path::{Path, PathBuf};

const MAX_LINES: usize = 800;

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "target") {
                rust_files(&path, out);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_source_file_is_too_long() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    rust_files(&crates, &mut files);
    assert!(files.len() > 100, "the scan found {} files", files.len());
    let mut too_long: Vec<(usize, PathBuf)> = files
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).expect("read source");
            (text.lines().count(), path)
        })
        .filter(|(lines, _)| *lines > MAX_LINES)
        .collect();
    too_long.sort_by_key(|(lines, _)| std::cmp::Reverse(*lines));
    let list: Vec<String> = too_long
        .iter()
        .map(|(lines, path)| format!("{lines} {}", path.display()))
        .collect();
    assert!(
        list.is_empty(),
        "files over {MAX_LINES} lines, split them by subject:\n{}",
        list.join("\n")
    );
}
