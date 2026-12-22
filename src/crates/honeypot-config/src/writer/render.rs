//! Rendering a file: a targeted patch of the top-level keys that changed.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_yaml_ng::{Mapping, Value as Yaml};

/// The YAML text of `value`. With `old` (the current file), only the top-level keys whose value
/// changed are rewritten: the others keep their text and comments. New files, and files the
/// patcher cannot read block by block, are fully serialized below their leading comment lines.
pub fn render_document<T>(old: Option<&str>, value: &T) -> Result<String, serde_yaml_ng::Error>
where
    T: Serialize + DeserializeOwned + PartialEq,
{
    let full = serde_yaml_ng::to_value(value)?;
    let pruned = drop_defaults(prune(full.clone()), value);
    let crlf = old.is_some_and(|o| o.contains("\r\n"));
    let text = old
        .and_then(|old| patch_top_level(old, &full, &pruned))
        .filter(|text| roundtrips(text, value))
        .map_or_else(
            || {
                let prefix = old.map(leading_comments).unwrap_or_default();
                let body = [&pruned, &full]
                    .into_iter()
                    .map(serde_yaml_ng::to_string)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_iter()
                    .find(|body| roundtrips(body, value))
                    .unwrap_or(serde_yaml_ng::to_string(&full)?);
                Ok::<_, serde_yaml_ng::Error>(format!("{prefix}{body}"))
            },
            Ok,
        )?;
    Ok(if crlf {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text
    })
}

/// Drops the top-level keys whose value is the default (`user_settings: true`…): the value
/// reads back the same without them.
fn drop_defaults<T: DeserializeOwned + PartialEq>(value: Yaml, target: &T) -> Yaml {
    let Yaml::Mapping(mut map) = value else {
        return value;
    };
    let keys: Vec<Yaml> = map.keys().cloned().collect();
    for key in keys {
        let mut without = map.clone();
        without.remove(&key);
        if serde_yaml_ng::from_value::<T>(Yaml::Mapping(without.clone()))
            .is_ok_and(|v| v == *target)
        {
            map = without;
        }
    }
    Yaml::Mapping(map)
}

fn roundtrips<T: DeserializeOwned + PartialEq>(text: &str, value: &T) -> bool {
    serde_yaml_ng::from_str::<T>(text).is_ok_and(|back| back == *value)
}

/// The comment and blank lines at the top of a file (the schema header among them).
fn leading_comments(text: &str) -> String {
    text.split_inclusive('\n')
        .take_while(|l| {
            let t = l.trim();
            t.is_empty() || t.starts_with('#')
        })
        .collect()
}

/// Drops the null values and empty collections of mappings (the defaults a person leaves out).
fn prune(value: Yaml) -> Yaml {
    match value {
        Yaml::Mapping(map) => Yaml::Mapping(
            map.into_iter()
                .filter_map(|(k, v)| {
                    let v = prune(v);
                    let empty = match &v {
                        Yaml::Null => true,
                        Yaml::Sequence(s) => s.is_empty(),
                        Yaml::Mapping(m) => m.is_empty(),
                        _ => false,
                    };
                    (!empty).then_some((k, v))
                })
                .collect(),
        ),
        Yaml::Sequence(items) => Yaml::Sequence(items.into_iter().map(prune).collect()),
        other => other,
    }
}

/// One top-level key of a file and its text (comment lines just above it included).
struct Block {
    key: String,
    text: String,
}

/// Splits a block-style YAML mapping into its top-level keys. `None` for anything else
/// (flow style, several documents, keys the splitter does not understand).
fn split_blocks(text: &str) -> Option<(String, Vec<Block>, String)> {
    let mut prefix = String::new();
    let mut blocks: Vec<Block> = Vec::new();
    let mut pending = String::new();
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        let trimmed = bare.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            pending.push_str(line);
            continue;
        }
        if trimmed == "---" && blocks.is_empty() {
            pending.push_str(line);
            continue;
        }
        let top_level = !bare.starts_with([' ', '\t', '-']);
        if !top_level {
            let current = blocks.last_mut()?;
            current.text.push_str(&pending);
            current.text.push_str(line);
            pending.clear();
            continue;
        }
        let key = top_level_key(bare)?;
        if blocks.is_empty() {
            prefix = std::mem::take(&mut pending);
        }
        blocks.push(Block {
            key,
            text: format!("{}{line}", std::mem::take(&mut pending)),
        });
    }
    Some((prefix, blocks, pending))
}

/// `key` of a `key: ...` line at column 0 (plain keys only).
fn top_level_key(line: &str) -> Option<String> {
    let (key, rest) = line.split_once(':')?;
    let plain = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
    (plain && (rest.is_empty() || rest.starts_with([' ', '\t']))).then(|| key.to_owned())
}

/// Rewrites the blocks of the keys whose value changed between `old` and `full`; renders
/// `pruned` for them, appends new keys, drops removed ones.
fn patch_top_level(old: &str, full: &Yaml, pruned: &Yaml) -> Option<String> {
    let Yaml::Mapping(old_map) = serde_yaml_ng::from_str::<Yaml>(old).ok()? else {
        return None;
    };
    let (Yaml::Mapping(full), Yaml::Mapping(pruned)) = (full, pruned) else {
        return None;
    };
    let (prefix, blocks, trailer) = split_blocks(old)?;
    if blocks.len() != old_map.len() {
        return None;
    }
    let mut out = prefix;
    for block in &blocks {
        let key = Yaml::String(block.key.clone());
        let old_value = old_map.get(&key)?;
        if full.get(&key) == Some(old_value) {
            out.push_str(&block.text);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        } else if let Some(value) = pruned.get(&key) {
            // Comment lines above the key stay.
            let lead: String = block
                .text
                .split_inclusive('\n')
                .take_while(|l| {
                    let t = l.trim();
                    t.is_empty() || t.starts_with('#')
                })
                .collect();
            out.push_str(&lead);
            out.push_str(&render_entry(&key, value)?);
        }
    }
    for (key, value) in pruned {
        if !old_map.contains_key(key) {
            out.push_str(&render_entry(key, value)?);
        }
    }
    out.push_str(&trailer);
    Some(out)
}

fn render_entry(key: &Yaml, value: &Yaml) -> Option<String> {
    let mut one = Mapping::new();
    one.insert(key.clone(), value.clone());
    serde_yaml_ng::to_string(&one).ok()
}
