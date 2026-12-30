//! A stand-in for `gh` and `az`, compiled by `fake_site.rs`. It talks to nobody: its answers and
//! what it was asked are files of the folder it sits in.

use std::io::Write;
use std::path::Path;

fn main() {
    let exe = std::env::current_exe().expect("own path");
    let home = exe.parent().expect("own folder");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join("calls.txt"))
        .expect("the log");
    writeln!(log, "{args:?}").expect("the log");

    if let Ok(why) = std::fs::read_to_string(home.join("refuse.txt")) {
        eprintln!("{why}");
        std::process::exit(1);
    }
    // Readings of the open pull requests.
    for (word, file) in [
        ("graphql", "graphql.json"),
        ("policy", "policies.json"),
        ("--resource=pullRequestThreads", "threads.json"),
        // Readings of the tickets.
        ("token", "token.txt"),
        ("search", "issues.json"),
        ("view", "issue.json"),
        ("query", "query.json"),
        ("work-item", "work-item.json"),
    ] {
        if args.iter().any(|a| a == word) {
            // Whom `gh` acts as, and the question `az` reads in a file.
            let user = std::env::var("GH_TOKEN").unwrap_or_default();
            std::fs::write(home.join("as.txt"), user).expect("kept");
            if let Some(path) = args.iter().find_map(|a| a.strip_prefix("--wiql=@")) {
                std::fs::copy(path, home.join("wiql.txt")).expect("the question");
            }
            let said = std::fs::read_to_string(home.join(file)).expect("an answer");
            println!("{said}");
            return;
        }
    }
    let is_az = exe.file_stem().is_some_and(|name| name == "az");
    let open = home.join("open.json");
    if args.iter().any(|a| a == "list") {
        let known = std::fs::read_to_string(&open).unwrap_or_else(|_| "[]".to_owned());
        println!("{known}");
        return;
    }
    // `create`: keeps the texts as the real tool would read them.
    for arg in &args {
        let kept = |name: &str, text: String| std::fs::write(home.join(name), text).expect("kept");
        let file = |path: &str| std::fs::read_to_string(Path::new(path)).expect("a text file");
        if let Some(path) = arg.strip_prefix("--body-file=") {
            kept("body.txt", file(path));
        }
        for (flag, name) in [("--title=", "title.txt"), ("--description=", "body.txt")] {
            if let Some(value) = arg.strip_prefix(flag) {
                // Only `az` reads `@path` as "the content of this file".
                let text = match value.strip_prefix('@') {
                    Some(path) if is_az => file(path),
                    _ => value.to_owned(),
                };
                kept(name, text);
            }
        }
    }
    let answer = std::fs::read_to_string(home.join("created.txt")).expect("an answer");
    let now_open = std::fs::read_to_string(home.join("then-open.json")).expect("an answer");
    std::fs::write(open, now_open).expect("the open ones");
    println!("{answer}");
}
