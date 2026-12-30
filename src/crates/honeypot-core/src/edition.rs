//! Editorial changes can only annotate or reorder versioned sources. The service owns facts.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edition {
    pub revision: u64,
    pub blocks: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub block: Content,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Content {
    #[serde(rename = "type")]
    pub kind: Kind,
    /// Ordered document names followed by @ and their exact version, optionally #item.
    pub refs: Vec<String>,
    /// Optional short explanation, with no commands.
    #[serde(default)]
    pub markdown: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Conclusion,
    Compare,
    Context,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Edit {
    pub base_revision: u64,
    pub operations: Vec<Operation>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Add { id: String, block: Content },
    Replace { id: String, block: Content },
    Remove { id: String },
    Move { id: String, before: String },
}

/// Only an item of a particular version may be linked.
pub fn reference(key: &str) -> Option<(&str, u32, Option<&str>)> {
    let (doc, item) = key
        .split_once('#')
        .map_or((key, None), |(d, i)| (d, Some(i)));
    let (name, v) = doc.rsplit_once('@')?;
    let version = v.parse::<u32>().ok()?;
    (version > 0
        && version.to_string() == v
        && !name.is_empty()
        && item.is_none_or(|i| !i.is_empty()))
    .then_some((name, version, item))
}

impl Edition {
    pub fn edit(
        &self,
        edit: Edit,
        exists: impl Fn(&str, u32, Option<&str>) -> bool,
    ) -> Result<Self, &'static str> {
        if self.revision != edit.base_revision {
            return Err("revision conflict");
        }
        if !(1..=16).contains(&edit.operations.len()) {
            return Err("invalid batch size");
        }
        let mut blocks = self.blocks.clone();
        let find = |entries: &[Entry], id: &str| {
            entries
                .iter()
                .position(|b| b.id == id)
                .ok_or("unknown block")
        };
        for op in edit.operations {
            match op {
                Operation::Add { id, block } => {
                    if id.is_empty()
                        || id.len() > 48
                        || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                        || find(&blocks, &id).is_ok()
                    {
                        return Err("invalid block id");
                    }
                    blocks.push(Entry { id, block });
                }
                Operation::Remove { id } => {
                    blocks.remove(find(&blocks, &id)?);
                }
                Operation::Replace { id, block } => {
                    let i = find(&blocks, &id)?;
                    blocks[i].block = block;
                }
                Operation::Move { id, before } => {
                    let entry = blocks.remove(find(&blocks, &id)?);
                    blocks.insert(find(&blocks, &before)?, entry);
                }
            }
        }
        if blocks == self.blocks || blocks.len() > 8 {
            return Err("unchanged or too many blocks");
        }
        for (index, entry) in blocks.iter().enumerate() {
            let block = &entry.block;
            if block.kind == Kind::Conclusion && (index != 0 || block.markdown.trim().is_empty()) {
                return Err("conclusion must come first");
            }
            if block.markdown.chars().count() > 360 || block.markdown.contains(['[', '<']) {
                return Err("use brief text and structured references");
            }
            if !(1..=4).contains(&block.refs.len())
                || (block.kind == Kind::Compare && block.refs.len() < 2)
            {
                return Err("invalid reference count");
            }
            for (i, key) in block.refs.iter().enumerate() {
                let (name, version, item) = reference(key).ok_or("invalid version or item")?;
                if !exists(name, version, item) || block.refs[..i].contains(key) {
                    return Err("unknown, duplicate or outdated source");
                }
            }
        }
        Ok(Self {
            revision: self.revision.checked_add(1).ok_or("revision limit")?,
            blocks,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn one_revision_for_a_batch_or_nothing() {
        let edit = |ops: serde_json::Value| -> Edit {
            serde_json::from_value(json!({"baseRevision":0,"operations":ops})).unwrap()
        };
        let add = json!({"op":"add","id":"a","block":{"type":"context","refs":["audit@1"]}});
        let lead = json!({"op":"add","id":"b","block":{"type":"conclusion","refs":["audit@1"],"markdown":"Ready"}});
        let order = json!({"op":"move","id":"b","before":"a"});
        let page = Edition::default();
        let batch = edit(json!([add, lead, order]));
        assert!(page.edit(batch.clone(), |_, _, _| false).is_err());
        assert!(page.edit(edit(json!([add, lead])), |_, _, _| true).is_err());
        assert!(page.edit(edit(json!([add, add])), |_, _, _| true).is_err());
        assert!(page.blocks.is_empty());
        let next = page
            .edit(batch.clone(), |n, v, _| n == "audit" && v == 1)
            .unwrap();
        assert_eq!(next.revision, 1);
        assert_eq!(next.blocks[0].id, "b");
        assert_eq!(next.edit(batch, |_, _, _| true), Err("revision conflict"));
    }
}
