//! What a word is, from the names a grammar gives it (`keyword.control.rust`), innermost first.

use std::collections::HashMap;

use syntect::parsing::{Scope, ScopeStack};

/// The words that get a colour of their own. The others stay in the colour of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Word {
    /// `if`, `return`, `class`; the tags of HTML; the titles of Markdown.
    Keyword,
    String,
    Comment,
    /// Numbers, `true`, `null`, `\n`.
    Value,
    Type,
    Function,
    /// The keys of JSON, YAML and CSS, the attributes of HTML, the parameters of a command.
    Property,
}

/// What one name says.
#[derive(Clone, Copy)]
enum Says {
    /// Nothing: the name around it decides.
    Ask,
    /// The text has no colour here, whatever is around (code inside a string).
    Plain,
    Is(Word),
    /// A keyword when made of letters; `=>` and `+` stay plain.
    WhenLetters(Word),
    /// `let` and `u32` have the same name in Rust.
    Declaration,
}

/// The names already read: a file repeats some tens of them.
#[derive(Default)]
pub(crate) struct Names(HashMap<Scope, (Says, bool)>);

impl Names {
    pub(crate) fn word(&mut self, stack: &ScopeStack, text: &str) -> Option<Word> {
        let mut word = None;
        for scope in stack.scopes.iter().rev() {
            let (says, json_key) = *self.0.entry(*scope).or_insert_with(|| {
                let name = scope.build_string();
                (says(&name), name == "meta.mapping.key.json")
            });
            if json_key {
                return Some(Word::Property);
            }
            if word.is_some() {
                continue;
            }
            word = match says {
                Says::Ask => None,
                Says::Plain => return None,
                Says::Is(word) => Some(word),
                Says::WhenLetters(word) => {
                    if !text.contains(char::is_alphabetic) {
                        return None;
                    }
                    Some(word)
                }
                Says::Declaration => Some(match text.trim() {
                    "let" | "const" | "var" | "val" | "static" | "fn" | "def" | "function"
                    | "class" | "struct" | "enum" | "interface" | "type" | "namespace"
                    | "module" | "async" | "lambda" | "func" | "auto" => Word::Keyword,
                    _ => Word::Type,
                }),
            };
        }
        word
    }
}

fn says(name: &str) -> Says {
    use Says::*;
    let is = |start: &str| {
        name.strip_prefix(start)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    let any = |starts: &[&str]| starts.iter().any(|start| is(start));

    // The quotes go with the string, the `#` with the comment or the colour of CSS.
    if any(&[
        "punctuation.definition.string",
        "punctuation.definition.comment",
        "punctuation.definition.constant",
        "punctuation.definition.entity",
        "punctuation.definition.heading",
        "punctuation.definition.variable",
        "invalid",
    ]) {
        Ask
    } else if any(&[
        "punctuation",
        "source",
        "meta.embedded",
        "meta.interpolation",
        "meta.template.expression",
    ]) {
        Plain
    } else if is("comment") {
        Is(Word::Comment)
    } else if any(&["constant", "keyword.other.unit", "support.constant"]) {
        Is(Word::Value)
    } else if any(&["string", "markup.raw", "markup.inline.raw"]) {
        Is(Word::String)
    } else if any(&["keyword", "storage.modifier", "variable.language"]) {
        WhenLetters(Word::Keyword)
    } else if is("storage.type") {
        // `storage.type.rust` against `storage.type.function.rust`.
        match name.split('.').count() {
            ..=3 => Declaration,
            _ if name.contains(".primitive") || name.contains(".built-in") => Is(Word::Type),
            _ => WhenLetters(Word::Keyword),
        }
    } else if any(&[
        "entity.other.attribute-name",
        "entity.name.tag.yaml",
        "entity.name.tag.toml",
        "support.type.property-name",
        "support.type.custom-property",
        "support.variable",
        "variable.annotation",
        "keyword.declaration.key",
    ]) {
        Is(Word::Property)
    } else if any(&["entity.name.tag", "entity.name.section", "markup.heading"]) {
        Is(Word::Keyword)
    } else if any(&[
        "entity.name.function",
        "support.function",
        "support.macro",
        "entity.name.macro",
        "variable.function",
    ]) {
        Is(Word::Function)
    } else if any(&[
        "entity.name.type",
        "entity.name.class",
        "entity.name.struct",
        "entity.name.enum",
        "entity.name.union",
        "entity.name.trait",
        "entity.name.interface",
        "entity.name.impl",
        "entity.other.inherited-class",
        "support.type",
        "support.class",
    ]) {
        Is(Word::Type)
    } else if is("variable") {
        Plain
    } else {
        Ask
    }
}
