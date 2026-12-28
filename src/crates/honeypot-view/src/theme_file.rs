//! A visual theme as a YAML file, to keep it, change it and share it:
//!
//! ```yaml
//! version: 1
//! name: Ocean
//! base: dark
//! colors:
//!   bg: "#0E1A24"
//! fonts:
//!   sans: Georgia     # the titles follow, unless `display` says otherwise
//! text_sizes:
//!   body: 15
//! radii:
//!   card: 4
//! ```
//!
//! What the file does not say comes from its base, `light` or `dark`. A file with a mistake is
//! refused whole, with the line of the mistake.

use std::ops::RangeInclusive;

use honeypot_i18n::{tr, trf};
use serde_yaml_ng::{Mapping, Value};

use crate::palette::Color;
use crate::theme::Theme;

const VERSION: u64 = 1;
/// Of a name or of a font, in characters.
const LONGEST_TEXT: usize = 60;

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeFile {
    pub name: String,
    pub theme: Theme,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeFileError {
    /// Counted from 1.
    pub line: Option<usize>,
    pub problem: Problem,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// Not YAML, or not lines of `name: value`.
    Unreadable,
    Version,
    Base,
    Missing(&'static str),
    Unknown(String),
    /// Not `"#RRGGBB"`.
    Color(String),
    /// A section without its lines of `name: value`.
    Section(String),
    /// Empty or too long.
    Text(String),
    Number {
        key: String,
        least: f32,
        most: f32,
    },
}

impl ThemeFileError {
    /// The mistake, for the human.
    pub fn message(&self) -> String {
        let key = |key: &str| [("key", key.to_owned())];
        let what = match &self.problem {
            Problem::Unreadable => tr("ui.appearance.error.unreadable"),
            Problem::Version => tr("ui.appearance.error.version"),
            Problem::Base => tr("ui.appearance.error.base"),
            Problem::Missing(k) => trf("ui.appearance.error.missing", &key(k)),
            Problem::Unknown(k) => trf("ui.appearance.error.unknown", &key(k)),
            Problem::Color(k) => trf("ui.appearance.error.color", &key(k)),
            Problem::Section(k) => trf("ui.appearance.error.section", &key(k)),
            Problem::Text(k) => trf("ui.appearance.error.text", &key(k)),
            Problem::Number { key, least, most } => trf(
                "ui.appearance.error.number",
                &[
                    ("key", key.clone()),
                    ("least", least.to_string()),
                    ("most", most.to_string()),
                ],
            ),
        };
        match self.line {
            Some(line) => trf(
                "ui.appearance.error.line",
                &[("line", line.to_string()), ("what", what)],
            ),
            None => what,
        }
    }
}

/// One number of the theme: its section, its name, what it may be, where it goes.
type Number<'a> = (&'static str, &'static str, RangeInclusive<f32>, &'a mut f32);

/// Every number, in the order of the file. The limits keep the app usable.
fn numbers(theme: &mut Theme) -> Vec<Number<'_>> {
    let (sizes, radii, shadows) = (&mut theme.text_sizes, &mut theme.radii, &mut theme.shadows);
    let size = |key, value| ("text_sizes", key, 8.0..=40.0, value);
    let radius = |key, value| ("radii", key, 0.0..=30.0, value);
    let shadow = |key, value| ("shadows", key, 0.0..=1.0, value);
    vec![
        size("tiny", &mut sizes.tiny),
        size("meta", &mut sizes.meta),
        size("log", &mut sizes.log),
        size("secondary", &mut sizes.secondary),
        size("body", &mut sizes.body),
        size("lead", &mut sizes.lead),
        size("heading", &mut sizes.heading),
        size("title", &mut sizes.title),
        size("headline", &mut sizes.headline),
        size("page_title", &mut sizes.page_title),
        radius("tiny", &mut radii.tiny),
        radius("small", &mut radii.small),
        radius("card", &mut radii.card),
        radius("menu", &mut radii.menu),
        radius("section", &mut radii.section),
        shadow("floating", &mut shadows.floating),
        shadow("raised", &mut shadows.raised),
        shadow("scrim", &mut shadows.scrim),
    ]
}

