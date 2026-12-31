//! The speech library: the voice detector and the model that writes.

use std::path::{Path, PathBuf};

use honeypot_dictation::{FRAME, Files, Problem, SAMPLE_RATE, model_files};
use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig,
    OfflineWhisperModelConfig, SileroVadModelConfig, VadModelConfig, VoiceActivityDetector,
};

use crate::Failure;

/// Silero VAD (MIT): tells a voice from a noise.
const DETECTOR: &[u8] = include_bytes!("../assets/silero_vad.onnx");
const DETECTOR_FILE: &str = "silero_vad.onnx";

/// The model that writes.
pub struct Engine(OfflineRecognizer);

impl Engine {
    pub fn load(folder: &Path) -> Result<Self, Failure> {
        let no_model = || Failure::new(Problem::Model, folder.display());
        let Files {
            encoder,
            decoder,
            joiner,
            tokens,
        } = model_files(folder).ok_or_else(no_model)?;
        let path = |path: PathBuf| path.into_os_string().into_string().ok();

        let mut config = OfflineRecognizerConfig::default();
        let model = &mut config.model_config;
        if joiner.is_some() && is_nemo(&tokens) {
            // Otherwise the library loads the model a first time to find it out.
            model.model_type = Some("nemo_transducer".into());
        }
        model.tokens = path(tokens);
        model.num_threads = threads();
        match joiner {
            Some(joiner) => {
                // Compares several ways to write a sentence: fewer broken words than the default
                // search, for about the same time. Whisper has no such choice.
                config.decoding_method = Some("modified_beam_search".into());
                model.transducer = OfflineTransducerModelConfig {
                    encoder: path(encoder),
                    decoder: path(decoder),
                    joiner: path(joiner),
                }
            }
            // Without a language, Whisper finds it by itself.
            None => {
                model.whisper = OfflineWhisperModelConfig {
                    encoder: path(encoder),
                    decoder: path(decoder),
                    task: Some("transcribe".into()),
                    tail_paddings: -1,
                    ..Default::default()
                }
            }
        }
        OfflineRecognizer::create(&config)
            .map(Self)
            .ok_or_else(no_model)
    }

    pub fn write(&self, samples: &[f32]) -> String {
        if samples.is_empty() {
            return String::new();
        }
        let stream = self.0.create_stream();
        stream.accept_waveform(SAMPLE_RATE as i32, samples);
        self.0.decode(&stream);
        let text = stream.get_result().map(|r| r.text).unwrap_or_default();
        text.trim().to_owned()
    }
}

/// Whether a model comes from NeMo, as Parakeet does: its list of tokens ends with the blank one.
/// The others start with it.
fn is_nemo(tokens: &Path) -> bool {
    let list = std::fs::read_to_string(tokens).unwrap_or_default();
    let last = list.trim_end().lines().last();
    last.is_some_and(|last| last.starts_with("<blk>"))
}

/// Half of the processor at most: the agents work meanwhile.
fn threads() -> i32 {
    let all = std::thread::available_parallelism().map_or(2, usize::from);
    (all / 2).clamp(1, 4) as i32
}

/// The voice detector. The library only reads files: its model is written in `data` first.
pub fn detector(data: &Path) -> Result<VoiceActivityDetector, Failure> {
    let file = data.join(DETECTOR_FILE);
    let disk = |e: std::io::Error| Failure::new(Problem::Disk, e);
    if !std::fs::metadata(&file).is_ok_and(|m| m.len() == DETECTOR.len() as u64) {
        std::fs::create_dir_all(data).map_err(disk)?;
        // Two windows of the app may start at once: neither reads half a file.
        let part = data.join(format!("{DETECTOR_FILE}.{}", std::process::id()));
        std::fs::write(&part, DETECTOR).map_err(disk)?;
        std::fs::rename(&part, &file).map_err(disk)?;
    }
    let config = VadModelConfig {
        silero_vad: SileroVadModelConfig {
            model: file.into_os_string().into_string().ok(),
            // A quiet microphone loses the first words with the usual 0.5.
            threshold: 0.35,
            // The model writes a whole sentence much better than its pieces: a hesitation does
            // not cut it. The text shows meanwhile, so nobody waits for this silence.
            min_silence_duration: 1.0,
            min_speech_duration: 0.1,
            window_size: FRAME as i32,
            // Later, a shorter silence is enough to cut: better there than in a word.
            max_speech_duration: 20.0,
        },
        sample_rate: SAMPLE_RATE as i32,
        num_threads: 1,
        ..Default::default()
    };
    VoiceActivityDetector::create(&config, 60.0)
        .ok_or_else(|| Failure::new(Problem::Model, DETECTOR_FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nemo_model_is_known_by_its_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tokens.txt");
        std::fs::write(&file, "a 0\nb 1\n<blk> 2\n").unwrap();
        assert!(is_nemo(&file));
        std::fs::write(&file, "<blk> 0\na 1\nb 2\n").unwrap();
        assert!(!is_nemo(&file));
        assert!(!is_nemo(&dir.path().join("none.txt")));
    }
}
