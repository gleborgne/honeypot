//! The speech models: the ones that can be downloaded, and what a folder of the disk holds.

use std::path::{Path, PathBuf};

/// A model HoneyPot can download. Its files are pinned: their size and SHA-256 are checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    /// The name of its folder.
    pub id: &'static str,
    pub name: &'static str,
    /// i18n key: what it is good at.
    pub about: &'static str,
    pub licence: &'static str,
    /// Its page, with its authors and its licence.
    pub page: &'static str,
    /// The folder of the files on the server, without the last `/`.
    pub base: &'static str,
    pub files: &'static [ModelFile],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFile {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

impl Model {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// The first one is the one to take when in doubt.
pub const KNOWN: &[Model] = &[
    Model {
        id: "parakeet-tdt-0.6b-v3-int8",
        name: "Parakeet TDT 0.6B v3",
        about: "ui.dictation.model.parakeet",
        licence: "CC BY 4.0",
        page: "https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3",
        base: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/2bda32ec70b097a55adaa07d9a7173915b43cc78",
        files: &[
            ModelFile {
                name: "encoder.int8.onnx",
                size: 652_184_281,
                sha256: "acfc2b4456377e15d04f0243af540b7fe7c992f8d898d751cf134c3a55fd2247",
            },
            ModelFile {
                name: "decoder.int8.onnx",
                size: 11_845_275,
                sha256: "179e50c43d1a9de79c8a24149a2f9bac6eb5981823f2a2ed88d655b24248db4e",
            },
            ModelFile {
                name: "joiner.int8.onnx",
                size: 6_355_277,
                sha256: "3164c13fc2821009440d20fcb5fdc78bff28b4db2f8d0f0b329101719c0948b3",
            },
            ModelFile {
                name: "tokens.txt",
                size: 93_939,
                sha256: "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
            },
        ],
    },
    Model {
        id: "whisper-base-int8",
        name: "Whisper Base",
        about: "ui.dictation.model.whisper_base",
        licence: "MIT",
        page: "https://github.com/openai/whisper",
        base: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/bb53ee204431c90d314c1cc08d28d23e5b7927cc",
        files: &[
            ModelFile {
                name: "base-encoder.int8.onnx",
                size: 29_120_534,
                sha256: "0b8fb1304b6109976038efff5ace81720e00386f3ff6b54ee8c75291ca0a1e11",
            },
            ModelFile {
                name: "base-decoder.int8.onnx",
                size: 130_672_026,
                sha256: "9759d217388a01b3a4c7c15533201067b48ae819c4daafc8624e64b9409dc02d",
            },
            ModelFile {
                name: "base-tokens.txt",
                size: 816_730,
                sha256: "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126",
            },
        ],
    },
];

pub fn known(id: &str) -> Option<&'static Model> {
    KNOWN.iter().find(|m| m.id == id)
}

/// Whether `folder` holds every file of `model`, whole.
pub fn installed(model: &Model, folder: &Path) -> bool {
    model.files.iter().all(|file| {
        std::fs::metadata(folder.join(file.name)).is_ok_and(|m| m.is_file() && m.len() == file.size)
    })
}

/// The files a model is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    /// `None`: a Whisper model. The others (Parakeet, Zipformer) have one.
    pub joiner: Option<PathBuf>,
    pub tokens: PathBuf,
}

/// The folder of a model, from what the person picked: the folder itself or one of its files.
pub fn folder_of(picked: &Path) -> &Path {
    match picked.parent() {
        Some(parent) if !picked.is_dir() => parent,
        _ => picked,
    }
}

/// The files of the model in `folder`. `None`: it holds no model that can be used here, that is
/// an encoder, a decoder and their list of tokens in the sherpa-onnx format.
pub fn model_files(folder: &Path) -> Option<Files> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    // The light files (`int8`) before the others: they are made for the processor.
    names.sort_by_key(|name| (!name.contains("int8"), name.clone()));
    let find = |part: &str, end: &str| {
        let name = names
            .iter()
            .find(|name| name.contains(part) && name.ends_with(end))?;
        Some(folder.join(name))
    };
    Some(Files {
        encoder: find("encoder", ".onnx")?,
        decoder: find("decoder", ".onnx")?,
        joiner: find("joiner", ".onnx"),
        tokens: find("tokens", ".txt")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for file in files {
            std::fs::write(dir.path().join(file), "x").unwrap();
        }
        dir
    }

    #[test]
    fn the_light_files_of_a_folder_are_taken() {
        let dir = folder(&[
            "base-decoder.int8.onnx",
            "base-decoder.onnx",
            "base-encoder.int8.onnx",
            "base-encoder.onnx",
            "base-tokens.txt",
        ]);
        let files = model_files(dir.path()).unwrap();
        assert!(files.encoder.ends_with("base-encoder.int8.onnx"));
        assert!(files.decoder.ends_with("base-decoder.int8.onnx"));
        assert_eq!(files.joiner, None);
        let picked = dir.path().join("base-tokens.txt");
        assert_eq!(folder_of(&picked), dir.path());
        assert_eq!(folder_of(dir.path()), dir.path());
    }

    #[test]
    fn a_folder_without_a_model_is_refused() {
        assert_eq!(model_files(folder(&["model.gguf"]).path()), None);
        assert_eq!(model_files(Path::new("no-such-folder")), None);
    }

    #[test]
    fn a_known_model_is_recognized_and_never_half_installed() {
        for model in KNOWN {
            let names: Vec<_> = model.files.iter().map(|f| f.name).collect();
            let dir = folder(&names);
            assert!(model_files(dir.path()).is_some(), "{}", model.id);
            assert!(!installed(model, dir.path()));
            assert!(model.files.iter().all(|f| f.sha256.len() == 64));
        }
    }
}