/// The whole theme as a file: every value is there, ready to be changed.
pub fn write(name: &str, theme: &Theme) -> String {
    let mut theme = theme.clone();
    let colors: Mapping = Color::all()
        .map(|role| {
            let hex = format!("#{:06X}", theme.color(role));
            (role.name().into(), hex.into())
        })
        .collect();
    let mut fonts = Mapping::new();
    fonts.insert("sans".into(), theme.fonts.sans.clone().into());
    fonts.insert("display".into(), theme.fonts.display.clone().into());
    fonts.insert("mono".into(), theme.fonts.mono.clone().into());

    let mut file = Mapping::new();
    file.insert("version".into(), VERSION.into());
    file.insert("name".into(), name.into());
    let base = if theme.dark { "dark" } else { "light" };
    file.insert("base".into(), base.into());
    file.insert("colors".into(), colors.into());
    file.insert("fonts".into(), fonts.into());
    for (section, key, _, value) in numbers(&mut theme) {
        let lines = file
            .entry(section.into())
            .or_insert_with(|| Mapping::new().into());
        if let Value::Mapping(lines) = lines {
            lines.insert(key.into(), number(*value));
        }
    }
    serde_yaml_ng::to_string(&file).unwrap_or_default()
}

/// As it is written by hand: `14`, `12.5`, `0.35`.
fn number(value: f32) -> Value {
    if value.fract() == 0. {
        return (value as i64).into();
    }
    // Through its text: `0.1_f32` is `0.10000000149…` as a wider number.
    let wide: f64 = value.to_string().parse().unwrap_or(value.into());
    wide.into()
}

pub fn read(text: &str) -> Result<ThemeFile, ThemeFileError> {
    // Windows editors may start a file with this invisible mark.
    let text = text.trim_start_matches('\u{feff}');
    let file: Mapping = serde_yaml_ng::from_str(text).map_err(|e| ThemeFileError {
        line: e.location().map(|at| at.line()),
        problem: Problem::Unreadable,
    })?;
    if file.is_empty() {
        return Err(ThemeFileError {
            line: None,
            problem: Problem::Unreadable,
        });
    }
    let at = |path: &[&str], problem| ThemeFileError {
        line: line_of(text, path),
        problem,
    };

    match file.get("version") {
        None => return Err(at(&[], Problem::Missing("version"))),
        Some(v) if v.as_u64() == Some(VERSION) => {}
        Some(_) => return Err(at(&["version"], Problem::Version)),
    }
    let mut theme = match file.get("base").map(Value::as_str) {
        None => return Err(at(&[], Problem::Missing("base"))),
        Some(Some("light")) => Theme::light(),
        Some(Some("dark")) => Theme::dark(),
        Some(_) => return Err(at(&["base"], Problem::Base)),
    };
    let mut name = None;
    for (key, value) in &file {
        let Some(key) = key.as_str() else {
            return Err(at(&[], Problem::Unknown(shown(key))));
        };
        match key {
            "version" | "base" => {}
            "name" => {
                let found = text_in(value);
                name = Some(found.ok_or_else(|| at(&[key], Problem::Text(key.into())))?);
            }
            "colors" | "fonts" | "text_sizes" | "radii" | "shadows" => {
                let Some(lines) = value.as_mapping() else {
                    return Err(at(&[key], Problem::Section(key.into())));
                };
                for (inner, value) in lines {
                    let Some(inner) = inner.as_str() else {
                        return Err(at(&[key], Problem::Unknown(shown(inner))));
                    };
                    set(&mut theme, key, inner, value)
                        .map_err(|problem| at(&[key, inner], problem))?;
                }
            }
            _ => return Err(at(&[key], Problem::Unknown(key.into()))),
        }
    }
    // Written before the titles had a font of their own, or by someone who wants one font.
    let fonts = file.get("fonts").and_then(Value::as_mapping);
    if fonts.is_some_and(|fonts| fonts.contains_key("sans") && !fonts.contains_key("display")) {
        theme.fonts.display = theme.fonts.sans.clone();
    }
    let name = name.ok_or_else(|| at(&[], Problem::Missing("name")))?;
    Ok(ThemeFile { name, theme })
}

