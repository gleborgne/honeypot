//! The difference between two JSON values: what a client that already holds the first one needs to
//! have the second. Written for the phones (`src/mobile-web/src/api/patch.ts` applies it), whose
//! network may carry a few kilobytes a second.
//!
//! A patch is one of:
//! - `{"v": value}`: the whole new value;
//! - `{"s": [start, end, "text"]}`: a text that keeps its first `start` and its last `end` UTF-16
//!   units, with `text` between them;
//! - `{"o": {key: patch}, "x": [key]}`: an object, the keys that changed and those that left;
//! - `{"a": [step]}`: an array made from left to right. A step is `[from, count]` (items of the old
//!   array, as they are), `[from, patch]` (one of them, changed) or `{"v": value}` (a new item).

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::{Map, Value, json};

/// `None`: the two are the same.
pub fn diff(old: &Value, new: &Value) -> Option<Value> {
    if old == new {
        return None;
    }
    let whole = || json!({ "v": new });
    let patch = match (old, new) {
        (Value::String(old), Value::String(new)) => text(old, new),
        (Value::Object(old), Value::Object(new)) => object(old, new),
        (Value::Array(old), Value::Array(new)) => array(old, new),
        _ => return Some(whole()),
    };
    // Two values with nothing in common: the patch would say more than the value itself.
    Some(if size(&patch) < size(new) + 6 {
        patch
    } else {
        whole()
    })
}

/// What [`diff`] gave, done on the value it started from. `None`: it was made for another one.
pub fn apply(old: &Value, patch: &Value) -> Option<Value> {
    let patch = patch.as_object()?;
    if let Some(value) = patch.get("v") {
        return Some(value.clone());
    }
    if let Some(change) = patch.get("s") {
        let units: Vec<u16> = old.as_str()?.encode_utf16().collect();
        let (start, end) = (index(change.get(0)?)?, index(change.get(1)?)?);
        let end = units.len().checked_sub(end).filter(|end| *end >= start)?;
        let (start, end) = (units.get(..start)?, units.get(end..)?);
        let text = [
            String::from_utf16(start).ok()?,
            change.get(2)?.as_str()?.to_owned(),
            String::from_utf16(end).ok()?,
        ];
        return Some(Value::String(text.concat()));
    }
    if let Some(steps) = patch.get("a") {
        let old = old.as_array()?;
        let mut new = Vec::new();
        for step in steps.as_array()? {
            if let Some(value) = step.get("v") {
                new.push(value.clone());
                continue;
            }
            let (from, what) = (index(step.get(0)?)?, step.get(1)?);
            match index(what) {
                Some(count) => new.extend_from_slice(old.get(from..from.checked_add(count)?)?),
                None => new.push(apply(old.get(from)?, what)?),
            }
        }
        return Some(Value::Array(new));
    }
    let mut new = old.as_object()?.clone();
    for key in patch
        .get("x")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        new.remove(key.as_str()?)?;
    }
    for (key, change) in patch.get("o")?.as_object()? {
        let changed = match (new.get(key), change.get("v")) {
            (_, Some(value)) => value.clone(),
            (old, None) => apply(old?, change)?,
        };
        new.insert(key.clone(), changed);
    }
    Some(Value::Object(new))
}

fn index(value: &Value) -> Option<usize> {
    usize::try_from(value.as_u64()?).ok()
}

/// About what it takes once written, without writing it.
fn size(value: &Value) -> usize {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => 5,
        Value::String(text) => text.len() + 2,
        Value::Array(items) => 2 + items.iter().map(|item| size(item) + 1).sum::<usize>(),
        Value::Object(fields) => {
            let fields = fields
                .iter()
                .map(|(key, value)| key.len() + size(value) + 4);
            2 + fields.sum::<usize>()
        }
    }
}

fn text(old: &str, new: &str) -> Value {
    let same = |(a, b): &(char, char)| a == b;
    let units = |chars: usize, text: &mut dyn Iterator<Item = char>| -> usize {
        text.take(chars).map(char::len_utf16).sum()
    };
    let start = old.chars().zip(new.chars()).take_while(same).count();
    let bytes: usize = new.chars().take(start).map(char::len_utf8).sum();
    // The end never takes what the start has.
    let (old_rest, new_rest) = (&old[bytes..], &new[bytes..]);
    let ends = old_rest.chars().rev().zip(new_rest.chars().rev());
    let end = ends.take_while(same).count();
    let end_bytes: usize = new_rest.chars().rev().take(end).map(char::len_utf8).sum();
    let middle = &new_rest[..new_rest.len() - end_bytes];
    let start = units(start, &mut new.chars());
    json!({ "s": [start, units(end, &mut new.chars().rev()), middle] })
}

