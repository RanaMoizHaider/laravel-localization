use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use icu_decimal::DecimalFormatter;
use icu_plurals::{PluralCategory, PluralRules};
use serde_json::{Map, Value};

use crate::catalog::Catalog;
use crate::count::Count;
use crate::error::Result;
use crate::locale::Locale;
use crate::message::Message;
use crate::params::{Params, substitute};

type MissingHandler = Arc<dyn Fn(&Locale, &str) -> Option<String> + Send + Sync>;

/// The most steps a chain of custom fallbacks is followed, so a mistake such as `a -> b -> a` ends.
const MAX_FALLBACK_STEPS: usize = 8;

/// The most locales each cache holds. A request can only name locales the application supports, but
/// a caller of [`Translator`] can pass any, and a cache must not grow without bound. When it is
/// full it is emptied, which only costs rebuilding what is used next.
const MAX_CACHED_LOCALES: usize = 256;

/// A small cache of one value per locale.
struct Cache<V>(Mutex<HashMap<Locale, V>>);

impl<V: Clone> Cache<V> {
    fn new() -> Self {
        Self(Mutex::new(HashMap::new()))
    }

    /// The value for a locale, building and keeping it when it isn't there.
    fn get_or_insert_with(&self, locale: &Locale, build: impl FnOnce() -> V) -> V {
        let mut cache = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(value) = cache.get(locale) {
            return value.clone();
        }

        let value = build();
        if cache.len() >= MAX_CACHED_LOCALES {
            cache.clear();
        }
        cache.insert(locale.clone(), value.clone());

        value
    }
}

/// Looks up translations, picks plural forms, and formats numbers.
///
/// A `Translator` is cheap to clone: clones share one catalog and one set of caches. Build one
/// with [`Translator::builder`]. Inside a request, the [middleware](crate::DetectLocale) sets the
/// locale for you and [`trans`](crate::trans) uses it; this type is the explicit form, which takes
/// the locale as an argument and works anywhere, such as in a job or a console command.
///
/// ```
/// use laravel_localization::{Catalog, Locale, Translator};
///
/// let mut catalog = Catalog::new();
/// catalog.add_json(&Locale::parse("en")?, None, r#"{"hello": "Hello, :name!"}"#)?;
/// catalog.add_json(&Locale::parse("fr")?, None, r#"{"hello": "Bonjour, :name !"}"#)?;
///
/// let translator = Translator::builder().catalog(catalog).build();
/// let fr = Locale::parse("fr-CA")?;
///
/// // fr-CA falls back to fr.
/// assert_eq!(translator.translate(&fr, "hello", [("name", "Ada")]), "Bonjour, Ada !");
/// // A missing key is returned as it is.
/// assert_eq!(translator.translate(&fr, "missing.key", ()), "missing.key");
/// # Ok::<_, laravel_localization::LocalizationError>(())
/// ```
///
/// # The fallback chain
///
/// For a locale such as `fr-CA`, a key is looked up in `fr-CA`, then `fr`, then any
/// [custom fallback](TranslatorBuilder::fallback), then the [fallback locale](TranslatorBuilder::fallback_locale)
/// (`en` unless you change it) and its parents. The first locale that has the key wins. A plural
/// message uses the plural rules, and a number is written with the conventions, of the locale the
/// message was found in, so a message that fell back to English reads as consistent English.
#[derive(Clone)]
pub struct Translator(Arc<Inner>);

struct Inner {
    catalog: Catalog,
    default_locale: Locale,
    fallback_locale: Locale,
    fallbacks: HashMap<Locale, Locale>,
    on_missing: Option<MissingHandler>,
    chains: Cache<Arc<Vec<Locale>>>,
    plural_rules: Cache<Option<Arc<PluralRules>>>,
    number_formats: Cache<Option<Arc<DecimalFormatter>>>,
}

impl Translator {
    /// Starts a translator.
    #[must_use]
    pub fn builder() -> TranslatorBuilder {
        TranslatorBuilder::default()
    }

