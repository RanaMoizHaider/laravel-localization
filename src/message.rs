use icu_plurals::PluralCategory;
use serde_json::{Map, Value};

/// A translated message: plain text, or one text per plural category.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Message {
    Text(String),
    Plural(Plural),
}

/// The forms of a plural message: one per CLDR category, and exact counts such as `=0`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Plural {
    forms: [Option<String>; 6],
    exact: Vec<(i64, String)>,
}

const CATEGORIES: [(&str, PluralCategory); 6] = [
    ("zero", PluralCategory::Zero),
    ("one", PluralCategory::One),
    ("two", PluralCategory::Two),
    ("few", PluralCategory::Few),
    ("many", PluralCategory::Many),
    ("other", PluralCategory::Other),
];

const fn index(category: PluralCategory) -> usize {
    category as usize
}

impl Plural {
    /// The text to use: an exact count (`=0`, `=1`) beats the category, and `other` is the fallback
    /// every plural message has.
    pub(crate) fn select(&self, category: PluralCategory, exact: Option<i64>) -> &str {
        if let Some(count) = exact
            && let Some((_, text)) = self.exact.iter().find(|(wanted, _)| *wanted == count)
        {
            return text;
        }

        self.forms[index(category)]
            .as_deref()
            .or(self.forms[index(PluralCategory::Other)].as_deref())
            .unwrap_or_default()
    }

    /// The text for `other`, used when there is no count to choose by.
    pub(crate) fn other(&self) -> &str {
        self.forms[index(PluralCategory::Other)].as_deref().unwrap_or_default()
    }
}

impl Message {
    /// Reads a message from a JSON value, or `None` when the value is a group of messages or
    /// something that isn't a message at all.
    pub(crate) fn parse(value: &Value) -> Option<Self> {
        match value {
            Value::String(text) => Some(Self::Text(text.clone())),
            Value::Object(map) => Plural::parse(map).map(Self::Plural),
            _ => None,
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        match self {
            Self::Text(text) => Value::String(text.clone()),
            Self::Plural(plural) => {
                let mut map = Map::new();
                for (name, category) in CATEGORIES {
                    if let Some(text) = &plural.forms[index(category)] {
                        map.insert(name.to_owned(), Value::String(text.clone()));
                    }
                }
                for (count, text) in &plural.exact {
                    map.insert(format!("={count}"), Value::String(text.clone()));
                }

                Value::Object(map)
            }
        }
    }
}

impl Plural {
    /// An object is a plural message when every key is a plural category or `=N`, every value is
    /// text, and it has an `other` form. Anything else is a group of messages.
    fn parse(map: &Map<String, Value>) -> Option<Self> {
        let mut plural = Self::default();

        for (key, value) in map {
            let text = value.as_str()?;
            if let Some((_, category)) = CATEGORIES.iter().find(|(name, _)| name == key) {
                plural.forms[index(*category)] = Some(text.to_owned());
            } else {
                let count = key.strip_prefix('=')?;
                if count.is_empty() || !count.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                plural.exact.push((count.parse().ok()?, text.to_owned()));
            }
        }

        plural.forms[index(PluralCategory::Other)].is_some().then_some(plural)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn parse(value: Value) -> Option<Message> {
        Message::parse(&value)
    }

    #[test]
    fn text_is_a_message() {
        assert_eq!(parse(json!("Hello")), Some(Message::Text("Hello".into())));
        assert_eq!(parse(json!("")), Some(Message::Text(String::new())));
    }

    #[test]
    fn an_object_of_categories_with_other_is_plural() {
        let plural = parse(json!({"one": ":count apple", "other": ":count apples"})).unwrap();
        let Message::Plural(plural) = plural else { panic!("expected a plural message") };

        assert_eq!(plural.select(PluralCategory::One, None), ":count apple");
        assert_eq!(plural.select(PluralCategory::Other, None), ":count apples");
        assert_eq!(plural.select(PluralCategory::Few, None), ":count apples", "a missing form falls back to other");
        assert_eq!(plural.other(), ":count apples");
    }

    #[test]
    fn exact_counts_beat_categories() {
        let message = parse(json!({"=0": "No apples", "=1": "One apple", "one": "never", "other": ":count apples"}));
        let Some(Message::Plural(plural)) = message else { panic!("expected a plural message") };

        assert_eq!(plural.select(PluralCategory::Other, Some(0)), "No apples");
        assert_eq!(plural.select(PluralCategory::One, Some(1)), "One apple");
        assert_eq!(plural.select(PluralCategory::Other, Some(7)), ":count apples");
        assert_eq!(plural.select(PluralCategory::One, None), "never", "no exact count, so the category decides");
    }

    #[test]
    fn everything_else_is_a_group_or_invalid() {
        // No `other`: not a plural message, so it is a group (and groups aren't messages).
        assert_eq!(parse(json!({"one": "x"})), None);
        // A key that isn't a category.
        assert_eq!(parse(json!({"other": "x", "title": "y"})), None);
        assert_eq!(parse(json!({"other": "x", "=": "y"})), None);
        assert_eq!(parse(json!({"other": "x", "=a": "y"})), None);
        assert_eq!(parse(json!({"other": "x", "=-1": "y"})), None);
        // A value that isn't text.
        assert_eq!(parse(json!({"other": 5})), None);
        assert_eq!(parse(json!({"other": {"nested": "x"}})), None);
        // Not objects or text.
        assert_eq!(parse(json!(5)), None);
        assert_eq!(parse(json!(null)), None);
        assert_eq!(parse(json!(["a"])), None);
        assert_eq!(parse(json!({})), None);
    }

    #[test]
    fn a_huge_exact_count_is_not_a_plural_key() {
        assert_eq!(parse(json!({"other": "x", "=99999999999999999999999": "y"})), None);
    }

    #[test]
    fn messages_round_trip_through_json() {
        let value = json!({"=0": "None", "one": "One", "other": "Many"});
        assert_eq!(parse(value.clone()).unwrap().to_json(), value);
        assert_eq!(parse(json!("Hi")).unwrap().to_json(), json!("Hi"));
    }
}
