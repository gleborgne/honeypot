//! Where the lines go: a thread of its own, which writes files of a bounded size.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use jiff::{SignedDuration, Timestamp};

use crate::line::{Family, Line, What, millis};
use crate::read::files;

/// Lines that wait to be written. Past that, they are lost.
const WAITING: usize = 4096;
/// Longest wait of whoever asks for everything to be on the disk.
const FLUSH_MAX: Duration = Duration::from_secs(2);

/// What the traces may take, and what is worth a line of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// A new file is started past this size.
    pub file_bytes: u64,
    /// The oldest files go past this size.
    pub total_bytes: u64,
    pub max_age: SignedDuration,
    /// How long calls are added up before a line says them.
    pub group: Duration,
    pub slow_tool: Duration,
    pub slow_call: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            file_bytes: 4 << 20,
            total_bytes: 32 << 20,
            max_age: SignedDuration::from_hours(14 * 24),
            group: Duration::from_secs(5 * 60),
            slow_tool: Duration::from_secs(10),
            slow_call: Duration::from_secs(1),
        }
    }
}

enum Order {
    Write(Box<Line>),
    Add(Family, String, Duration, u64),
    Flush(SyncSender<()>),
}

struct Shared {
    orders: SyncSender<Order>,
    lost: Arc<AtomicU64>,
    limits: Limits,
}

/// Hands lines to the traces. Cheap to clone. [`Tracer::off`] does nothing at all.
#[derive(Clone, Default)]
pub struct Tracer(Option<Arc<Shared>>);

impl std::fmt::Debug for Tracer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Tracer").field(&self.is_on()).finish()
    }
}

impl Tracer {
    pub fn off() -> Self {
        Self(None)
    }

    /// Writes in `dir`, which is made when it is not there.
    pub fn open(dir: &Path, limits: Limits) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let (orders, waiting) = sync_channel(WAITING);
        let lost = Arc::new(AtomicU64::new(0));
        let writer = Writer {
            dir: dir.to_owned(),
            limits,
            file: None,
            calls: BTreeMap::new(),
            since: Timestamp::now(),
            lost: Arc::clone(&lost),
            failed: false,
        };
        std::thread::Builder::new()
            .name("traces".to_owned())
            .spawn(move || writer.run(&waiting))?;
        Ok(Self(Some(Arc::new(Shared {
            orders,
            lost,
            limits,
        }))))
    }

    /// Ask before any work done for a line alone.
    pub fn is_on(&self) -> bool {
        self.0.is_some()
    }

    /// `line` is made only when the traces are on.
    pub fn write(&self, line: impl FnOnce() -> Line) {
        if let Some(shared) = &self.0 {
            shared.send(Order::Write(Box::new(line())));
        }
    }

    /// One more call of `name`. A slow one also has its own line.
    pub fn call(&self, family: Family, name: &str, took: Duration, bytes: u64) {
        let Some(shared) = &self.0 else { return };
        if took >= shared.limits.slow_call {
            let name = name.to_owned();
            shared.send(Order::Write(Box::new(
                Line::now(What::Slow { family, name }).took(took),
            )));
        }
        shared.send(Order::Add(family, name.to_owned(), took, bytes));
    }

    /// Whether a call of a tool deserves a line of its own.
    pub fn is_slow_tool(&self, took: Duration) -> bool {
        self.0.as_ref().is_some_and(|s| took >= s.limits.slow_tool)
    }

    /// Everything said before is on the disk afterwards. Blocks, two seconds at most.
    pub fn flush(&self) {
        let Some(shared) = &self.0 else { return };
        let (done, wait) = sync_channel(1);
        if shared.orders.send(Order::Flush(done)).is_ok() {
            let _ = wait.recv_timeout(FLUSH_MAX);
        }
    }
}