    /// The locale used when a request doesn't name one. `en` unless you change it.
    #[must_use]
    pub fn default_locale(&self) -> &Locale {
        &self.0.default_locale
    }

    /// The locale tried last, when a key is missing in the requested one. `en` unless you change it.
    #[must_use]
    pub fn fallback_locale(&self) -> &Locale {
        &self.0.fallback_locale
    }

    /// Every locale that has at least one translation, sorted.
    #[must_use]
    pub fn locales(&self) -> Vec<Locale> {
        self.0.catalog.locales().into_iter().collect()
    }

    /// The locales a key is looked up in, most specific first, without repeats.
    ///
    /// ```
    /// use laravel_localization::{Locale, Translator};
    ///
    /// let translator = Translator::builder().build();
    /// let chain: Vec<_> = translator.chain(&Locale::parse("fr-CA")?).iter().map(Locale::tag).collect();
    /// assert_eq!(chain, ["fr-CA", "fr", "en"]);
    /// # Ok::<_, laravel_localization::LocalizationError>(())
    /// ```
    #[must_use]
    pub fn chain(&self, locale: &Locale) -> Vec<Locale> {
        self.chain_of(locale).as_ref().clone()
    }

    fn chain_of(&self, locale: &Locale) -> Arc<Vec<Locale>> {
        self.0.chains.get_or_insert_with(locale, || Arc::new(self.build_chain(locale)))
    }

    fn build_chain(&self, locale: &Locale) -> Vec<Locale> {
        let mut chain: Vec<Locale> = Vec::new();
        let mut push_all = |locales: Vec<Locale>| {
            for locale in locales {
                if !chain.contains(&locale) {
                    chain.push(locale);
                }
            }
        };

        push_all(locale.chain());

        // Custom fallbacks, from the requested locale or any of its parents.
        let mut current = locale.chain().into_iter().find_map(|each| self.0.fallbacks.get(&each).cloned());
        for _ in 0..MAX_FALLBACK_STEPS {
            let Some(next) = current else { break };
            push_all(next.chain());
            current = next.chain().into_iter().find_map(|each| self.0.fallbacks.get(&each).cloned());
        }

        push_all(self.0.fallback_locale.chain());

        chain
    }

    /// Whether the key has a translation in the locale or anywhere in its fallback chain.
    #[must_use]
    pub fn has(&self, locale: &Locale, key: &str) -> bool {
        self.find(locale, key).is_some()
    }

    fn find(&self, locale: &Locale, key: &str) -> Option<(Locale, &Message)> {
        self.chain_of(locale).iter().find_map(|each| {
            let message = self.0.catalog.find(each, key)?;
            Some((each.clone(), message))
        })
    }

    /// Translates a key, filling its `:name` placeholders.
    ///
    /// A key that has no translation anywhere in the fallback chain is returned as it is, or
    /// replaced by the [missing-key handler](TranslatorBuilder::on_missing). For a plural message,
    /// this uses the `other` form; use [`choice`](Self::choice) to pick by a count.
    #[must_use]
    pub fn translate(&self, locale: &Locale, key: &str, params: impl Into<Params>) -> String {
        let params = params.into();
        match self.find(locale, key) {
            Some((_, Message::Text(text))) => substitute(text, &params, None),
            Some((_, Message::Plural(plural))) => substitute(plural.other(), &params, None),
            None => self.missing(locale, key),
        }
    }

