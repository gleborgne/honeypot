//! What the app and `honeypot-listener` write to each other, one JSON object per line.

use serde::{Deserialize, Serialize};

/// From the app. The end of the stream ends the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    /// Opens the microphone.
    Start,
    /// Closes it; what was said until then is still written, then [`Event::Stopped`].
    Stop,
}

/// To the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// The model is in memory.
    Ready,
    /// The microphone is open.
    Listening,
    /// How loud the microphone is, from 0 to 1.
    Level { value: f32 },
    /// The text of a segment still being said: the next one replaces it.
    Partial { segment: u32, text: String },
    /// The text of a finished segment.
    Final { segment: u32, text: String },
    /// The microphone is closed and every segment is written.
    Stopped,
    /// The microphones of this computer.
    Devices { devices: Vec<Device> },
    /// A model being downloaded, in bytes.
    Progress { done: u64, total: u64 },
    /// The model is downloaded and checked.
    Downloaded,
    /// The program ends after this.
    Error { problem: Problem, detail: String },
}

/// A microphone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// This computer has no microphone, or the chosen one is gone.
    NoMicrophone,
    /// The system does not let the app use it.
    MicrophoneRefused,
    /// It does not open, or it stopped.
    Microphone,
    /// The model does not load.
    Model,
    /// The download server does not answer.
    Network,
    /// The downloaded file is not the expected one.
    Corrupt,
    /// The model cannot be written on the disk.
    Disk,
    /// `honeypot-listener` is missing or does not start.
    Program,
    /// It ended by itself.
    Crashed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_is_one_line() {
        let event = Event::Partial {
            segment: 2,
            text: "une ligne\nune autre".into(),
        };
        let line = serde_json::to_string(&event).unwrap();
        assert!(!line.contains('\n'));
        assert_eq!(serde_json::from_str::<Event>(&line).unwrap(), event);
        assert_eq!(
            serde_json::to_string(&Command::Start).unwrap(),
            r#"{"command":"start"}"#
        );
    }
}