fn set(theme: &mut Theme, section: &str, key: &str, value: &Value) -> Result<(), Problem> {
    let unknown = || Problem::Unknown(key.to_owned());
    match section {
        "colors" => {
            let role = Color::all().find(|c| c.name() == key).ok_or_else(unknown)?;
            let hex = value.as_str().and_then(color);
            theme.set_color(role, hex.ok_or_else(|| Problem::Color(key.to_owned()))?);
        }
        "fonts" => {
            let font = match key {
                "sans" => &mut theme.fonts.sans,
                "display" => &mut theme.fonts.display,
                "mono" => &mut theme.fonts.mono,
                _ => return Err(unknown()),
            };
            *font = text_in(value).ok_or_else(|| Problem::Text(key.to_owned()))?;
        }
        _ => {
            let (_, _, range, place) = numbers(theme)
                .into_iter()
                .find(|(s, k, ..)| *s == section && *k == key)
                .ok_or_else(unknown)?;
            let found = value.as_f64().map(|v| v as f32);
            *place = found
                .filter(|v| range.contains(v))
                .ok_or_else(|| Problem::Number {
                    key: key.to_owned(),
                    least: *range.start(),
                    most: *range.end(),
                })?;
        }
    }
    Ok(())
}

/// `#RRGGBB`.
fn color(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    let six = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    six.then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

fn text_in(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    let fits = !text.is_empty() && text.chars().count() <= LONGEST_TEXT;
    let plain = !text.chars().any(char::is_control);
    (fits && plain).then(|| text.to_owned())
}

/// A key that is not a text (`12: …`), as it is written.
fn shown(key: &Value) -> String {
    let text = serde_yaml_ng::to_string(key).unwrap_or_default();
    text.trim().to_owned()
}

/// The line that says `path` (a key, or a section then a key). The YAML reader does not keep it.
fn line_of(text: &str, path: &[&str]) -> Option<usize> {
    let mut wanted = path.iter();
    let mut key = *wanted.next()?;
    let mut inside = false;
    let mut found = None;
    for (n, line) in text.lines().enumerate() {
        let indented = line.starts_with([' ', '\t']);
        if inside && !indented && says(line, "") {
            // The section is over.
            break;
        }
        if indented != inside || !says(line, key) {
            continue;
        }
        found = Some(n + 1);
        match wanted.next() {
            Some(next) => key = *next,
            None => break,
        }
        inside = true;
    }
    found
}

/// Does this line start with `key:`? With an empty key: is there anything but a comment?
fn says(line: &str, key: &str) -> bool {
    let line = line.trim();
    if key.is_empty() {
        return !line.is_empty() && !line.starts_with('#');
    }
    let Some((start, _)) = line.split_once(':') else {
        return false;
    };
    start.trim().trim_matches(['"', '\'']) == key
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::{BG, TEXT};

    const START: &str = "version: 1\nname: Ocean\nbase: dark\n";

    fn refused(rest: &str) -> (Option<usize>, Problem) {
        let e = read(&format!("{START}{rest}")).expect_err(rest);
        (e.line, e.problem)
    }

    #[test]
    fn a_theme_comes_back_as_it_was_written() {
        for theme in [Theme::light(), Theme::dark()] {
            let text = write("Été: \"1\"", &theme);
            let back = read(&text).unwrap();
            assert_eq!(back.name, "Été: \"1\"");
            assert_eq!(back.theme, theme, "{text}");
        }
    }

    #[test]
    fn numbers_are_written_as_by_hand() {
        let text = write("x", &Theme::light());
        for line in ["  body: 14\n", "  log: 12.5\n", "  floating: 0.1\n"] {
            assert!(text.contains(line), "{line} in {text}");
        }
    }

    #[test]
    fn what_the_file_does_not_say_comes_from_its_base() {
        let text = format!(
            "\u{feff}{START}# mine\ncolors:\n  bg: '#0e1A24'\nfonts:\n  sans: Georgia\ntext_sizes:\n  body: 15.5\nradii:\n  card: 0\n"
        );
        let file = read(&text).unwrap();
        assert_eq!(file.name, "Ocean");
        let theme = file.theme;
        assert_eq!(theme.color(BG), 0x0E1A24);
        assert_eq!(theme.color(TEXT), Theme::dark().color(TEXT));
        assert!(theme.dark);
        assert_eq!((theme.text_sizes.body, theme.radii.card), (15.5, 0.));
        assert_eq!(theme.fonts.sans, "Georgia");
        assert_eq!(theme.fonts.display, "Georgia", "the titles follow");
        assert_eq!(theme.fonts.mono, Theme::dark().fonts.mono);
        assert_eq!(read(START).unwrap().theme, Theme::dark());
    }

    #[test]
    fn a_mistake_is_refused_with_its_line() {
        let color = |key: &str| Problem::Color(key.into());
        let unknown = |key: &str| Problem::Unknown(key.into());
        // Without quotes, YAML takes `#…` for a comment.
        for bad in ["#0E1A24", "'0E1A24'", "'#12345'", "'#+12345'", "red", "12"] {
            let found = refused(&format!("colors:\n  text: '#FFFFFF'\n  bg: {bad}\n"));
            assert_eq!(found, (Some(6), color("bg")), "{bad}");
        }
        assert_eq!(
            refused("colors:\n  paper: '#FFFFFF'\n"),
            (Some(5), unknown("paper"))
        );
        assert_eq!(
            refused("spacing:\n  card: 4\n"),
            (Some(4), unknown("spacing"))
        );
        assert_eq!(
            refused("colors: blue\n"),
            (Some(4), Problem::Section("colors".into()))
        );
        assert_eq!(
            refused("fonts:\n  sans: ''\n"),
            (Some(5), Problem::Text("sans".into()))
        );
        // The same name is in two sections: the line is the one of the right section.
        let number = |key: &str, least, most| Problem::Number {
            key: key.into(),
            least,
            most,
        };
        assert_eq!(
            refused("text_sizes:\n  tiny: 9\nradii:\n\n  tiny: 90\n"),
            (Some(8), number("tiny", 0., 30.))
        );
        for bad in ["2", "-14", "big", ".nan", ".inf"] {
            assert_eq!(
                refused(&format!("text_sizes:\n  body: {bad}\n")),
                (Some(5), number("body", 8., 40.)),
                "{bad}"
            );
        }
    }

    #[test]
    fn what_is_not_a_theme_is_refused() {
        let problem = |text: &str| read(text).expect_err(text);
        for text in ["", "hello", "- a\n- b"] {
            assert_eq!(problem(text).problem, Problem::Unreadable, "{text}");
        }
        let broken = problem("version: 1\nname: [\n");
        assert_eq!(broken.problem, Problem::Unreadable);
        assert!(broken.line.is_some());
        // Twice the same key.
        assert_eq!(
            problem(&format!("{START}name: b\n")).problem,
            Problem::Unreadable
        );
        assert_eq!(problem("name: a\n").problem, Problem::Missing("version"));
        assert_eq!(
            problem("version: 1\nname: a\n").problem,
            Problem::Missing("base")
        );
        assert_eq!(
            problem("version: 1\nbase: dark\n").problem,
            Problem::Missing("name")
        );
        let newer = problem("name: a\nversion: 2\n");
        assert_eq!((newer.line, newer.problem), (Some(2), Problem::Version));
        let base = problem("version: 1\nbase: blue\n");
        assert_eq!((base.line, base.problem), (Some(2), Problem::Base));
    }

    #[test]
    fn every_mistake_has_its_sentence() {
        let problems = [
            Problem::Unreadable,
            Problem::Version,
            Problem::Base,
            Problem::Missing("name"),
            Problem::Unknown("a".into()),
            Problem::Color("a".into()),
            Problem::Section("a".into()),
            Problem::Text("a".into()),
            Problem::Number {
                key: "a".into(),
                least: 0.,
                most: 1.,
            },
        ];
        for problem in problems {
            for line in [None, Some(3)] {
                let said = ThemeFileError {
                    line,
                    problem: problem.clone(),
                }
                .message();
                assert!(
                    !said.contains("ui.appearance") && !said.contains("%{"),
                    "{said}"
                );
            }
        }
    }
}