    /// Translates a plural message, choosing the form for `count` by the language's plural rules.
    ///
    /// `:count` in the message is the count, written with the conventions of the language the
    /// message was found in (`1,234` in English, `1.234` in German), unless you give a `count` of
    /// your own. An exact form such as `=0` beats the language's rule for that number.
    ///
    /// ```
    /// use laravel_localization::{Catalog, Locale, Translator};
    ///
    /// let mut catalog = Catalog::new();
    /// catalog.add_json(&Locale::parse("en")?, None, r#"{"apples": {
    ///     "=0": "No apples", "one": ":count apple", "other": ":count apples"
    /// }}"#)?;
    /// catalog.add_json(&Locale::parse("ru")?, None, r#"{"apples": {
    ///     "one": ":count яблоко", "few": ":count яблока", "many": ":count яблок", "other": ":count яблока"
    /// }}"#)?;
    /// let translator = Translator::builder().catalog(catalog).build();
    /// let en = Locale::parse("en")?;
    /// let ru = Locale::parse("ru")?;
    ///
    /// assert_eq!(translator.choice(&en, "apples", 0, ()), "No apples");
    /// assert_eq!(translator.choice(&en, "apples", 1, ()), "1 apple");
    /// assert_eq!(translator.choice(&en, "apples", 1234, ()), "1,234 apples");
    /// assert_eq!(translator.choice(&ru, "apples", 2, ()), "2 яблока");
    /// assert_eq!(translator.choice(&ru, "apples", 5, ()), "5 яблок");
    /// assert_eq!(translator.choice(&ru, "apples", 21, ()), "21 яблоко");
    /// # Ok::<_, laravel_localization::LocalizationError>(())
    /// ```
    #[must_use]
    pub fn choice(&self, locale: &Locale, key: &str, count: impl Into<Count>, params: impl Into<Params>) -> String {
        let (count, params) = (count.into(), params.into());
        let Some((found, message)) = self.find(locale, key) else {
            return self.missing(locale, key);
        };

        // The number is written in the requested locale when it is the same language as the text, so
        // `de-CH` gets `1'234` even though the text came from `de`. A different language's text, such
        // as an English fallback, keeps its own conventions.
        let number_locale = if locale.language() == found.language() { locale } else { &found };
        let formatted = self.format_number(number_locale, &count);
        let fallback = Some(("count", formatted.as_str()));
        match message {
            Message::Text(text) => substitute(text, &params, fallback),
            Message::Plural(plural) => {
                let category = self.plural_category(&found, &count);
                substitute(plural.select(category, count.integer()), &params, fallback)
            }
        }
    }

    /// The plural category a count falls in for a locale's language: `one`, `few`, `other`, and so on.
    ///
    /// ```
    /// use laravel_localization::{Locale, Translator};
    /// use icu_plurals::PluralCategory;
    ///
    /// let translator = Translator::builder().build();
    /// let arabic = Locale::parse("ar")?;
    /// assert_eq!(translator.plural_category(&arabic, &0.into()), PluralCategory::Zero);
    /// assert_eq!(translator.plural_category(&arabic, &2.into()), PluralCategory::Two);
    /// assert_eq!(translator.plural_category(&arabic, &11.into()), PluralCategory::Many);
    /// # Ok::<_, laravel_localization::LocalizationError>(())
    /// ```
    #[must_use]
    pub fn plural_category(&self, locale: &Locale, count: &Count) -> PluralCategory {
        // A language ICU has no rules for gets the plain `other` form, rather than an error.
        let rules = self
            .0
            .plural_rules
            .get_or_insert_with(locale, || PluralRules::try_new_cardinal(locale.icu().into()).ok().map(Arc::new));

        rules.map_or(PluralCategory::Other, |rules| rules.category_for(&count.0))
    }

    /// Writes a number with a locale's conventions: grouping, the decimal separator, and digits.
    ///
    /// ```
    /// use laravel_localization::{Locale, Translator};
    ///
    /// let translator = Translator::builder().build();
    /// let number = "1234567.891".parse()?;
    /// assert_eq!(translator.number(&Locale::parse("en")?, &number), "1,234,567.891");
    /// assert_eq!(translator.number(&Locale::parse("de")?, &number), "1.234.567,891");
    /// assert_eq!(translator.number(&Locale::parse("en-IN")?, &number), "12,34,567.891");
    /// assert_eq!(translator.number(&Locale::parse("de-CH")?, &number), "1'234'567.891");
    /// # Ok::<_, laravel_localization::LocalizationError>(())
    /// ```
    #[must_use]
    pub fn number(&self, locale: &Locale, number: &Count) -> String {
        self.format_number(locale, number)
    }

