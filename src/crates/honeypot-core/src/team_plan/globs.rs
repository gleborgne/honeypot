//! Whether two planned files can be the same one. Both sides may be globs (`src/**/*.rs`), or a
//! folder, which means everything below it. Letters of any case are the same: the disks of
//! Windows and macOS do not tell them apart, and a part too many is worse than a part too few.

use std::cell::Cell;

/// The comparisons left to do. An agent writes the patterns: their size must not decide how long
/// the service works, nor how much memory it takes.
pub(super) struct Budget(Cell<usize>);

impl Budget {
    pub fn new(steps: usize) -> Self {
        Self(Cell::new(steps))
    }

    /// Takes `steps`; `None` when there are not that many left, and then none is.
    pub fn spend(&self, steps: usize) -> Option<()> {
        let left = self.0.get().checked_sub(steps);
        self.0.set(left.unwrap_or(0));
        left.map(|_| ())
    }
}

/// A planned file, ready to be compared.
pub(super) struct Pattern(Vec<Segment>);

struct Segment {
    letters: Vec<char>,
    /// It stands for more than itself.
    glob: bool,
}

impl Segment {
    fn new(text: &str) -> Self {
        Self {
            letters: text.chars().collect(),
            glob: text.contains(['*', '?']),
        }
    }

    /// Any number of folders.
    fn is_any_depth(&self) -> bool {
        self.letters == ['*', '*']
    }

    fn meets(&self, other: &Self, budget: &Budget) -> Option<bool> {
        let (a, b) = (&self.letters, &other.letters);
        if self.glob || other.glob {
            let same = |x: &char, y: &char| Some(x == y || *x == '?' || *y == '?');
            return meet(a, b, |c| *c == '*', same, budget);
        }
        if a.len() != b.len() {
            return Some(false);
        }
        // Letters compared in one go cost less than those of a glob.
        budget.spend(1 + a.len() / 16)?;
        Some(a == b)
    }
}

impl Pattern {
    /// `None` for an empty path: it aims at no file.
    pub fn new(path: &str) -> Option<Self> {
        let path = path.trim().replace('\\', "/").to_lowercase();
        if path.is_empty() {
            return None;
        }
        let mut out: Vec<Segment> = Vec::new();
        for segment in path.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    out.pop();
                }
                "**" if out.last().is_some_and(Segment::is_any_depth) => {}
                _ => out.push(Segment::new(segment)),
            }
        }
        // A folder: what is below it.
        if !out.last().is_some_and(Segment::is_any_depth) {
            out.push(Segment::new("**"));
        }
        Some(Self(out))
    }

    /// Whether one file at least can match both; `None` when the budget is spent.
    pub fn meets(&self, other: &Self, budget: &Budget) -> Option<bool> {
        let same = |x: &Segment, y: &Segment| x.meets(y, budget);
        // Most planned files part in their first folders.
        let (mut a, mut b) = (&self.0[..], &other.0[..]);
        while let ([x, rest_a @ ..], [y, rest_b @ ..]) = (a, b)
            && !x.glob
            && !y.glob
        {
            if !x.meets(y, budget)? {
                return Some(false);
            }
            (a, b) = (rest_a, rest_b);
        }
        meet(a, b, Segment::is_any_depth, same, budget)
    }
}

/// Whether one word at least matches both patterns. `any`: stands for any number of letters,
/// none included. `same`: whether two other letters can be the same one. `None` when the budget
/// is spent, before anything of that size is reserved.
fn meet<T>(
    a: &[T],
    b: &[T],
    any: impl Fn(&T) -> bool,
    same: impl Fn(&T, &T) -> Option<bool>,
    budget: &Budget,
) -> Option<bool> {
    let width = b.len() + 1;
    // `row[j]`: the letters of `a` read so far and the first `j` of `b` can have matched the same
    // start of a word.
    budget.spend(width)?;
    let mut row = vec![false; width];
    row[0] = true;
    for x in a {
        budget.spend(width)?;
        let any_x = any(x);
        let mut next = vec![false; width];
        for j in 0..width {
            if !row[j] {
                continue;
            }
            let y = b.get(j);
            // It stands for nothing more, or for the next letter of the other side.
            if any_x || y.is_some_and(&any) {
                next[j] = true;
                if y.is_some() {
                    row[j + 1] = true;
                }
            } else if let Some(y) = y
                && same(x, y)?
            {
                next[j + 1] = true;
            }
        }
        if !next.contains(&true) {
            return Some(false);
        }
        row = next;
    }
    // Only what may stand for nothing is left.
    let last = row.iter().rposition(|reached| *reached);
    Some(last.is_some_and(|last| b[last..].iter().all(any)))
}
