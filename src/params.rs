use std::fmt::Display;

/// The values that fill a translation's placeholders.
///
/// A placeholder is a colon and a name, such as `:name`. For a value named `name`, `:name` is the
/// value as given, `:Name` is the value with its first letter capitalised, and `:NAME` is the value
/// in capitals, as in Laravel.
///
/// ```
/// use laravel_localization::Params;
///
/// let params = Params::new().with("name", "ada").with("count", 3);
/// assert_eq!(params.get("name"), Some("ada"));
/// assert_eq!(params.get("count"), Some("3"));
///
/// // Or from an array.
/// let params = Params::from([("name", "ada")]);
/// assert_eq!(params.get("name"), Some("ada"));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Params(Vec<(String, String)>);

impl Params {
    /// No values.
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Adds a value. When the same name is added twice, the first one is used.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, value: impl Display) -> Self {
        self.insert(name, value);
        self
    }

    /// Adds a value. When the same name is added twice, the first one is used.
    pub fn insert(&mut self, name: impl Into<String>, value: impl Display) -> &mut Self {
        self.0.push((name.into(), value.to_string()));
        self
    }

    /// The value for a name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    /// Whether there are no values.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<K: Into<String>, V: Display, const N: usize> From<[(K, V); N]> for Params {
    fn from(values: [(K, V); N]) -> Self {
        values.into_iter().fold(Self::new(), |params, (name, value)| params.with(name, value))
    }
}

impl From<()> for Params {
    fn from((): ()) -> Self {
        Self::new()
    }
}

impl<K: Into<String>, V: Display> From<Vec<(K, V)>> for Params {
    fn from(values: Vec<(K, V)>) -> Self {
        values.into_iter().collect()
    }
}

impl<K: Into<String>, V: Display> FromIterator<(K, V)> for Params {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(values: I) -> Self {
        values.into_iter().fold(Self::new(), |params, (name, value)| params.with(name, value))
    }
}

impl From<&Self> for Params {
    fn from(params: &Self) -> Self {
        params.clone()
    }
}

/// Replaces `:name` placeholders in `template`.
///
/// It scans the template once, so a value that happens to contain `:something` is never expanded
/// again. A placeholder that has no value stays as written, so `Time: 10:30` is untouched.
pub(crate) fn substitute(template: &str, params: &Params, fallback: Option<(&str, &str)>) -> String {
    let lookup = |name: &str| -> Option<String> {
        let value = |wanted: &str| {
            params.get(wanted).or_else(|| fallback.filter(|(key, _)| *key == wanted).map(|(_, value)| value))
        };

        if let Some(found) = value(name) {
            return Some(found.to_owned());
        }
        let lowered = name.to_lowercase();
        if lowered == name {
            return None;
        }
        // `:NAME` is the value in capitals; `:Name` is the value with a capital first letter.
        if name == name.to_uppercase() {
            return value(&lowered).map(str::to_uppercase);
        }
        let mut characters = name.chars();
        let first = characters.next()?;
        if first.is_uppercase()
            && characters.as_str() == &lowered[first.to_lowercase().map(char::len_utf8).sum::<usize>()..]
        {
            return value(&lowered).map(capitalise);
        }

        None
    };

    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(colon) = rest.find(':') {
        output.push_str(&rest[..colon]);
        rest = &rest[colon + 1..];

        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len());
        let name = &rest[..end];
        match (!name.is_empty()).then(|| lookup(name)).flatten() {
            Some(value) => output.push_str(&value),
            None => {
                output.push(':');
                output.push_str(name);
            }
        }
        rest = &rest[end..];
    }
    output.push_str(rest);

    output
}

pub(crate) fn capitalise(text: &str) -> String {
    let mut characters = text.chars();
    characters.next().map_or_else(String::new, |first| first.to_uppercase().collect::<String>() + characters.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(template: &str, params: &[(&str, &str)]) -> String {
        substitute(template, &params.iter().copied().collect(), None)
    }

    #[test]
    fn fills_named_placeholders() {
        assert_eq!(fill("Hello, :name!", &[("name", "Ada")]), "Hello, Ada!");
        assert_eq!(fill(":a and :b", &[("a", "1"), ("b", "2")]), "1 and 2");
        assert_eq!(fill(":name:name", &[("name", "x")]), "xx");
        assert_eq!(fill("no placeholders", &[("name", "x")]), "no placeholders");
        assert_eq!(fill("", &[]), "");
    }

    #[test]
    fn supports_capitalised_and_uppercase_forms() {
        let params = [("name", "ada lovelace")];
        assert_eq!(fill(":name", &params), "ada lovelace");
        assert_eq!(fill(":Name", &params), "Ada lovelace");
        assert_eq!(fill(":NAME", &params), "ADA LOVELACE");
        // An exact name beats a derived form.
        assert_eq!(fill(":Name", &[("name", "a"), ("Name", "exact")]), "exact");
        // Mixed case that is neither form is left alone.
        assert_eq!(fill(":nAme", &params), ":nAme");
        assert_eq!(fill(":NAme", &params), ":NAme");
    }

    #[test]
    fn handles_non_ascii_values_and_names() {
        assert_eq!(fill(":Name", &[("name", "élodie")]), "Élodie");
        assert_eq!(fill(":NAME", &[("name", "straße")]), "STRASSE");
        assert_eq!(fill("Salut :name", &[("name", "Zoë")]), "Salut Zoë");
    }

    #[test]
    fn leaves_unknown_placeholders_and_plain_colons() {
        assert_eq!(fill("Time: 10:30", &[("name", "x")]), "Time: 10:30");
        assert_eq!(fill("Hello :name", &[]), "Hello :name");
        assert_eq!(fill("a : b :", &[]), "a : b :");
        assert_eq!(fill("::name", &[("name", "x")]), ":x");
        assert_eq!(fill("see: :values.", &[("values", "a, b")]), "see: a, b.");
    }

    #[test]
    fn longer_names_are_not_confused_with_shorter_ones() {
        assert_eq!(fill(":names", &[("name", "x")]), ":names");
        assert_eq!(fill(":name_other", &[("name", "x")]), ":name_other");
        assert_eq!(fill(":name.", &[("name", "x")]), "x.");
    }

    #[test]
    fn never_expands_a_value_a_second_time() {
        assert_eq!(fill("Hi :name", &[("name", ":other"), ("other", "BAD")]), "Hi :other");
        assert_eq!(fill(":a :b", &[("a", ":b"), ("b", "two")]), ":b two");
    }

    #[test]
    fn the_first_value_for_a_name_wins() {
        let params = Params::new().with("n", "first").with("n", "second");
        assert_eq!(substitute(":n", &params, None), "first");
    }

    #[test]
    fn a_fallback_fills_only_what_the_params_do_not() {
        let params = Params::new().with("name", "Ada");
        assert_eq!(substitute(":count for :name", &params, Some(("count", "3"))), "3 for Ada");
        let params = Params::new().with("count", "7");
        assert_eq!(substitute(":count", &params, Some(("count", "3"))), "7", "the caller's value wins");
        assert_eq!(substitute(":COUNT", &Params::new(), Some(("count", "3"))), "3");
    }

    #[test]
    fn displays_any_value() {
        let params = Params::new().with("n", 42).with("pi", 3.5).with("b", true).with("c", 'x');
        assert_eq!(substitute(":n :pi :b :c", &params, None), "42 3.5 true x");
    }
}