    fn format_number(&self, locale: &Locale, number: &Count) -> String {
        let formatter = self.0.number_formats.get_or_insert_with(locale, || {
            DecimalFormatter::try_new(locale.icu().into(), Default::default()).ok().map(Arc::new)
        });

        formatter.map_or_else(|| number.to_string(), |formatter| formatter.format_to_string(&number.0))
    }

    /// The text of the first of `keys` that is translated, looking through the locale's fallback
    /// chain, and the locale it was found in.
    pub(crate) fn find_text(&self, locale: &Locale, keys: &[String]) -> Option<(Locale, &str)> {
        self.chain_of(locale).iter().find_map(|each| match self.0.catalog.find_first(each, keys)? {
            Message::Text(text) => Some((each.clone(), text.as_str())),
            Message::Plural(_) => None,
        })
    }

    fn missing(&self, locale: &Locale, key: &str) -> String {
        self.0.on_missing.as_ref().and_then(|handler| handler(locale, key)).unwrap_or_else(|| key.to_owned())
    }

    /// Every translation for a locale, with fallbacks applied, as a nested JSON object: dotted keys
    /// become nested groups, and plural messages stay objects of their forms.
    ///
    /// Give `groups` to limit the result to keys under those prefixes, such as `["messages"]`;
    /// an empty list means everything. This is what a single-page app needs to translate on the
    /// client, such as through Inertia.
    ///
    /// ```
    /// use laravel_localization::{Catalog, Locale, Translator};
    /// use serde_json::json;
    ///
    /// let mut catalog = Catalog::new();
    /// catalog.add_json(&Locale::parse("en")?, Some("messages"), r#"{"hi": "Hello", "nav": {"home": "Home"}}"#)?;
    /// let translator = Translator::builder().catalog(catalog).build();
    ///
    /// let all = translator.export(&Locale::parse("en")?, &[]);
    /// assert_eq!(all, json!({"messages": {"hi": "Hello", "nav": {"home": "Home"}}}));
    /// # Ok::<_, laravel_localization::LocalizationError>(())
    /// ```
    #[must_use]
    pub fn export(&self, locale: &Locale, groups: &[&str]) -> Value {
        // Least specific first, so a more specific locale overwrites it.
        let mut flat: HashMap<String, Value> = HashMap::new();
        for each in self.chain(locale).into_iter().rev() {
            for (key, message) in self.0.catalog.entries(&each) {
                if groups.is_empty()
                    || groups.iter().any(|group| key == *group || key.starts_with(&format!("{group}.")))
                {
                    flat.insert(key.to_owned(), message.to_json());
                }
            }
        }

        let mut keys: Vec<_> = flat.keys().cloned().collect();
        keys.sort();

        let mut root = Map::new();
        for key in keys {
            insert_nested(&mut root, &key, flat[&key].clone());
        }

        Value::Object(root)
    }
}

/// Puts `value` at a dotted path of nested objects. A path that runs into a message is skipped.
fn insert_nested(root: &mut Map<String, Value>, key: &str, value: Value) {
    let mut segments: Vec<&str> = key.split('.').collect();
    let Some(last) = segments.pop() else { return };

    let mut node = root;
    for segment in segments {
        let entry = node.entry(segment.to_owned()).or_insert_with(|| Value::Object(Map::new()));
        match entry {
            Value::Object(map) => node = map,
            _ => return,
        }
    }
    node.insert(last.to_owned(), value);
}

impl std::fmt::Debug for Translator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Translator")
            .field("default_locale", &self.0.default_locale)
            .field("fallback_locale", &self.0.fallback_locale)
            .field("locales", &self.locales())
            .finish_non_exhaustive()
    }
}

/// Builds a [`Translator`].
#[derive(Default)]
pub struct TranslatorBuilder {
    catalog: Catalog,
    default_locale: Option<Locale>,
    fallback_locale: Option<Locale>,
    fallbacks: HashMap<Locale, Locale>,
    on_missing: Option<MissingHandler>,
}

impl TranslatorBuilder {
    /// Uses this catalog, replacing any added so far.
    #[must_use]
    pub fn catalog(mut self, catalog: Catalog) -> Self {
        self.catalog = catalog;
        self
    }

