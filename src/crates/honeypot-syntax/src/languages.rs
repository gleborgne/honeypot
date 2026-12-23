//! Which language a file is written in, from its name, else from its first line.

use std::sync::LazyLock;

use syntect::parsing::{SyntaxDefinition, SyntaxReference, SyntaxSet, SyntaxSetBuilder};

/// The grammars of `bat`. Reading them takes some tens of milliseconds: once, at the first file.
static COLLECTION: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

static POWERSHELL: LazyLock<SyntaxSet> = LazyLock::new(|| {
    let mut set = SyntaxSetBuilder::new();
    let source = include_str!("powershell.sublime-syntax");
    // A test reads this grammar: it cannot fail in the app. Without it, no colours.
    if let Ok(grammar) = SyntaxDefinition::load_from_str(source, true, None) {
        set.add(grammar);
    }
    set.build()
});

/// A language, with the collection its grammar comes from.
#[derive(Clone, Copy)]
pub struct Language {
    pub(crate) set: &'static SyntaxSet,
    pub(crate) grammar: &'static SyntaxReference,
}

impl Language {
    pub fn name(&self) -> &'static str {
        &self.grammar.name
    }

    /// The language of a file. `None`: plain text, or a language nobody described.
    pub fn of(path: &str, first_line: &str) -> Option<Self> {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let extension = name.rsplit_once('.').map(|(_, end)| end);
        // `Dockerfile.dev`, `Makefile.win`.
        let start = name.split_once('.').map(|(start, _)| start);
        Self::named(name)
            .or_else(|| Self::named(extension?))
            .or_else(|| {
                start
                    .filter(|s| matches!(*s, "Dockerfile" | "Makefile" | "Jenkinsfile"))
                    .and_then(Self::named)
            })
            .or_else(|| Self::known(COLLECTION.find_syntax_by_first_line(first_line)?))
    }

    /// A language from a file extension, or from a whole file name.
    fn named(token: &str) -> Option<Self> {
        let token = token.to_ascii_lowercase();
        let known_as = match token.as_str() {
            "ps1" | "psm1" | "psd1" => {
                let grammar = POWERSHELL.find_syntax_by_extension("ps1")?;
                let set = &*POWERSHELL;
                return Some(Self { set, grammar });
            }
            "mjs" | "cjs" => "js",
            "jsx" => "tsx",
            "jsonc" | "json5" | "webmanifest" | "ipynb" => "json",
            "csproj" | "fsproj" | "vbproj" | "vcxproj" | "props" | "targets" | "slnx"
            | "config" | "resx" | "nuspec" | "axaml" | "plist" => "xml",
            "cshtml" | "razor" | "astro" => "html",
            // The collection gives `.fs` to a language of graphics cards, `.h` to Objective-C.
            "fs" | "fsi" => "fsx",
            "h" => "cpp",
            other => other,
        };
        Self::known(COLLECTION.find_syntax_by_token(known_as)?)
    }

    fn known(grammar: &'static SyntaxReference) -> Option<Self> {
        let set = &*COLLECTION;
        (grammar.name != "Plain Text").then_some(Self { set, grammar })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(path: &str) -> Option<&'static str> {
        Language::of(path, "").map(|l| l.name())
    }

    #[test]
    fn the_common_files_have_a_language() {
        let common = [
            "a.rs",
            "a.ts",
            "a.tsx",
            "a.js",
            "a.jsx",
            "a.mjs",
            "a.cjs",
            "a.cs",
            "a.cshtml",
            "a.razor",
            "a.csproj",
            "a.xaml",
            "a.fs",
            "a.json",
            "a.jsonc",
            "a.yaml",
            "a.yml",
            "a.toml",
            "a.css",
            "a.scss",
            "a.less",
            "a.html",
            "a.vue",
            "a.svelte",
            "a.py",
            "a.go",
            "a.java",
            "a.kt",
            "a.swift",
            "a.dart",
            "a.sql",
            "a.sh",
            "a.ps1",
            "a.bat",
            "a.cmd",
            "a.xml",
            "a.svg",
            "a.md",
            "a.php",
            "a.rb",
            "a.c",
            "a.h",
            "a.cpp",
            "a.hpp",
            "a.lua",
            "a.r",
            "a.scala",
            "a.tf",
            "a.proto",
            "a.graphql",
            "a.ini",
            "a.properties",
            "a.gradle",
            "a.diff",
            ".env",
            ".gitignore",
            ".editorconfig",
            "Cargo.lock",
            "Dockerfile",
            "Dockerfile.dev",
            "Makefile",
            "CMakeLists.txt",
            "Jenkinsfile",
            "Web.config",
        ];
        let unknown: Vec<_> = common.iter().filter(|f| name(f).is_none()).collect();
        assert!(unknown.is_empty(), "{unknown:?}");
    }

    #[test]
    fn the_name_leads_to_the_right_language() {
        assert_eq!(name("src/app/main.rs"), Some("Rust"));
        assert_eq!(name("src\\App.CS"), Some("C#"));
        assert_eq!(name("scripts/drive.ps1"), Some("PowerShell"));
        assert_eq!(name("a.fs"), Some("F#"));
        assert_eq!(name("notes.txt"), None);
        assert_eq!(name("photo.unknown"), None);
        let script = Language::of("run", "#!/usr/bin/env python3");
        assert_eq!(script.map(|l| l.name()), Some("Python"));
    }
}
