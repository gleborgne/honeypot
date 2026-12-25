//! From the microphone to the text.
//!
//! The main thread cuts the sound into segments; another one writes them, because a long segment
//! takes the model a while. The microphone opens while the model still loads: what is said
//! meanwhile waits, and the first words are not lost.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use honeypot_dictation::{Command, Cut, Event, FRAME, SAMPLE_RATE, Segmenter};
use sherpa_onnx::{LinearResampler, VoiceActivityDetector};

use crate::engine::{self, Engine};
use crate::microphone::{self, Heard, Microphone};
use crate::{Failure, say};

/// A level is told every this many frames (about 0.1 s).
const LEVEL_EVERY: usize = 3;

/// What the main thread waits for.
enum Input {
    Command(Command),
    /// From the microphone opened as this number. An older one is closed: its last sounds are
    /// not listened to.
    Heard(u32, Heard),
}

/// What the writing thread does, in order.
enum Job {
    Write(Cut),
    /// Everything before is written.
    Stopped,
    /// The same, and the program ends.
    Fail(Failure),
}

/// Listens when the app asks, until the end of its input.
pub fn run(model: &Path, data: &Path, device: Option<&str>) -> Result<(), Failure> {
    let (send, inputs) = channel();
    let commands = send.clone();
    std::thread::spawn(move || {
        read_commands(|command| {
            let _ = commands.send(Input::Command(command));
        });
    });
    let detector = engine::detector(data)?;

    let (jobs, todo) = channel();
    // The load of the model counts as one.
    let waiting = Arc::new(AtomicUsize::new(1));
    let (folder, left) = (model.to_owned(), waiting.clone());
    std::thread::spawn(move || write(&folder, &todo, &left));

    let mut ear = Ear {
        jobs,
        waiting,
        detector,
        segmenter: Segmenter::default(),
        rest: Vec::new(),
        loudest: 0.0,
        frames: 0,
    };
    let mut open: Option<(Microphone, Option<LinearResampler>)> = None;
    let mut number = 0;
    for input in inputs {
        match input {
            Input::Command(Command::Start) if open.is_none() => {
                number += 1;
                let (send, from) = (send.clone(), number);
                let microphone = microphone::open(device, move |heard| {
                    let _ = send.send(Input::Heard(from, heard));
                })?;
                let resampler = (microphone.rate != SAMPLE_RATE as i32)
                    .then(|| LinearResampler::create(microphone.rate, SAMPLE_RATE as i32))
                    .flatten();
                open = Some((microphone, resampler));
                say(&Event::Listening);
            }
            Input::Command(Command::Start) => {}
            Input::Command(Command::Stop) => {
                if let Some((microphone, resampler)) = open.take() {
                    drop(microphone);
                    if let Some(resampler) = resampler {
                        ear.hear(&resampler.resample(&[], true));
                    }
                    ear.end();
                }
                ear.job(Job::Stopped);
            }
            Input::Heard(from, heard) => {
                let Some((_, resampler)) = open.as_ref().filter(|_| from == number) else {
                    continue;
                };
                match heard {
                    Ok(sound) => match resampler {
                        Some(resampler) => ear.hear(&resampler.resample(&sound, false)),
                        None => ear.hear(&sound),
                    },
                    Err(failure) => {
                        open = None;
                        ear.end();
                        ear.job(Job::Fail(failure));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Cuts the sound.
struct Ear {
    jobs: Sender<Job>,
    /// How many jobs are not done.
    waiting: Arc<AtomicUsize>,
    detector: VoiceActivityDetector,
    segmenter: Segmenter,
    /// Less than a frame.
    rest: Vec<f32>,
    loudest: f32,
    frames: usize,
}

impl Ear {
    fn job(&self, job: Job) {
        self.waiting.fetch_add(1, Ordering::Relaxed);
        let _ = self.jobs.send(job);
    }

    fn hear(&mut self, sound: &[f32]) {
        self.rest.extend_from_slice(sound);
        let whole = self.rest.len() / FRAME * FRAME;
        let frames: Vec<f32> = self.rest.drain(..whole).collect();
        for frame in frames.as_chunks::<FRAME>().0 {
            self.frame(frame);
        }
    }

    fn frame(&mut self, frame: &[f32]) {
        self.loudest = self.loudest.max(level(frame));
        self.frames += 1;
        if self.frames == LEVEL_EVERY {
            say(&Event::Level {
                value: std::mem::take(&mut self.loudest),
            });
            self.frames = 0;
        }
        self.detector.accept_waveform(frame);
        let voice = self.detector.detected();
        // It keeps the sound of its own segments: not used here.
        self.detector.clear();
        let busy = self.waiting.load(Ordering::Relaxed) > 0;
        if let Some(cut) = self.segmenter.push(frame, voice, busy) {
            self.job(Job::Write(cut));
        }
    }

    /// The microphone is closed: ends the segment being said.
    fn end(&mut self) {
        if !self.rest.is_empty() {
            self.rest.resize(FRAME, 0.0);
            let last = std::mem::take(&mut self.rest);
            self.frame(&last);
        }
        if let Some(cut) = self.segmenter.finish() {
            self.job(Job::Write(cut));
        }
        self.detector.reset();
        (self.loudest, self.frames) = (0.0, 0);
    }
}

/// How loud a sound is, from 0 (-60 dB, a quiet room) to 1 (-10 dB, a voice close by).
fn level(sound: &[f32]) -> f32 {
    let power = sound.iter().map(|s| s * s).sum::<f32>() / sound.len().max(1) as f32;
    ((10.0 * power.max(1e-10).log10() + 60.0) / 50.0).clamp(0.0, 1.0)
}

/// Loads the model, then writes the segments.
fn write(model: &Path, todo: &Receiver<Job>, waiting: &AtomicUsize) {
    let end = |failure: Failure| {
        failure.say();
        std::process::exit(1);
    };
    let engine = match Engine::load(model) {
        Ok(engine) => engine,
        Err(failure) => return end(failure),
    };
    say(&Event::Ready);
    waiting.fetch_sub(1, Ordering::Relaxed);
    for job in todo {
        match job {
            Job::Write(cut) => {
                let text = engine.write(&cut.samples);
                let segment = cut.segment;
                say(&if cut.done {
                    Event::Final { segment, text }
                } else {
                    Event::Partial { segment, text }
                });
            }
            Job::Stopped => say(&Event::Stopped),
            Job::Fail(failure) => end(failure),
        }
        waiting.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Reads the commands of the app. At the end of its input, the app is gone: ends the program.
fn read_commands(mut on: impl FnMut(Command)) {
    for line in std::io::stdin().lines().map_while(Result::ok) {
        if let Ok(command) = serde_json::from_str(&line) {
            on(command);
        }
    }
    std::process::exit(0);
}

/// Ends the program with the app, for what takes no command.
pub fn end_with_the_app() {
    std::thread::spawn(|| read_commands(|_| {}));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_goes_from_silence_to_a_loud_voice() {
        assert_eq!(level(&[0.0; FRAME]), 0.0);
        assert_eq!(level(&[0.9; FRAME]), 1.0);
        let voice = level(&[0.03; FRAME]);
        assert!(voice > 0.4 && voice < 0.8, "{voice}");
    }
}
