//! The updates agents write for the human, kept from filling the thread. The journal has them
//! all.

use jiff::SignedDuration;

use super::{ThreadEntry, ThreadItem};
use crate::event::TaskUpdateKind;

/// Two updates of one kind closer than this take one place.
const BURST: SignedDuration = SignedDuration::from_mins(2);

/// Adds an update. The same one again only counts; one that follows another of its kind
/// closely takes its place, unless it is a warning.
pub(super) fn add(out: &mut Vec<ThreadEntry>, mut new: ThreadEntry) {
    let ThreadItem::Update {
        from,
        update,
        text,
        earlier,
    } = &mut new.item
    else {
        return;
    };
    let of_its_kind = |entry: &ThreadEntry| matches!(&entry.item, ThreadItem::Update { from: f, update: u, .. } if f == from && u == update);
    let mut last = None;
    for (ix, entry) in out.iter_mut().enumerate() {
        if !of_its_kind(entry) {
            continue;
        }
        let ts = entry.ts;
        if let ThreadItem::Update {
            text: t,
            earlier: n,
            ..
        } = &mut entry.item
        {
            if t == text {
                *n += 1;
                return;
            }
            last = Some((ix, ts, *n));
        }
    }
    if let Some((ix, ts, n)) = last
        && *update != TaskUpdateKind::Warning
        && new.ts.duration_since(ts) < BURST
    {
        *earlier = n + 1;
        out.remove(ix);
    }
    out.push(new);
}