impl Shared {
    fn send(&self, order: Order) {
        if self.orders.try_send(order).is_err() {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[derive(Default)]
struct Sum {
    count: u64,
    total: Duration,
    max: Duration,
    bytes: u64,
}

struct Writer {
    dir: PathBuf,
    limits: Limits,
    file: Option<Open>,
    calls: BTreeMap<(Family, String), Sum>,
    /// Since when they are added up.
    since: Timestamp,
    lost: Arc<AtomicU64>,
    /// Said once in the log.
    failed: bool,
}

struct Open {
    file: File,
    day: String,
    size: u64,
}

impl Writer {
    fn run(mut self, orders: &Receiver<Order>) {
        let mut due = Instant::now() + self.limits.group;
        let mut text = Vec::new();
        loop {
            let wait = due.saturating_duration_since(Instant::now());
            let first = match orders.recv_timeout(wait) {
                Ok(order) => Some(order),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => {
                    self.sums(&mut text);
                    self.put(&mut text);
                    return;
                }
            };
            // What came meanwhile goes in the same write.
            for order in first.into_iter().chain(orders.try_iter().take(WAITING)) {
                match order {
                    Order::Write(line) => push(&mut text, &line),
                    Order::Add(family, name, took, bytes) => {
                        let sum = self.calls.entry((family, name)).or_default();
                        sum.count += 1;
                        sum.total += took;
                        sum.max = sum.max.max(took);
                        sum.bytes += bytes;
                    }
                    Order::Flush(done) => {
                        self.sums(&mut text);
                        self.put(&mut text);
                        let _ = done.try_send(());
                    }
                }
            }
            if Instant::now() >= due {
                self.sums(&mut text);
                due = Instant::now() + self.limits.group;
            }
            self.put(&mut text);
        }
    }

    fn sums(&mut self, text: &mut Vec<u8>) {
        let since = std::mem::replace(&mut self.since, Timestamp::now());
        for ((family, name), sum) in std::mem::take(&mut self.calls) {
            let what = What::Calls {
                family,
                name,
                count: sum.count,
                total_ms: millis(sum.total),
                max_ms: millis(sum.max),
                bytes: sum.bytes,
            };
            let mut line = Line::now(what);
            line.at = since;
            push(text, &line);
        }
        let count = self.lost.swap(0, Ordering::Relaxed);
        if count > 0 {
            push(text, &Line::now(What::Lost { count }));
        }
    }

    fn put(&mut self, text: &mut Vec<u8>) {
        if text.is_empty() {
            return;
        }
        if let Err(e) = self.try_put(text) {
            self.file = None;
            if !self.failed {
                tracing::warn!(dir = %self.dir.display(), error = %e, "the traces cannot be written");
            }
            self.failed = true;
        }
        text.clear();
    }

    fn try_put(&mut self, text: &[u8]) -> io::Result<()> {
        let day = Timestamp::now().strftime("%Y-%m-%d").to_string();
        let full = |open: &Open| open.size >= self.limits.file_bytes || open.day != day;
        if self.file.as_ref().is_none_or(full) {
            self.file = None;
            self.file = Some(self.open(day)?);
            self.clean();
        }
        if let Some(open) = &mut self.file {
            open.file.write_all(text)?;
            open.size += text.len() as u64;
        }
        Ok(())
    }

    /// The last file of the day when there is room in it, or the next one.
    fn open(&self, day: String) -> io::Result<Open> {
        let mut part = 1;
        for (path, size) in files(&self.dir)? {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let Some(number) = part_of(name, &day) else {
                continue;
            };
            let next = number + u32::from(size >= self.limits.file_bytes);
            part = part.max(next);
        }
        let path = self.dir.join(format!("{day}.{part:03}.jsonl"));
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(path)?;
        let mut size = file.metadata()?.len();
        if size > 0 {
            // The service died in the middle of a line: the next one starts on its own.
            let mut last = [0];
            file.seek(SeekFrom::End(-1))?;
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                file.write_all(b"\n")?;
                size += 1;
            }
        }
        Ok(Open { file, day, size })
    }

    /// The files that are too old or too many go, never the one being written.
    fn clean(&self) {
        let Ok(mut all) = files(&self.dir) else {
            return;
        };
        all.pop();
        let oldest = Timestamp::now()
            .checked_sub(self.limits.max_age)
            .unwrap_or(Timestamp::UNIX_EPOCH)
            .strftime("%Y-%m-%d")
            .to_string();
        // The one being written may become that big.
        let mut total = self.limits.file_bytes;
        for (path, size) in all.into_iter().rev() {
            total += size;
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if (total > self.limits.total_bytes || name < oldest.as_str())
                && let Err(e) = std::fs::remove_file(&path)
            {
                tracing::debug!(path = %path.display(), error = %e, "removing an old trace");
            }
        }
    }
}

fn part_of(name: &str, day: &str) -> Option<u32> {
    let rest = name.strip_prefix(day)?.strip_prefix('.')?;
    rest.strip_suffix(".jsonl")?.parse().ok()
}

fn push(text: &mut Vec<u8>, line: &Line) {
    let before = text.len();
    match serde_json::to_writer(&mut *text, line) {
        Ok(()) => text.push(b'\n'),
        Err(_) => text.truncate(before),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read;

    fn service(version: &str) -> Line {
        Line::now(What::Service {
            version: version.to_owned(),
            debug: true,
        })
    }

    fn sizes(dir: &Path) -> Vec<u64> {
        files(dir).unwrap().into_iter().map(|(_, s)| s).collect()
    }

    #[test]
    fn nothing_is_written_nor_made_when_it_is_off() {
        let tracer = Tracer::off();
        tracer.write(|| unreachable!("no line is made"));
        tracer.call(Family::Git, "status", Duration::from_secs(9), 0);
        tracer.flush();
        assert!(!tracer.is_on());
    }

    #[test]
    fn calls_are_added_up_and_a_slow_one_has_its_line() {
        let dir = tempfile::tempdir().unwrap();
        let tracer = Tracer::open(dir.path(), Limits::default()).unwrap();
        for ms in [5, 20, 1500] {
            tracer.call(Family::Git, "status", Duration::from_millis(ms), 10);
        }
        tracer.flush();
        let lines = read(dir.path(), None).unwrap().lines;
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines.iter().any(|l| l.ms == Some(1500)
            && matches!(&l.what, What::Slow { name, .. } if name == "status")));
        assert!(lines.iter().any(|l| l.what
            == What::Calls {
                family: Family::Git,
                name: "status".to_owned(),
                count: 3,
                total_ms: 1525,
                max_ms: 1500,
                bytes: 30,
            }));
    }

    #[test]
    fn the_disk_they_take_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("2020-01-01.001.jsonl"), "{}\n").unwrap();
        std::fs::write(dir.path().join("mine.txt"), "kept").unwrap();
        let limits = Limits {
            file_bytes: 1000,
            total_bytes: 4000,
            ..Limits::default()
        };
        let tracer = Tracer::open(dir.path(), limits).unwrap();
        for _ in 0..200 {
            tracer.write(|| service("1"));
            tracer.flush();
        }
        let sizes = sizes(dir.path());
        assert!(sizes.len() > 1, "{sizes:?}");
        assert!(sizes.iter().sum::<u64>() <= 4200, "{sizes:?}");
        assert!(!dir.path().join("2020-01-01.001.jsonl").exists());
        assert!(dir.path().join("mine.txt").exists());
    }

    #[test]
    fn a_line_cut_by_a_crash_does_not_spoil_the_next_one() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Tracer::open(dir.path(), Limits::default()).unwrap();
        let first = open();
        first.write(|| service("1"));
        first.flush();
        let (path, _) = files(dir.path()).unwrap().remove(0);
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"{\"at\":\"2027").unwrap();
        let second = open();
        second.write(|| service("2"));
        second.flush();
        let reading = read(dir.path(), None).unwrap();
        assert_eq!((reading.lines.len(), reading.unread), (2, 1));
        assert_eq!(files(dir.path()).unwrap().len(), 1);
    }
}
