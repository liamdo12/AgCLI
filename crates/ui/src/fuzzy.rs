//! Fuzzy ranking for the command palette (nucleo).

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

/// Lowercases and removes diacritics (Vietnamese and common Latin), so "viet"
/// finds "Việt" and "e" finds "é".
pub fn fold(text: &str) -> String {
    const GROUPS: &[(&str, char)] = &[
        ("àáảãạăằắẳẵặâầấẩẫậäåā", 'a'),
        ("èéẻẽẹêềếểễệëē", 'e'),
        ("ìíỉĩịïî", 'i'),
        ("òóỏõọôồốổỗộơờớởỡợöøō", 'o'),
        ("ùúủũụưừứửữựüûū", 'u'),
        ("ỳýỷỹỵÿ", 'y'),
        ("đ", 'd'),
        ("ç", 'c'),
        ("ñ", 'n'),
    ];
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| {
            GROUPS
                .iter()
                .find(|(set, _)| set.contains(c))
                .map_or(c, |(_, base)| *base)
        })
        .collect()
}

/// Indices of `items` that match `query`, best first. Ties keep the original order;
/// an empty query returns every item in order.
pub fn rank(query: &str, items: &[String]) -> Vec<usize> {
    let query = query.trim();
    if query.is_empty() {
        return (0..items.len()).collect();
    }
    let mut matcher = Matcher::new(Config::DEFAULT);
    let query = fold(query);
    let pattern = Pattern::parse(&query, CaseMatching::Ignore, Normalization::Smart);
    let mut buf = Vec::new();
    let mut scored: Vec<(usize, u32)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let item = fold(item);
            pattern
                .score(Utf32Str::new(&item, &mut buf), &mut matcher)
                .map(|s| (i, s))
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    scored.into_iter().map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn empty_query_keeps_everything_in_order() {
        assert_eq!(rank("  ", &items(&["b", "a"])), vec![0, 1]);
    }

    #[test]
    fn fuzzy_matches_rank_better_matches_first() {
        let list = items(&["Close tab", "New tab", "New group", "server logs"]);
        assert_eq!(rank("new", &list)[..2], [1, 2]);
        assert_eq!(rank("ntab", &list)[0], 1);
        assert_eq!(rank("SRV", &list), vec![3], "case-insensitive subsequence");
        assert!(rank("zzz", &list).is_empty());
    }

    #[test]
    fn accents_are_ignored_both_ways() {
        let list = items(&["Việt Nam", "Đà Nẵng logs", "café"]);
        assert_eq!(rank("viet", &list), vec![0]);
        assert_eq!(rank("việt", &list), vec![0]);
        assert_eq!(rank("da nang", &list), vec![1]);
        assert_eq!(rank("cafe", &list), vec![2]);
        assert_eq!(fold("ĐỒNG"), "dong");
    }
}
