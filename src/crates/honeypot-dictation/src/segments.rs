//! Cuts what the microphone hears into segments, one per sentence or so.
//!
//! The models transcribe a whole piece of sound, not a stream. So the text shows up while the
//! person speaks because the segment being said is transcribed again and again, from its start.

/// What the models listen to: 16 000 samples per second, one channel.
pub const SAMPLE_RATE: usize = 16_000;
/// The samples the voice detector takes at once (32 ms).
pub const FRAME: usize = 512;

/// Frames kept before the voice is detected (0.6 s): a word starts before, more so a quiet one.
const BEFORE: usize = 20;
/// New sound needed before the text is worked out again: 0.6 s.
const PARTIAL_EVERY: usize = SAMPLE_RATE * 6 / 10;
/// A longer segment is cut: some models take 30 s at most.
const LONGEST: usize = SAMPLE_RATE * 29;
/// A shorter one is a noise, not a word.
const SHORTEST: usize = SAMPLE_RATE * 3 / 10;

/// A piece of sound to transcribe.
#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    pub segment: u32,
    pub samples: Vec<f32>,
    /// The segment is over. Its sound is empty when nothing was said.
    pub done: bool,
}

#[derive(Debug, Default)]
pub struct Segmenter {
    segment: u32,
    /// The sound of the segment being said; `None`: silence.
    said: Option<Vec<f32>>,
    before: Vec<f32>,
    /// How long the segment was when its text was last asked for.
    asked: usize,
}

impl Segmenter {
    /// Takes one frame. `voice`: the detector hears somebody. `busy`: a transcription is running,
    /// so a text that the next one replaces is not worth asking for.
    pub fn push(&mut self, frame: &[f32], voice: bool, busy: bool) -> Option<Cut> {
        let Some(said) = &mut self.said else {
            self.before.extend_from_slice(frame);
            let extra = self.before.len().saturating_sub(BEFORE * FRAME);
            self.before.drain(..extra);
            if voice {
                self.said = Some(std::mem::take(&mut self.before));
                self.asked = 0;
            }
            return None;
        };
        said.extend_from_slice(frame);
        if !voice || said.len() >= LONGEST {
            return self.finish();
        }
        // A long segment takes longer to write: less often, not to keep the processor busy.
        let enough = PARTIAL_EVERY.max(said.len() / 10);
        if busy || said.len() - self.asked < enough {
            return None;
        }
        self.asked = said.len();
        Some(Cut {
            segment: self.segment,
            samples: said.clone(),
            done: false,
        })
    }

    /// Ends the segment being said, if any.
    pub fn finish(&mut self) -> Option<Cut> {
        let mut samples = self.said.take()?;
        if samples.len() <= SHORTEST {
            samples.clear();
        }
        self.segment += 1;
        self.before.clear();
        Some(Cut {
            segment: self.segment - 1,
            samples,
            done: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pushes `frames` frames and gives what came out.
    fn push(s: &mut Segmenter, frames: usize, voice: bool, busy: bool) -> Vec<Cut> {
        let frame = [0.5; FRAME];
        (0..frames)
            .filter_map(|_| s.push(&frame, voice, busy))
            .collect()
    }

    #[test]
    fn a_sentence_gives_texts_on_the_way_then_its_last_one() {
        let mut s = Segmenter::default();
        assert!(push(&mut s, 50, false, false).is_empty());
        let cuts = push(&mut s, 60, true, false);
        assert!(cuts.len() >= 2 && cuts.iter().all(|c| !c.done && c.segment == 0));
        // The text on the way always starts at the start of the sentence.
        assert!(cuts[1].samples.len() > cuts[0].samples.len());
        let end = push(&mut s, 5, false, false);
        assert_eq!(end.len(), 1);
        assert!(end[0].done);
        // What came just before the voice is in it.
        assert_eq!(end[0].samples.len(), (BEFORE + 59 + 1) * FRAME);
        assert_eq!(push(&mut s, 60, true, false)[0].segment, 1);
    }

    #[test]
    fn nothing_on_the_way_is_asked_while_the_model_works() {
        let mut s = Segmenter::default();
        assert!(push(&mut s, 100, true, true).is_empty());
        assert_eq!(push(&mut s, 1, true, false).len(), 1);
    }

    #[test]
    fn a_long_speech_is_cut_without_losing_sound() {
        let mut s = Segmenter::default();
        // What is left at the end is long enough not to be taken for a noise.
        let frames = LONGEST / FRAME * 2 + 30;
        let cuts = push(&mut s, frames, true, true);
        assert!(!cuts.is_empty() && cuts.iter().all(|c| c.done));
        let kept: usize = cuts.iter().map(|c| c.samples.len()).sum();
        let left = s.finish().map_or(0, |c| c.samples.len());
        assert_eq!(kept + left, frames * FRAME);
    }

    #[test]
    fn a_click_has_no_sound_to_transcribe() {
        let mut s = Segmenter {
            said: Some(vec![0.5; FRAME]),
            ..Default::default()
        };
        let cut = s.finish().unwrap();
        assert!(cut.done && cut.samples.is_empty());
        assert_eq!(s.finish(), None);
    }
}
