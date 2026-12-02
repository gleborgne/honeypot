//! Identifier prefix resolution for `answer`, `cancel` and `watch`.

use std::collections::BTreeSet;

/// Outcome of matching a typed identifier against known ones.
#[derive(Debug, PartialEq, Eq)]
pub enum Resolved {
    /// Exactly one identifier matches (an exact match always wins).
    One(String),
    /// No identifier matches.
    None,
    /// Several identifiers start with the prefix.
    Ambiguous(Vec<String>),
}

/// Finds `wanted` among `candidates`: exact match first, then a case-insensitive prefix.
pub fn resolve<'a>(wanted: &str, candidates: impl IntoIterator<Item = &'a str>) -> Resolved {
    let lower = wanted.to_lowercase();
    let mut found = BTreeSet::new();
    for id in candidates {
        if id == wanted {
            return Resolved::One(id.to_owned());
        }
        if !lower.is_empty() && id.to_lowercase().starts_with(&lower) {
            found.insert(id.to_owned());
        }
    }
    let mut found: Vec<String> = found.into_iter().collect();
    match found.len() {
        0 => Resolved::None,
        1 => Resolved::One(found.remove(0)),
        _ => Resolved::Ambiguous(found),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_match_wins_over_longer_ids() {
        let ids = ["req-1", "req-12"];
        assert_eq!(resolve("req-1", ids), Resolved::One("req-1".into()));
    }

    #[test]
    fn unique_prefix_resolves_case_insensitively() {
        let ids = ["abc123", "def456"];
        assert_eq!(resolve("AB", ids), Resolved::One("abc123".into()));
    }

    #[test]
    fn no_match() {
        assert_eq!(resolve("zz", ["abc"]), Resolved::None);
        assert_eq!(resolve("", ["abc"]), Resolved::None);
    }

    #[test]
    fn several_matches_are_listed_once_and_sorted() {
        let ids = ["ab2", "ab1", "ab1", "cd"];
        assert_eq!(
            resolve("ab", ids),
            Resolved::Ambiguous(vec!["ab1".into(), "ab2".into()])
        );
    }
}
