//! What two lists have in common, in order: the lines of an edit, the paragraphs of a document, the
//! words of a paragraph.

/// Largest table compared one by one (before × after). A larger one reads as "all this became all
/// that".
const LARGEST: usize = 250_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    Same,
    Removed,
    Added,
}

/// The two lists as one, by the longest common subsequence. What is the same is taken from `new`.
pub(crate) fn align<'a, T: PartialEq>(old: &'a [T], new: &'a [T]) -> Vec<(Change, &'a T)> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let same = |item| (Change::Same, item);
    let mut out: Vec<_> = new[..start].iter().map(same).collect();
    out.extend(middle(
        &old[start..old.len() - end],
        &new[start..new.len() - end],
    ));
    out.extend(new[new.len() - end..].iter().map(same));
    out
}

fn middle<'a, T: PartialEq>(old: &'a [T], new: &'a [T]) -> Vec<(Change, &'a T)> {
    let removed = |t| (Change::Removed, t);
    let added = |t| (Change::Added, t);
    if old.is_empty() || new.is_empty() || old.len() * new.len() > LARGEST {
        let all = old.iter().map(removed);
        return all.chain(new.iter().map(added)).collect();
    }
    // common[i][j]: what old[i..] and new[j..] share.
    let width = new.len() + 1;
    let mut common = vec![0u32; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i * width + j] = if old[i] == new[j] {
                common[(i + 1) * width + j + 1] + 1
            } else {
                common[(i + 1) * width + j].max(common[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::with_capacity(old.len() + new.len());
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            out.push((Change::Same, &new[j]));
            i += 1;
            j += 1;
        } else if common[(i + 1) * width + j] >= common[i * width + j + 1] {
            out.push(removed(&old[i]));
            i += 1;
        } else {
            out.push(added(&new[j]));
            j += 1;
        }
    }
    out.extend(old[i..].iter().map(removed));
    out.extend(new[j..].iter().map(added));
    out
}
