//! What the engine writes at a gate is for the logs: the name of the step and the files it shows
//! ("Review requested for step \"review\": execution.diff"). It tells the human nothing.

use honeypot_i18n::{supported_locales, translate_in};

/// The words of a review gate that somebody wrote for the human: empty for those of the engine,
/// whatever language it spoke when it asked.
pub fn review_words(prompt: &str) -> &str {
    let prompt = prompt.trim();
    let made = supported_locales().iter().any(|locale| {
        ["engine.human.review", "engine.human.review_nothing"]
            .iter()
            .any(|key| is_made_of(prompt, locale, key))
    });
    if made { "" } else { prompt }
}

/// The text is this template, whatever its step and files are.
fn is_made_of(text: &str, locale: &str, key: &str) -> bool {
    const HOLE: &str = "\0";
    let holes = [("step", HOLE.to_owned()), ("artifacts", HOLE.to_owned())];
    let template = translate_in(locale, key, &holes);
    let mut parts = template.split(HOLE);
    let Some(mut rest) = parts.next().and_then(|start| text.strip_prefix(start)) else {
        return false;
    };
    let mut last = "";
    for part in parts {
        let Some(at) = rest.find(part) else {
            return false;
        };
        rest = &rest[at + part.len()..];
        last = part;
    }
    // A template that ends with its files ends anywhere; the other ends the text.
    last.is_empty() || rest.is_empty()
}

#[cfg(test)]
mod tests {
    use super::review_words;

    #[test]
    fn the_words_of_the_engine_are_not_for_the_human() {
        for text in [
            "Relecture demandée pour l'étape « review » : execution.diff",
            "Relecture demandée pour l'étape « review ».",
            r"Relecture demandée pour l'étape « a » : C:\runs\1\summary.md, C:\runs\1\execution.diff",
        ] {
            assert_eq!(review_words(text), "", "{text}");
        }
        let args = [
            ("step", "review".to_owned()),
            ("artifacts", "execution.diff".to_owned()),
        ];
        for key in ["engine.human.review", "engine.human.review_nothing"] {
            let text = honeypot_i18n::translate_in("en", key, &args);
            assert_eq!(review_words(&text), "", "{text}");
        }
    }

    #[test]
    fn words_written_for_the_human_stay() {
        for text in [
            "Le menu marche au clavier",
            "Relecture demandée pour l'étape « review ». Regarde le menu.",
        ] {
            assert_eq!(review_words(text), text);
        }
    }
}
