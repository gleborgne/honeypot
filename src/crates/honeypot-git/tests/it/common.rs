//! Shared test helpers: copying pre-built template repositories avoids spawning dozens of
//! `git` subprocesses per test.

use std::fs;
use std::path::Path;

/// Recursively copies `from` into `to`.
pub fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("mkdir");
    for entry in fs::read_dir(from).expect("read_dir") {
        let entry = entry.expect("dir entry");
        let ty = entry.file_type().expect("file_type");
        let target = to.join(entry.file_name());
        if ty.is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("copy");
        }
    }
}

/// Replaces every occurrence of `old_root` with `new_root` in a small git metadata file
/// (`config`, `.git`, `gitdir`). Matches both full paths and the unique tempdir folder name
/// (git on Windows may write 8.3 short paths or MSYS paths like `/c/Users/...`).
pub fn relocate_file(file: &Path, old_root: &Path, new_root: &Path) {
    let text = fs::read_to_string(file).expect("read git metadata");
    let old_native = old_root.to_string_lossy();
    let new_native = new_root.to_string_lossy();
    let old_fwd = old_native.replace('\\', "/");
    let new_fwd = new_native.replace('\\', "/");
    let mut updated = text
        .replace(old_native.as_ref(), new_native.as_ref())
        .replace(&old_fwd, &new_fwd);
    if updated == text
        && let (Some(old_name), Some(new_name)) = (
            old_root.file_name().and_then(|n| n.to_str()),
            new_root.file_name().and_then(|n| n.to_str()),
        )
    {
        updated = text.replace(old_name, new_name);
    }
    if updated != text {
        fs::write(file, updated).expect("write git metadata");
    }
}
