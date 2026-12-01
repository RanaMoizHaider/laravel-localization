//! Choosing a supported locale from an `Accept-Language` header.

use crate::locale::Locale;

/// The most entries of an `Accept-Language` header that are considered. Browsers send a handful.
const MAX_ENTRIES: usize = 32;

/// The longest header that is read.
const MAX_HEADER_LENGTH: usize = 2048;

/// One entry of an `Accept-Language` header.
#[derive(Debug, Clone, PartialEq)]
enum Range {
    Locale(Locale),
    Any,
}

/// Chooses the supported locale that best matches an `Accept-Language` header, or `None` when
/// nothing matches, so the caller falls back to its default.
///
/// Entries are tried by quality (`q`), highest first, and entries with equal quality in the order
/// the browser sent them. For each, the match is:
///
/// 1. the same locale (`fr-CA` for `fr-CA`);
/// 2. the same language and writing system, preferring the same region. So `fr-CA` is served by
///    `fr` when that is all you support, `fr-FR` is served by `fr`, a bare `fr` prefers `fr-FR` over
///    `fr-CA`, and `zh-TW` is served by `zh-Hant`, never by `zh-Hans`.
///
/// `*` means "anything", which expresses no preference, so it ends the search, and an entry with
/// `q=0` rules a locale out. A malformed entry is skipped, and a header is cut off at a sane
/// length rather than parsed in full.
///
/// ```
/// use laravel_localization::{Locale, negotiate};
///
/// let supported: Vec<Locale> = ["en", "fr", "zh-Hans", "zh-Hant"].iter().map(|tag| tag.parse().unwrap()).collect();
///
/// let pick = |header| negotiate(header, &supported).map(|locale| locale.tag());
/// assert_eq!(pick("fr-CA,fr;q=0.9,en;q=0.8").as_deref(), Some("fr"));
/// assert_eq!(pick("de,en;q=0.5").as_deref(), Some("en"));
/// assert_eq!(pick("zh-TW").as_deref(), Some("zh-Hant"));
/// assert_eq!(pick("zh-CN").as_deref(), Some("zh-Hans"));
/// assert_eq!(pick("de,ja").as_deref(), None);
/// ```
#[must_use]
pub fn negotiate(header: &str, supported: &[Locale]) -> Option<Locale> {
    let mut ranges: Vec<(Range, f32)> = Vec::new();
    let mut excluded: Vec<Locale> = Vec::new();

    for entry in header.chars().take(MAX_HEADER_LENGTH).collect::<String>().split(',').take(MAX_ENTRIES) {
        let mut parts = entry.split(';');
        let tag = parts.next().unwrap_or_default().trim();
        if tag.is_empty() {
            continue;
        }
        let quality = parts
            .find_map(|parameter| parameter.trim().strip_prefix("q=").or_else(|| parameter.trim().strip_prefix("Q=")))
            .map_or(Some(1.0), |value| value.trim().parse::<f32>().ok().filter(|q| q.is_finite()))
            .map(|q| q.clamp(0.0, 1.0));
        let Some(quality) = quality else { continue };

        let range = if tag == "*" {
            Range::Any
        } else if let Ok(locale) = Locale::parse(tag) {
            Range::Locale(locale)
        } else {
            continue;
        };

        if quality == 0.0 {
            if let Range::Locale(locale) = range {
                excluded.push(locale);
            }
        } else {
            ranges.push((range, quality));
        }
    }

    // Highest quality first; a stable sort keeps the browser's order among equals.
    ranges.sort_by(|a, b| b.1.total_cmp(&a.1));

    let accepted: Vec<Locale> = ranges
        .iter()
        .filter_map(|(range, _)| if let Range::Locale(locale) = range { Some(locale.clone()) } else { None })
        .collect();

    for (range, _) in ranges {
        match range {
            Range::Any => return None,
            Range::Locale(wanted) => {
                if let Some(found) = best_match(&wanted, supported, &excluded, &accepted) {
                    return Some(found);
                }
            }
        }
    }

    None
}

/// Whether a `q=0` entry rules a candidate out. `fr;q=0` rules out every French locale, and
/// `fr-CA;q=0` only Canadian French.
///
/// A more specific range that the browser did accept wins over a broader one it refused: with
/// `fr;q=0, fr-CA`, Canadian French is still acceptable.
fn is_excluded(candidate: &Locale, excluded: &[Locale], accepted: &[Locale]) -> bool {
    let candidate_id = candidate.maximized();

    if accepted.iter().any(|entry| entry.region().is_some() && entry.maximized() == candidate_id) {
        return false;
    }

    excluded.iter().any(|entry| {
        let entry_id = entry.maximized();
        entry_id.language == candidate_id.language
            && entry_id.script == candidate_id.script
            && (entry.region().is_none() || entry_id.region == candidate_id.region)
    })
}

