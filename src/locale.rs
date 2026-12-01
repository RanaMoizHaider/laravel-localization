use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{LocalizationError, Result};

/// The longest text that is accepted as a locale. Real tags are a few characters; this stops a
/// hostile header from being parsed at length.
const MAX_TAG_LENGTH: usize = 64;

/// A language, with an optional script and region, such as `en`, `pt-BR`, or `zh-Hant-TW`.
///
/// Locales are written as [BCP 47](https://www.rfc-editor.org/info/bcp47) tags and normalised, so
/// `EN-us` becomes `en-US`. Laravel's `en_US` spelling and POSIX names such as `de_DE.UTF-8` are
/// accepted too.
///
/// ```
/// use laravel_localization::Locale;
///
/// let locale: Locale = "pt_br".parse()?;
/// assert_eq!(locale.tag(), "pt-BR");
/// assert_eq!(locale.language(), "pt");
/// assert_eq!(locale.region(), Some("BR"));
///
/// // The fallback chain, most specific first.
/// let chain: Vec<_> = Locale::parse("zh-Hant-TW")?.chain().iter().map(Locale::tag).collect();
/// assert_eq!(chain, ["zh-Hant-TW", "zh-Hant", "zh"]);
/// # Ok::<_, laravel_localization::LocalizationError>(())
/// ```
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Locale(icu_locale::Locale);

impl Locale {
    /// Parses a locale tag.
    ///
    /// # Errors
    ///
    /// [`LocalizationError::InvalidLocale`] when the text isn't a locale.
    pub fn parse(tag: &str) -> Result<Self> {
        let invalid = || LocalizationError::InvalidLocale { tag: tag.to_owned() };

        if tag.len() > MAX_TAG_LENGTH {
            return Err(invalid());
        }
        // `en_US.UTF-8` and `de_DE@euro` carry an encoding or a modifier after the locale itself.
        let name = tag.trim().split(['.', '@']).next().unwrap_or_default().replace('_', "-");
        let locale: icu_locale::Locale = name.parse().map_err(|_| invalid())?;
        if locale.id.language.as_str() == "und" {
            return Err(invalid());
        }

        Ok(Self(locale))
    }

    /// English, `en`.
    #[must_use]
    pub fn english() -> Self {
        Self(icu_locale::locale!("en"))
    }

    /// The language subtag, such as `pt`.
    #[must_use]
    pub fn language(&self) -> &str {
        self.0.id.language.as_str()
    }

    /// The script subtag, such as `Hant`, if the locale has one.
    #[must_use]
    pub fn script(&self) -> Option<&str> {
        self.0.id.script.as_ref().map(|script| script.as_str())
    }

    /// The region subtag, such as `BR`, if the locale has one.
    #[must_use]
    pub fn region(&self) -> Option<&str> {
        self.0.id.region.as_ref().map(|region| region.as_str())
    }

    /// The normalised tag, such as `pt-BR`.
    #[must_use]
    pub fn tag(&self) -> String {
        self.0.to_string()
    }

    /// The locale with its most specific part removed: extensions first, then variants, then the
    /// region, then the script. `None` for a bare language such as `en`.
    ///
    /// ```
    /// use laravel_localization::Locale;
    ///
    /// let parent = Locale::parse("en-US")?.parent();
    /// assert_eq!(parent.map(|locale| locale.tag()).as_deref(), Some("en"));
    /// assert!(Locale::parse("en")?.parent().is_none());
    /// # Ok::<_, laravel_localization::LocalizationError>(())
    /// ```
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        let mut parent = self.0.clone();

        if !parent.extensions.is_empty() {
            parent.extensions = icu_locale::extensions::Extensions::default();
        } else if !parent.id.variants.is_empty() {
            parent.id.variants.clear();
        } else if parent.id.region.is_some() {
            parent.id.region = None;
        } else if parent.id.script.is_some() {
            parent.id.script = None;
        } else {
            return None;
        }

        Some(Self(parent))
    }

    /// This locale followed by each of its parents, most specific first.
    #[must_use]
    pub fn chain(&self) -> Vec<Self> {
        let mut chain = vec![self.clone()];
        while let Some(parent) = chain.last().and_then(Self::parent) {
            chain.push(parent);
        }

        chain
    }

    /// The same language with nothing else, such as `en` for `en-US`.
    #[must_use]
    pub fn language_only(&self) -> Self {
        self.chain().pop().unwrap_or_else(|| self.clone())
    }

    /// Whether the language is written right to left, such as Arabic, Hebrew, Persian, and Urdu.
    /// Use it to set `dir="rtl"` on a page.
    ///
    /// ```
    /// use laravel_localization::Locale;
    ///
    /// assert!(Locale::parse("ar")?.is_rtl());
    /// assert!(Locale::parse("he-IL")?.is_rtl());
    /// assert!(!Locale::parse("en")?.is_rtl());
    /// # Ok::<_, laravel_localization::LocalizationError>(())
    /// ```
    #[must_use]
    pub fn is_rtl(&self) -> bool {
        icu_locale::LocaleDirectionality::new_common().is_right_to_left(&self.0.id)
    }

    /// The language, script, and region with the likely ones filled in, such as `zh-Hant-TW` for
    /// `zh-TW`, so `zh-TW` and `zh-Hant` are recognised as the same writing system.
    pub(crate) fn maximized(&self) -> icu_locale::LanguageIdentifier {
        let mut id = self.0.id.clone();
        icu_locale::LocaleExpander::new_common().maximize(&mut id);
        id
    }

    pub(crate) const fn icu(&self) -> &icu_locale::Locale {
        &self.0
    }
}

