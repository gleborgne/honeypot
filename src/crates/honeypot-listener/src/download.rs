//! Downloads a model.

use std::path::Path;

use honeypot_dictation::{Model, Problem};
use honeypot_download::{DownloadError, Wanted};

use crate::Failure;

/// Downloads the files of `model` from the folder `base` of a server into the folder `to`.
/// `progress`: the bytes done and the total.
pub fn download(
    model: &Model,
    base: &str,
    to: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), Failure> {
    let files: Vec<Wanted> = (model.files.iter())
        .map(|file| Wanted {
            name: file.name.to_owned(),
            url: format!("{base}/{}", file.name),
            size: file.size,
            sha256: file.sha256.to_owned(),
        })
        .collect();
    honeypot_download::download(&honeypot_download::agent(base), &files, to, progress)
        .map(drop)
        .map_err(|e| {
            let problem = match e {
                DownloadError::Network(_) => Problem::Network,
                DownloadError::Disk(_) => Problem::Disk,
                DownloadError::Corrupt(_) => Problem::Corrupt,
            };
            Failure::new(problem, e)
        })
}