fn object(old: &Map<String, Value>, new: &Map<String, Value>) -> Value {
    let mut changed = Map::new();
    for (key, value) in new {
        let change = match old.get(key) {
            Some(before) => diff(before, value),
            None => Some(json!({ "v": value })),
        };
        if let Some(change) = change {
            changed.insert(key.clone(), change);
        }
    }
    let mut patch = Map::from_iter([("o".to_owned(), Value::Object(changed))]);
    let gone: Vec<&String> = old.keys().filter(|key| !new.contains_key(*key)).collect();
    if !gone.is_empty() {
        patch.insert("x".into(), json!(gone));
    }
    Value::Object(patch)
}

fn print(value: &Value) -> u64 {
    fn add(value: &Value, into: &mut DefaultHasher) {
        match value {
            Value::Null => 0u8.hash(into),
            Value::Bool(yes) => (1u8, yes).hash(into),
            Value::Number(number) => (2u8, number).hash(into),
            Value::String(text) => (3u8, text).hash(into),
            Value::Array(items) => {
                (4u8, items.len()).hash(into);
                items.iter().for_each(|item| add(item, into));
            }
            // The order of the keys does not count, nor does it in `==`.
            Value::Object(fields) => {
                let of = |(key, value): (&String, &Value)| {
                    let mut one = DefaultHasher::new();
                    key.hash(&mut one);
                    add(value, &mut one);
                    one.finish()
                };
                let all = fields.iter().map(of).fold(0u64, u64::wrapping_add);
                (5u8, all).hash(into);
            }
        }
    }
    let mut hasher = DefaultHasher::new();
    add(value, &mut hasher);
    hasher.finish()
}

/// A list grows at its end, loses its first items, and some of the others change: what did not
/// change is found first, then what stands between two of those is compared.
fn array(old: &[Value], new: &[Value]) -> Value {
    let mut places: HashMap<u64, Vec<usize>> = HashMap::new();
    for (at, item) in old.iter().enumerate().rev() {
        places.entry(print(item)).or_default().push(at);
    }
    let mut steps = Steps::default();
    // Where the old and the new lists are read up to.
    let (mut read, mut told) = (0, 0);
    for (at, item) in new.iter().enumerate() {
        let Some(known) = places.get_mut(&print(item)) else {
            continue;
        };
        while known.last().is_some_and(|place| *place < read) {
            known.pop();
        }
        let Some(place) = known.last().copied().filter(|place| old[*place] == *item) else {
            continue;
        };
        steps.between(old, read..place, &new[told..at]);
        steps.copy(place);
        (read, told) = (place + 1, at + 1);
    }
    steps.between(old, read..old.len(), &new[told..]);
    json!({ "a": steps.0 })
}

#[derive(Default)]
struct Steps(Vec<Value>);

impl Steps {
    fn copy(&mut self, place: usize) {
        if let Some(Value::Array(last)) = self.0.last_mut()
            && let [from, count] = &mut last[..]
            && let (Some(from), Some(run)) = (index(from), index(count))
            && from + run == place
        {
            *count = json!(run + 1);
            return;
        }
        self.0.push(json!([place, 1]));
    }

