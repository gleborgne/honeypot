//! Reading the traces back.

use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

use jiff::Timestamp;

use crate::line::Line;

/// What the files hold.
#[derive(Debug, Default)]
pub struct Reading {
    /// In the order of the time they began.
    pub lines: Vec<Line>,
    pub files: usize,
    /// Size of all the files, those left out included.
    pub bytes: u64,
    /// Lines cut by a crash, or damaged.
    pub unread: usize,
}

/// A file of the traces. In the order of their time.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Part {
    /// `2027-01-02`.
    pub day: String,
    pub number: u32,
    pub path: PathBuf,
    pub size: u64,
}

impl Part {
    pub fn name(day: &str, number: u32) -> String {
        format!("{day}.{number:03}.jsonl")
    }

    /// The day and the number in a name written by [`Part::name`], and by nothing else.
    fn parse(name: &str) -> Option<(String, u32)> {
        let (day, rest) = name.split_once('.')?;
        let number = rest.strip_suffix(".jsonl")?.parse().ok()?;
        // Written the same way: a date has other forms.
        let date: jiff::civil::Date = day.parse().ok()?;
        (Self::name(&date.to_string(), number) == name).then(|| (day.to_owned(), number))
    }
}

/// The files of the traces, oldest first. Anything else in the folder is left alone.
pub(crate) fn files(dir: &Path) -> io::Result<Vec<Part>> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some((day, number)) = name.to_str().and_then(Part::parse) else {
            continue;
        };
        // Not the size of the folder entry: Windows leaves it behind while a file is written.
        match std::fs::metadata(entry.path()) {
            Ok(metadata) if metadata.is_file() => all.push(Part {
                day,
                number,
                path: entry.path(),
                size: metadata.len(),
            }),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    all.sort();
    Ok(all)
}

/// Everything since `since`. A folder that is not there holds nothing.
pub fn read(dir: &Path, since: Option<Timestamp>) -> io::Result<Reading> {
    let mut reading = Reading::default();
    let all = match files(dir) {
        Ok(all) => all,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(reading),
        Err(e) => return Err(e),
    };
    for Part { path, size, .. } in all {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            // The service made room meanwhile.
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        reading.files += 1;
        reading.bytes += size;
        for text in BufReader::new(file).split(b'\n') {
            let text = text?;
            if text.is_empty() {
                continue;
            }
            match serde_json::from_slice::<Line>(&text) {
                Ok(line) if since.is_none_or(|since| line.at >= since) => reading.lines.push(line),
                Ok(_) => {}
                Err(_) => reading.unread += 1,
            }
        }
    }
    reading.lines.sort_by_key(|line| line.at);
    Ok(reading)
}
