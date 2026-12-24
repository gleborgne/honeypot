//! The folders of this machine that say something about its owner: what goes to a phone must not
//! name them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use axum::Json;
use axum::extract::State;

use crate::AppState;

/// `GET /folders`: the data folder (worktrees, documents and artifacts are in it), the root
/// folder, the projects and their repositories, and the home of the person. Both as they are
/// configured and as the disk knows them, when a link is on the way.
pub async fn list(State(state): State<AppState>) -> Json<BTreeSet<String>> {
    let core = &state.core;
    let catalog = core.catalog();
    let projects = catalog.projects.values().flat_map(|project| {
        let repos = project.config.value.repos.iter();
        repos
            .map(|repo| PathBuf::from(&repo.path))
            .chain([project.home_dir.clone()])
    });
    let folders: Vec<PathBuf> = [core.layout.root().to_path_buf(), core.root.clone()]
        .into_iter()
        .chain(std::env::home_dir())
        .chain(projects)
        .collect();
    let written = |path: &Path| path.display().to_string();
    let known = folders.iter().flat_map(|folder| {
        let real = std::fs::canonicalize(folder).ok();
        [Some(written(folder)), real.as_deref().map(written)]
    });
    Json(known.flatten().filter(|path| !path.is_empty()).collect())
}