fn best_match(wanted: &Locale, supported: &[Locale], excluded: &[Locale], accepted: &[Locale]) -> Option<Locale> {
    let allowed = |candidate: &&Locale| !is_excluded(candidate, excluded, accepted);

    // 1. The exact locale.
    if let Some(exact) = supported.iter().filter(allowed).find(|candidate| *candidate == wanted) {
        return Some(exact.clone());
    }

    // 2. The same language and writing system, the closest region first.
    let target = wanted.maximized();
    let mut best: Option<(u8, &Locale)> = None;
    for candidate in supported.iter().filter(allowed) {
        let id = candidate.maximized();
        if id.language != target.language || id.script != target.script {
            continue;
        }
        // The same region is best. Otherwise the language's general form, with no region of its own,
        // is better than another region's: `fr` serves `fr-BE` before `fr-FR` does.
        let score = if id.region == target.region {
            3
        } else if candidate.region().is_none() {
            2
        } else {
            1
        };
        if best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, candidate));
        }
    }

    best.map(|(_, locale)| locale.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supported(tags: &[&str]) -> Vec<Locale> {
        tags.iter().map(|tag| Locale::parse(tag).unwrap()).collect()
    }

    fn pick(header: &str, tags: &[&str]) -> Option<String> {
        negotiate(header, &supported(tags)).map(|locale| locale.tag())
    }

    #[test]
    fn picks_by_quality_then_by_order() {
        assert_eq!(pick("fr,en;q=0.5", &["en", "fr"]).as_deref(), Some("fr"));
        assert_eq!(pick("en;q=0.5,fr", &["en", "fr"]).as_deref(), Some("fr"));
        assert_eq!(pick("en,fr", &["en", "fr"]).as_deref(), Some("en"), "equal quality: the browser's order");
        assert_eq!(pick("en;q=0.9,fr;q=0.9", &["fr", "en"]).as_deref(), Some("en"), "not the server's order");
        assert_eq!(pick("de;q=0.9,fr;q=0.8,en;q=0.7", &["en", "fr"]).as_deref(), Some("fr"));
    }

    #[test]
    fn a_regional_request_matches_its_language() {
        assert_eq!(pick("fr-CA", &["en", "fr"]).as_deref(), Some("fr"));
        assert_eq!(pick("en-GB,en;q=0.8", &["en", "fr"]).as_deref(), Some("en"));
        assert_eq!(pick("pt-BR", &["pt", "en"]).as_deref(), Some("pt"));
    }

    #[test]
    fn the_exact_region_beats_a_close_one() {
        assert_eq!(pick("pt-BR", &["pt-PT", "pt-BR"]).as_deref(), Some("pt-BR"));
        assert_eq!(pick("pt-PT", &["pt-BR", "pt-PT"]).as_deref(), Some("pt-PT"));
        assert_eq!(pick("fr-CA", &["fr-FR", "fr-CA"]).as_deref(), Some("fr-CA"));
        // No exact region: the closest supported one of that language.
        assert_eq!(pick("fr-BE", &["fr-FR"]).as_deref(), Some("fr-FR"));
    }

    #[test]
    fn the_general_form_serves_another_region_before_a_specific_one_does() {
        assert_eq!(pick("fr-BE", &["fr-FR", "fr"]).as_deref(), Some("fr"));
        assert_eq!(pick("fr-BE", &["fr", "fr-FR"]).as_deref(), Some("fr"));
        assert_eq!(pick("en-AU", &["en-GB", "en", "en-US"]).as_deref(), Some("en"));
    }

    #[test]
    fn q_zero_for_a_language_rules_out_its_regions_too() {
        assert_eq!(pick("fr;q=0, fr-CA", &["fr-FR"]), None);
        assert_eq!(pick("fr;q=0, en", &["fr-FR", "en"]).as_deref(), Some("en"));
        assert_eq!(pick("fr-CA;q=0, fr", &["fr-CA", "fr-FR"]).as_deref(), Some("fr-FR"), "only Canadian French is out");
    }

    #[test]
    fn a_bare_language_prefers_its_default_region() {
        // `fr` means France by default, not Canada.
        assert_eq!(pick("fr", &["fr-CA", "fr-FR"]).as_deref(), Some("fr-FR"));
        assert_eq!(pick("pt", &["pt-BR", "pt-PT"]).as_deref(), Some("pt-BR"));
        assert_eq!(pick("en", &["en-GB", "en-US"]).as_deref(), Some("en-US"));
        // But if that region isn't offered, another region of the language is still better than nothing.
        assert_eq!(pick("fr", &["fr-CA"]).as_deref(), Some("fr-CA"));
    }

    #[test]
    fn chinese_scripts_are_not_confused() {
        let both = ["zh-Hans", "zh-Hant"];
        assert_eq!(pick("zh-TW", &both).as_deref(), Some("zh-Hant"));
        assert_eq!(pick("zh-HK", &both).as_deref(), Some("zh-Hant"));
        assert_eq!(pick("zh-CN", &both).as_deref(), Some("zh-Hans"));
        assert_eq!(pick("zh-Hant-TW", &both).as_deref(), Some("zh-Hant"));
        assert_eq!(pick("zh", &both).as_deref(), Some("zh-Hans"), "bare zh is Simplified");
        assert_eq!(pick("zh-TW", &["zh-Hans"]), None, "never Simplified for a Traditional request");
    }

    #[test]
    fn nothing_acceptable_is_none() {
        assert_eq!(pick("de,ja", &["en", "fr"]), None);
        assert_eq!(pick("", &["en"]), None);
        assert_eq!(pick("   ", &["en"]), None);
        assert_eq!(pick(",,,", &["en"]), None);
        assert_eq!(pick("fr", &[]), None);
    }

    #[test]
    fn a_wildcard_ends_the_search_with_no_preference() {
        assert_eq!(pick("*", &["en", "fr"]), None);
        assert_eq!(pick("fr, *;q=0.5", &["en", "fr"]).as_deref(), Some("fr"));
        assert_eq!(pick("de, *;q=0.5, en;q=0.1", &["en", "fr"]), None, "en is below the wildcard");
    }

    #[test]
    fn q_zero_rules_a_locale_out() {
        assert_eq!(pick("fr;q=0, en", &["fr", "en"]).as_deref(), Some("en"));
        assert_eq!(pick("fr;q=0, fr-CA", &["fr", "fr-CA"]).as_deref(), Some("fr-CA"));
        assert_eq!(pick("en, fr;q=0", &["fr"]), None);
        assert_eq!(pick("fr;q=0.0,de;q=0.1", &["fr"]), None);
    }

    #[test]
    fn malformed_entries_are_skipped_not_fatal() {
        assert_eq!(pick("not a locale!, fr", &["fr"]).as_deref(), Some("fr"));
        assert_eq!(pick("fr;q=abc, en", &["fr", "en"]).as_deref(), Some("en"), "a bad q skips that entry");
        assert_eq!(pick("fr;q=NaN, en", &["fr", "en"]).as_deref(), Some("en"));
        assert_eq!(pick("fr;q=inf, en;q=0.5", &["fr", "en"]).as_deref(), Some("en"));
        assert_eq!(pick("fr;q=5, en;q=0.9", &["fr", "en"]).as_deref(), Some("fr"), "q is clamped to 1");
        assert_eq!(
            pick("fr;q=-1, en", &["fr", "en"]).as_deref(),
            Some("en"),
            "a negative q is clamped to 0: ruled out"
        );
        assert_eq!(pick("\u{0}\u{1}, \u{ffff}, fr", &["fr"]).as_deref(), Some("fr"));
    }

    #[test]
    fn tolerates_spacing_case_and_underscores() {
        assert_eq!(pick("  FR-ca ; q=0.9 ,  EN ; Q=0.8 ", &["en", "fr"]).as_deref(), Some("fr"));
        assert_eq!(pick("pt_BR", &["pt-BR"]).as_deref(), Some("pt-BR"));
        assert_eq!(pick("fr;q=0.8;level=1", &["fr"]).as_deref(), Some("fr"));
    }

    #[test]
    fn returns_the_supported_locale_as_configured() {
        // The case a site wrote is what comes back.
        assert_eq!(pick("EN-us", &["en-US"]).as_deref(), Some("en-US"));
    }

    #[test]
    fn a_hostile_header_is_cut_off_not_parsed_in_full() {
        let huge = "x".repeat(100_000);
        assert_eq!(pick(&huge, &["en"]), None);

        // Entries past the limit are not even looked at.
        let many = format!("{}fr", "de,".repeat(MAX_ENTRIES + 5));
        assert_eq!(pick(&many, &["fr"]), None);
        let just_inside = format!("{}fr", "de,".repeat(MAX_ENTRIES - 1));
        assert_eq!(pick(&just_inside, &["fr"]).as_deref(), Some("fr"));
    }
}
