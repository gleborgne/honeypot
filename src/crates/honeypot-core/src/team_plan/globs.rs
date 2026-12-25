//! Whether two planned files can be the same one. Both sides may be globs (`src/**/*.rs`), or a
//! folder, which means everything below it. Letters of any case are the same: the disks of
//! Windows and macOS do not tell them apart, and a part too many is worse than a part too few.

/// Whether one file at least can match both.
pub fn overlap(a: &str, b: &str) -> bool {
    match (segments(a), segments(b)) {
        (Some(a), Some(b)) => paths_meet(&a, &b),
        // Says nothing: it aims at no file.
        _ => false,
    }
}

/// The path cut at its slashes, in lower case; `None` for an empty one.
fn segments(path: &str) -> Option<Vec<Vec<char>>> {
    let path = path.trim().replace('\\', "/").to_lowercase();
    if path.is_empty() {
        return None;
    }
    let mut out: Vec<Vec<char>> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            "**" if out.last().is_some_and(|last| is_any_depth(last)) => {}
            _ => out.push(segment.chars().collect()),
        }
    }
    // A folder: what is below it.
    out.push(vec!['*', '*']);
    if out.len() > 1 && is_any_depth(&out[out.len() - 2]) {
        out.pop();
    }
    Some(out)
}

fn is_any_depth(segment: &[char]) -> bool {
    segment == ['*', '*']
}

/// Whether a path can match both lists of segments. `reach[j]`: the first `i` segments of `a`
/// and the first `j` of `b` can have matched the same start of a path.
fn paths_meet(a: &[Vec<char>], b: &[Vec<char>]) -> bool {
    meet(
        a,
        b,
        |s| is_any_depth(s),
        |x, y| meet(x, y, |c| *c == '*', |x, y| x == y || *x == '?' || *y == '?'),
    )
}

/// Whether one word at least matches both patterns. `any`: stands for any number of letters,
/// none included. `same`: whether two other letters can be the same one.
fn meet<T>(a: &[T], b: &[T], any: impl Fn(&T) -> bool, same: impl Fn(&T, &T) -> bool) -> bool {
    let mut reach = vec![vec![false; b.len() + 1]; a.len() + 1];
    reach[0][0] = true;
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            if !reach[i][j] {
                continue;
            }
            let (x, y) = (a.get(i), b.get(j));
            let (any_x, any_y) = (x.is_some_and(&any), y.is_some_and(&any));
            // It stands for nothing more, or for the next letter of the other side.
            if any_x {
                reach[i + 1][j] = true;
                if j < b.len() {
                    reach[i][j + 1] = true;
                }
            }
            if any_y {
                reach[i][j + 1] = true;
                if i < a.len() {
                    reach[i + 1][j] = true;
                }
            }
            if let (Some(x), Some(y)) = (x, y)
                && !any_x
                && !any_y
                && same(x, y)
            {
                reach[i + 1][j + 1] = true;
            }
        }
    }
    reach[a.len()][b.len()]
}
