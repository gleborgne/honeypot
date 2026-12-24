//! What a human approves is what they read: characters that hide, or that turn the direction of a
//! text, are written out.

/// Draws nothing, or changes how the text around it reads.
pub(crate) fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}')
}

/// `text` with its hidden characters written `\u{202e}`. Line ends and tabs stay.
pub(crate) fn visible(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    if !text.chars().any(is_unexpected) {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_unexpected(c) {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

fn is_unexpected(c: char) -> bool {
    is_hidden(c) && !matches!(c, '\n' | '\t')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_hides_in_a_command() {
        assert_eq!(visible("rm \u{202e}txt"), r"rm \u{202e}txt");
        assert_eq!(visible("echo ok\rrm -rf /"), r"echo ok\u{d}rm -rf /");
        assert_eq!(visible("a\r\n\tb é 🐝"), "a\n\tb é 🐝");
    }
}