/// Locales sort by their normalised tag, so they work as keys of a sorted map or set.
impl Ord for Locale {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.tag().cmp(&other.tag())
    }
}

impl PartialOrd for Locale {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl FromStr for Locale {
    type Err = LocalizationError;

    fn from_str(tag: &str) -> Result<Self> {
        Self::parse(tag)
    }
}

impl TryFrom<&str> for Locale {
    type Error = LocalizationError;

    fn try_from(tag: &str) -> Result<Self> {
        Self::parse(tag)
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl fmt::Debug for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Locale({})", self.0)
    }
}

impl Serialize for Locale {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Locale {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let tag = std::borrow::Cow::<str>::deserialize(deserializer)?;
        Self::parse(&tag).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(text: &str) -> String {
        Locale::parse(text).unwrap().tag()
    }

    #[test]
    fn normalises_case_and_separators() {
        assert_eq!(tag("en"), "en");
        assert_eq!(tag("EN"), "en");
        assert_eq!(tag("en_US"), "en-US");
        assert_eq!(tag("EN-us"), "en-US");
        assert_eq!(tag("pt_br"), "pt-BR");
        assert_eq!(tag("zh-hant-tw"), "zh-Hant-TW");
        assert_eq!(tag("sr_latn_rs"), "sr-Latn-RS");
        assert_eq!(tag("  fr-CA  "), "fr-CA");
    }

    #[test]
    fn strips_posix_encodings_and_modifiers() {
        assert_eq!(tag("en_US.UTF-8"), "en-US");
        assert_eq!(tag("de_DE@euro"), "de-DE");
        assert_eq!(tag("de_DE.ISO-8859-1@euro"), "de-DE");
    }

    #[test]
    fn keeps_unicode_extensions() {
        assert_eq!(tag("en-u-nu-arab"), "en-u-nu-arab");
    }

    #[test]
    fn rejects_what_is_not_a_locale() {
        for bad in
            ["", "   ", "not a locale!", "und", "123", "e", "toolonglanguage", "en-", "-en", "en--US", "C", "POSIX"]
        {
            assert!(
                matches!(Locale::parse(bad), Err(LocalizationError::InvalidLocale { .. })),
                "{bad:?} should be rejected"
            );
        }
        assert!(Locale::parse(&"a".repeat(MAX_TAG_LENGTH + 1)).is_err());
        assert!(Locale::parse(&format!("en-{}", "x-aaaaaaaa".repeat(20))).is_err(), "too long");
    }

    #[test]
    fn exposes_its_parts() {
        let locale = Locale::parse("zh-Hant-TW").unwrap();
        assert_eq!((locale.language(), locale.script(), locale.region()), ("zh", Some("Hant"), Some("TW")));

        let plain = Locale::parse("en").unwrap();
        assert_eq!((plain.language(), plain.script(), plain.region()), ("en", None, None));
    }

    #[test]
    fn builds_the_fallback_chain_most_specific_first() {
        let chain = |text: &str| Locale::parse(text).unwrap().chain().iter().map(Locale::tag).collect::<Vec<_>>();

        assert_eq!(chain("en"), ["en"]);
        assert_eq!(chain("en-US"), ["en-US", "en"]);
        assert_eq!(chain("zh-Hant-TW"), ["zh-Hant-TW", "zh-Hant", "zh"]);
        assert_eq!(chain("en-US-u-nu-arab"), ["en-US-u-nu-arab", "en-US", "en"]);
        assert_eq!(chain("ca-valencia"), ["ca-valencia", "ca"]);
        assert_eq!(Locale::parse("pt-BR").unwrap().language_only().tag(), "pt");
        assert_eq!(Locale::parse("en").unwrap().language_only().tag(), "en");
    }

    #[test]
    fn locales_compare_by_their_normalised_form() {
        assert_eq!(Locale::parse("en_US").unwrap(), Locale::parse("EN-us").unwrap());
        assert_ne!(Locale::parse("en").unwrap(), Locale::parse("en-US").unwrap());
        assert_eq!(Locale::english(), Locale::parse("en").unwrap());
    }

    #[test]
    fn serializes_as_its_tag() {
        let locale = Locale::parse("pt_br").unwrap();
        assert_eq!(serde_json::to_string(&locale).unwrap(), "\"pt-BR\"");
        assert_eq!(serde_json::from_str::<Locale>("\"fr_CA\"").unwrap().tag(), "fr-CA");
        assert!(serde_json::from_str::<Locale>("\"nonsense!\"").is_err());
        assert!(serde_json::from_str::<Locale>("5").is_err());
    }
}
