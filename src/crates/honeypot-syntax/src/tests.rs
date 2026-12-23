use super::*;

/// The coloured pieces of a whole file, as `text=Word`.
fn read(path: &str, text: &str) -> Vec<String> {
    let lines: Vec<_> = text.lines().map(|l| (Side::Both, l)).collect();
    paint(path, &lines)
        .iter()
        .zip(text.lines())
        .flat_map(|(pieces, line)| {
            pieces
                .iter()
                .map(|(range, word)| format!("{}={word:?}", &line[range.clone()]))
        })
        .collect()
}

#[track_caller]
fn has(path: &str, text: &str, expected: &[&str]) {
    let found = read(path, text);
    for piece in expected {
        assert!(
            found.iter().any(|f| f == piece),
            "{piece} not in {found:#?}"
        );
    }
}

#[test]
fn typescript() {
    let text = "import { a } from \"b\"; // why\n\
        export async function load(id: string): Promise<S[]> {\n\
        const x = new Map(); return this.get(`/a/${id}/b`, 12, true);\n}";
    has(
        "a.ts",
        text,
        &[
            "import=Keyword",
            "\"b\"=String",
            "// why=Comment",
            "function=Keyword",
            "load=Function",
            "string=Type",
            "Promise=Type",
            "const=Keyword",
            "new=Keyword",
            "this=Keyword",
            "`/a/=String",
            "/b`=String",
            "12=Value",
            "true=Value",
        ],
    );
    has(
        "a.jsx",
        "const A = () => <div className=\"x\">Hi</div>;",
        &["div=Keyword", "className=Property", "\"x\"=String"],
    );
}

#[test]
fn rust_and_csharp() {
    has(
        "a.rs",
        "/// Doc\npub fn go(a: &str) -> Option<u32> { let x = 1; println!(\"a\"); None }",
        &[
            "/// Doc=Comment",
            "pub=Keyword",
            "fn=Keyword",
            "go=Function",
            "str=Type",
            "u32=Type",
            "let=Keyword",
            "println!=Function",
        ],
    );
    has(
        "a.cs",
        "public class Foo : Bar { async Task<string> Go(int a) { var b = await b.Do(); } }",
        &[
            "public=Keyword",
            "class=Keyword",
            "Foo=Type",
            "Bar=Type",
            "string=Type",
            "Go=Function",
            "var=Keyword",
            "await=Keyword",
            "Do=Function",
        ],
    );
}

#[test]
fn data_and_web_files() {
    let json = "{ \"a\": \"b\", \"c\": [1, true] }";
    has(
        "a.json",
        json,
        &["\"a\"=Property", "\"b\"=String", "1=Value"],
    );
    has(
        "a.yaml",
        "key: value\nn: 12 # c",
        &["key=Property", "12=Value", "# c=Comment"],
    );
    has("a.toml", "[a]\nb = \"c\"", &["b=Property", "\"c\"=String"]);
    has(
        "a.css",
        ".a { color: #fff; margin: 1px; --bg: 2 }",
        &["color=Property", "bg=Property", "#fff=Value"],
    );
    has(
        "a.html",
        "<div class=\"a\">",
        &["div=Keyword", "class=Property", "\"a\"=String"],
    );
    has(
        "a.csproj",
        "<A B=\"c\" />",
        &["A=Keyword", "B=Property", "\"c\"=String"],
    );
    has(
        "a.sql",
        "SELECT a FROM t -- c",
        &["SELECT=Keyword", "-- c=Comment"],
    );
    has(
        "a.py",
        "def go(a):\n  return f\"{a}\"",
        &["def=Keyword", "go=Function"],
    );
    has(
        "a.sh",
        "if true; then echo \"x\"; fi",
        &["if=Keyword", "\"x\"=String"],
    );
}

#[test]
fn powershell() {
    let text = "<# why\n more #>\nfunction Go-Home([string]$Name) {\n\
        if ($Name -eq 'a') { Get-Item -Path \"$Name/$(Join-Path 'b' (1)) c\" }\n}\n@'\nif\n'@\nreturn";
    has(
        "a.ps1",
        text,
        &[
            "<# why=Comment",
            " more #>=Comment",
            "function=Keyword",
            "Go-Home=Function",
            "string=Type",
            "$Name=Property",
            "-eq=Keyword",
            "'a'=String",
            "Get-Item=Function",
            "-Path=Property",
            "Join-Path=Function",
            " c\"=String",
            "if=String",
            "return=Keyword",
        ],
    );
}

#[test]
fn a_comment_that_starts_in_a_removed_line_does_not_spill() {
    let lines = [
        (Side::Both, "let a = 1;"),
        (Side::Old, "/* old"),
        (Side::New, "let b = 2;"),
        (Side::Old, "end */"),
        (Side::Both, "let c = 3;"),
        (Side::New, "/* open"),
        (Side::Gap, "fn far() {"),
        (Side::Both, "let d = 4;"),
    ];
    let painted = paint("a.rs", &lines);
    assert_eq!(painted.len(), lines.len());
    assert_eq!(painted[1], [(0..6, Word::Comment)]);
    assert_eq!(painted[2][0], (0..3, Word::Keyword));
    assert_eq!(painted[3], [(0..6, Word::Comment)]);
    assert_eq!(painted[4][0], (0..3, Word::Keyword));
    assert!(painted[6].is_empty());
    assert_eq!(painted[7][0], (0..3, Word::Keyword));
}

#[test]
fn the_pieces_fit_the_line_whatever_the_text() {
    let odd = [
        "",
        "é\"à // ü",
        "\u{1f41d} let 'x",
        "\t\t\"",
        "…",
        "/* ñ",
        "*/ é",
    ];
    let files = [
        "a.rs", "a.ts", "a.cs", "a.html", "a.php", "a.md", "a.ps1", "a.yaml", "Makefile",
    ];
    for path in files {
        let lines: Vec<_> = odd.iter().map(|l| (Side::Both, *l)).collect();
        for (pieces, line) in paint(path, &lines).iter().zip(odd) {
            let mut end = 0;
            for (range, _) in pieces {
                assert!(range.start >= end && line.get(range.clone()).is_some());
                end = range.end;
            }
        }
    }
    assert_eq!(paint("a.txt", &[(Side::Both, "if")]), [Pieces::new()]);
    assert!(paint("a.rs", &[]).is_empty());
}