    /// `new` stands where `range` of the old list was. An item with the same `id` is the same one.
    fn between(&mut self, old: &[Value], range: std::ops::Range<usize>, new: &[Value]) {
        let mut free: Vec<usize> = range.collect();
        let id = |item: &Value| item.get("id").filter(|id| !id.is_null()).cloned();
        let named: Vec<Option<usize>> = new
            .iter()
            .map(|item| {
                let id = id(item)?;
                let at = free.iter().position(|at| old[*at].get("id") == Some(&id))?;
                Some(free.remove(at))
            })
            .collect();
        let mut free = free.into_iter();
        for (item, named) in new.iter().zip(named) {
            let change = named
                .or_else(|| free.next())
                .and_then(|at| Some((at, diff(&old[at], item)?)))
                .filter(|(_, change)| change.get("v").is_none());
            self.0.push(match change {
                Some((at, change)) => json!([at, change]),
                None => json!({ "v": item }),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(old: &Value, new: &Value) -> Option<Value> {
        let patch = diff(old, new);
        match &patch {
            Some(patch) => assert_eq!(apply(old, patch).as_ref(), Some(new), "{old} {patch}"),
            None => assert_eq!(old, new),
        }
        patch
    }

    /// Also applied by the tests of the page (`src/mobile-web/src/test/patch.test.ts`).
    #[test]
    fn the_cases_shared_with_the_page_say_what_diff_gives() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../patch-cases.json")).expect("json");
        for case in &cases {
            let patch = check(&case["old"], &case["new"]).unwrap_or(Value::Null);
            assert_eq!(patch, case["patch"], "{}", case["what"]);
        }
    }

    #[test]
    fn a_message_more_in_a_long_list_says_only_itself() {
        let block =
            |n: usize| json!({ "id": n.to_string(), "text": format!("message {n} ").repeat(50) });
        let old: Vec<Value> = (0..40).map(block).collect();
        // The window slid by three, one old block changed, one came.
        let mut new: Vec<Value> = (3..41).map(block).collect();
        new[10]["state"] = json!("done");
        let (old, new) = (json!({ "blocks": old }), json!({ "blocks": new }));
        let patch = check(&old, &new).expect("changed");
        let size = patch.to_string().len();
        assert!(size < 900, "{size}: {patch}");
    }

    /// Anything can follow anything: the patch of two values always gives the second one.
    #[test]
    fn a_patch_always_gives_the_new_value() {
        let mut seed = 7u64;
        for _ in 0..3000 {
            let old = any(&mut seed, 4);
            let new = match next(&mut seed) % 4 {
                0 => any(&mut seed, 4),
                _ => altered(&old, &mut seed),
            };
            check(&old, &new);
        }
    }

    #[test]
    fn a_patch_for_another_value_is_refused_or_says_nothing_wrong_loudly() {
        for (old, patch) in [
            (json!("ab"), json!({ "s": [3, 0, "x"] })),
            (json!("ab"), json!({ "s": [1, 2, "x"] })),
            (json!([1]), json!({ "a": [[0, 2]] })),
            (json!([1]), json!({ "a": [[4, { "v": 1 }]] })),
            (json!({}), json!({ "o": { "a": { "s": [0, 0, ""] } } })),
            (json!({}), json!({ "o": {}, "x": ["a"] })),
            (json!(1), json!({ "s": [0, 0, ""] })),
            (json!(1), json!(null)),
        ] {
            assert_eq!(apply(&old, &patch), None, "{patch}");
        }
    }

    fn next(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    fn word(seed: &mut u64) -> String {
        let letters = ['a', 'b', 'é', '🙂', '𝄞', ' ', '"', '\n'];
        let length = next(seed) % 9;
        (0..length)
            .map(|_| letters[next(seed) as usize % letters.len()])
            .collect()
    }

    fn any(seed: &mut u64, depth: u32) -> Value {
        match next(seed) % if depth == 0 { 4 } else { 7 } {
            0 => Value::Null,
            1 => json!(next(seed).is_multiple_of(2)),
            2 => json!(next(seed) % 5),
            3 => json!(word(seed)),
            4 | 5 => (0..next(seed) % 6).map(|_| any(seed, depth - 1)).collect(),
            _ => {
                let fields = (0..next(seed) % 5).map(|_| {
                    let keys = ["id", "v", "o", "a", "s", "x", "text"];
                    let key = keys[next(seed) as usize % keys.len()];
                    (key.to_owned(), any(seed, depth - 1))
                });
                Value::Object(fields.collect())
            }
        }
    }

    fn altered(value: &Value, seed: &mut u64) -> Value {
        match value {
            Value::Array(items) => {
                let mut items = items.clone();
                for _ in 0..=next(seed) % 2 {
                    let at = next(seed) as usize % (items.len() + 1);
                    match next(seed) % 3 {
                        0 => items.insert(at, any(seed, 2)),
                        1 if at < items.len() => drop(items.remove(at)),
                        _ if at < items.len() => items[at] = altered(&items[at], seed),
                        _ => {}
                    }
                }
                Value::Array(items)
            }
            Value::Object(fields) => {
                let mut fields = fields.clone();
                for (_, field) in fields.iter_mut() {
                    if next(seed).is_multiple_of(3) {
                        *field = altered(field, seed);
                    }
                }
                Value::Object(fields)
            }
            Value::String(text) => Value::String(format!("{text}{}", word(seed))),
            _ => any(seed, 1),
        }
    }
}
