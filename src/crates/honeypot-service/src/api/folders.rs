//! The folders of this machine that say something about its owner: what goes to a phone must not
//! name them.

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;

use crate::AppState;

/// A disk answers in a moment. A share that is not there may take a minute.
const WAIT: Duration = Duration::from_secs(1);

/// `GET /folders`: the data folder (worktrees, documents and artifacts are in it), the root
/// folder, the projects and their repositories, and the home of the person. Both as they are
/// configured and as the disk knows them, when a link is on the way.
pub async fn list(State(state): State<AppState>) -> Json<BTreeSet<String>> {
    static REAL: LazyLock<Arc<RealNames>> = LazyLock::new(Arc::default);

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
    let real = REAL
        .of(&folders, |folder| folder.canonicalize(), WAIT)
        .await;
    let known = folders.into_iter().chain(real);
    let written = known.map(|path| path.display().to_string());
    Json(written.filter(|path| !path.is_empty()).collect())
}

/// Folders as the disk knows them. One that does not answer keeps the name it had last, and is not
/// asked again meanwhile: each question holds a thread.
#[derive(Default)]
struct RealNames(Mutex<Names>);

#[derive(Default)]
struct Names {
    known: HashMap<PathBuf, PathBuf>,
    asked: HashMap<PathBuf, Instant>,
}

impl RealNames {
    fn lock(&self) -> MutexGuard<'_, Names> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn of(
        self: &Arc<Self>,
        folders: &[PathBuf],
        look: fn(&Path) -> io::Result<PathBuf>,
        wait: Duration,
    ) -> Vec<PathBuf> {
        let mut looks = Vec::new();
        for folder in folders {
            let asked = *(self.lock().asked)
                .entry(folder.clone())
                .or_insert_with(Instant::now);
            if asked.elapsed() > wait {
                continue;
            }
            let (names, folder) = (Arc::clone(self), folder.clone());
            looks.push(tokio::task::spawn_blocking(move || {
                let real = look(&folder);
                let mut names = names.lock();
                names.asked.remove(&folder);
                if let Ok(real) = real {
                    names.known.insert(folder, real);
                }
            }));
        }
        let all = async {
            for look in looks {
                let _ = look.await;
            }
        };
        if tokio::time::timeout(wait, all).await.is_err() {
            tracing::warn!("a folder of a project does not answer: its name is hidden as written");
        }
        let names = self.lock();
        let known = folders.iter().filter_map(|folder| names.known.get(folder));
        known.cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `dead` answers later than anyone waits.
    fn look(folder: &Path) -> io::Result<PathBuf> {
        if folder.ends_with("dead") {
            std::thread::sleep(Duration::from_millis(300));
        }
        Ok(Path::new("real").join(folder))
    }

    #[tokio::test]
    async fn a_dead_folder_holds_neither_the_answer_nor_the_other_names() {
        let names = Arc::new(RealNames::default());
        let folders = ["dead", "live"].map(PathBuf::from);
        let live = vec![PathBuf::from("real/live")];
        let wait = Duration::from_millis(60);
        let start = Instant::now();
        assert_eq!(names.of(&folders, look, wait).await, live);
        assert!(start.elapsed() < Duration::from_millis(500));
        tokio::time::sleep(Duration::from_millis(10)).await;
        // Not waited for again, as long as it says nothing.
        let again = Instant::now();
        assert_eq!(names.of(&folders, look, wait).await, live);
        assert!(again.elapsed() < Duration::from_millis(200));

        // It answered at last, and its name is kept.
        let limit = Instant::now() + Duration::from_secs(20);
        while names.of(&folders, look, wait).await.len() < 2 {
            assert!(Instant::now() < limit, "the late name is never kept");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}
