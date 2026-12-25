//! What a changed file is to somebody who reviews: the work itself, its tests, or something a
//! tool wrote. Told from its path only.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileClass {
    Core,
    Tests,
    /// Lock files, snapshots, schemas, minified or generated code: nobody wrote them by hand.
    Generated,
}

/// Files a package manager writes.
const LOCKS: &[&str] = &[
    "bun.lock",
    "bun.lockb",
    "cargo.lock",
    "composer.lock",
    "deno.lock",
    "flake.lock",
    "gemfile.lock",
    "go.sum",
    "gradle.lockfile",
    "mix.lock",
    "npm-shrinkwrap.json",
    "package-lock.json",
    "packages.lock.json",
    "pdm.lock",
    "pipfile.lock",
    "pnpm-lock.yaml",
    "podfile.lock",
    "poetry.lock",
    "pubspec.lock",
    "uv.lock",
    "yarn.lock",
];

const GENERATED_FOLDERS: &[&str] = &[
    "__generated__",
    "__image_snapshots__",
    "__snapshots__",
    "generated",
    "schemas",
    "snapshots",
];

const GENERATED_ENDINGS: &[&str] = &[
    ".designer.cs",
    ".freezed.dart",
    ".g.cs",
    ".g.dart",
    ".gen.go",
    ".generated.cs",
    ".generated.ts",
    ".map",
    ".min.css",
    ".min.js",
    ".pb.go",
    ".schema.json",
    ".snap",
    "_pb2.py",
];

const TEST_FOLDERS: &[&str] = &[
    "__mocks__",
    "__tests__",
    "cypress",
    "e2e",
    "fixtures",
    "spec",
    "specs",
    "test",
    "testdata",
    "tests",
];

/// `path`: relative to its repository, with `/`.
pub fn file_class(path: &str) -> FileClass {
    let lower = path.to_lowercase();
    let mut parts: Vec<&str> = lower.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    let generated = LOCKS.contains(&name)
        || GENERATED_ENDINGS.iter().any(|end| name.ends_with(end))
        || name.contains(".generated.")
        || parts.iter().any(|dir| GENERATED_FOLDERS.contains(dir));
    if generated {
        return FileClass::Generated;
    }
    let stem = name.split('.').next().unwrap_or_default();
    // `FooTests.cs`, `FooTest.java`: only the case tells them from `latest.json`.
    let written = path.rsplit('/').next().unwrap_or_default();
    let written = written.split('.').next().unwrap_or_default();
    let test = parts
        .iter()
        .any(|dir| TEST_FOLDERS.contains(dir) || dir.ends_with(".tests"))
        || name.contains(".test.")
        || name.contains(".spec.")
        || matches!(stem, "test" | "tests" | "conftest")
        || stem.starts_with("test_")
        || stem.ends_with("_test")
        || stem.ends_with("_tests")
        || written.ends_with("Test")
        || written.ends_with("Tests");
    if test {
        FileClass::Tests
    } else {
        FileClass::Core
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_told_from_its_path() {
        let of = |class: FileClass, paths: &[&str]| {
            for path in paths {
                assert_eq!(file_class(path), class, "{path}");
            }
        };
        of(
            FileClass::Generated,
            &[
                "Cargo.lock",
                "web/package-lock.json",
                "src/__snapshots__/menu.test.tsx.snap",
                "src/schemas/task.json",
                "dist/app.min.js",
                "Api/Client.g.cs",
            ],
        );
        of(
            FileClass::Tests,
            &[
                "src/menu.test.tsx",
                "tests/it/main.rs",
                "src/projection/tests.rs",
                "pkg/menu_test.go",
                "app/test_menu.py",
                "Menu/MenuTests.cs",
                "Menu.Tests/Setup.cs",
            ],
        );
        of(
            FileClass::Core,
            &[
                "src/menu.tsx",
                "src/latest.json",
                "docs/API.md",
                "src/contest/page.ts",
                "src/block.rs",
            ],
        );
    }
}