    /// Adds the translations that ship with this package: the framework's validation messages in
    /// English, Spanish, French, and German. They go under whatever you add afterwards.
    #[must_use]
    pub fn bundled(mut self) -> Self {
        let mut catalog = Catalog::bundled();
        let existing = std::mem::take(&mut self.catalog);
        catalog.append(existing);
        self.catalog = catalog;
        self
    }

    /// Adds a `lang` directory on top of what is already there.
    ///
    /// # Errors
    ///
    /// When the directory or a file in it can't be read or isn't valid. See
    /// [`Catalog::add_directory`].
    pub fn directory(mut self, path: impl AsRef<Path>) -> Result<Self> {
        self.catalog.add_directory(path)?;
        Ok(self)
    }

    /// The locale used when a request doesn't name one. Defaults to `en`.
    #[must_use]
    pub fn default_locale(mut self, locale: Locale) -> Self {
        self.default_locale = Some(locale);
        self
    }

    /// The locale tried last when a key is missing. Defaults to `en`.
    #[must_use]
    pub fn fallback_locale(mut self, locale: Locale) -> Self {
        self.fallback_locale = Some(locale);
        self
    }

    /// When a key is missing in `from` (and its parents), try `to` next. For example, Brazilian
    /// Portuguese can fall back to European Portuguese before English.
    #[must_use]
    pub fn fallback(mut self, from: Locale, to: Locale) -> Self {
        self.fallbacks.insert(from, to);
        self
    }

    /// Decides what a missing key becomes. Return `None` to leave the key as it is. Use it to log
    /// untranslated keys, or to mark them while you develop.
    #[must_use]
    pub fn on_missing(mut self, handler: impl Fn(&Locale, &str) -> Option<String> + Send + Sync + 'static) -> Self {
        self.on_missing = Some(Arc::new(handler));
        self
    }

    /// Builds the translator.
    #[must_use]
    pub fn build(self) -> Translator {
        let default_locale = self.default_locale.unwrap_or_else(Locale::english);
        let fallback_locale = self.fallback_locale.unwrap_or_else(Locale::english);

        Translator(Arc::new(Inner {
            catalog: self.catalog,
            default_locale,
            fallback_locale,
            fallbacks: self.fallbacks,
            on_missing: self.on_missing,
            chains: Cache::new(),
            plural_rules: Cache::new(),
            number_formats: Cache::new(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_translator_can_be_shared_between_threads() {
        fn assert_send_sync<T: Send + Sync + 'static>() {}
        assert_send_sync::<Translator>();
        assert_send_sync::<crate::ValidationTranslator>();
        assert_send_sync::<crate::DetectLocale>();
        assert_send_sync::<crate::Detector>();
        assert_send_sync::<crate::Scope>();
    }

    #[test]
    fn the_caches_stay_bounded() {
        let translator = Translator::builder().build();
        let count = crate::Count::from(2);

        // More locales than the cache holds, each used once, then the first again.
        let languages: Vec<Locale> = (0..MAX_CACHED_LOCALES + 40)
            .map(|index| {
                let first = char::from(b'a' + u8::try_from(index / 26 % 26).unwrap());
                let second = char::from(b'a' + u8::try_from(index % 26).unwrap());
                Locale::parse(&format!("{first}{second}")).unwrap()
            })
            .collect();
        for locale in &languages {
            let _ = translator.plural_category(locale, &count);
            let _ = translator.number(locale, &count);
            let _ = translator.chain(locale);
        }

        assert!(translator.0.plural_rules.0.lock().unwrap().len() <= MAX_CACHED_LOCALES);
        assert!(translator.0.number_formats.0.lock().unwrap().len() <= MAX_CACHED_LOCALES);
        assert!(translator.0.chains.0.lock().unwrap().len() <= MAX_CACHED_LOCALES);
        // And it still answers correctly after being emptied.
        assert_eq!(
            translator.plural_category(&Locale::parse("en").unwrap(), &crate::Count::from(1)),
            PluralCategory::One
        );
    }
}
