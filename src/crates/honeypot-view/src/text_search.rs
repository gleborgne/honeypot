//! Finding what the human typed in a name, whatever the case and the accents.

use std::ops::Range;

/// The letter without its accent, in lower case. One letter gives one letter, so that a place
/// in the result is a place in the text.
fn plain(letter: char) -> char {
    match letter.to_lowercase().next().unwrap_or(letter) {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => 'a',
        'ç' => 'c',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' | 'ì' => 'i',
        'ñ' => 'n',
        'ô' | 'ö' | 'ó' | 'ò' | 'õ' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'ÿ' | 'ý' => 'y',
        '’' => '\'',
        other => other,
    }
}

/// Where `query` is in `text`, in bytes. An empty query is nowhere.
pub fn find(text: &str, query: &str) -> Option<Range<usize>> {
    let wanted: Vec<char> = query.trim().chars().map(plain).collect();
    if wanted.is_empty() {
        return None;
    }
    let letters: Vec<(usize, char)> = text.char_indices().map(|(at, l)| (at, plain(l))).collect();
    let start = letters
        .windows(wanted.len())
        .position(|part| part.iter().map(|(_, l)| l).eq(&wanted))?;
    let end = letters
        .get(start + wanted.len())
        .map_or(text.len(), |(at, _)| *at);
    Some(letters[start].0..end)
}

#[cfg(test)]
mod tests {
    use super::find;

    #[test]
    fn the_case_and_the_accents_do_not_count() {
        assert_eq!(find("Thème sombre", " THEME "), Some(0..6));
        assert_eq!(find("Refacto", "acto"), Some(3..7));
        assert_eq!(find("l’écran", "l'e"), Some(0..6));
        assert_eq!(find("api", "apis"), None);
        assert_eq!(find("api", "  "), None);
    }
}
