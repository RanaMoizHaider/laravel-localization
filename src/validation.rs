//! Translating the framework's validation messages.
//!
//! The framework words its validation messages in English and keeps no rule names with them once an
//! error is built, so there is nothing to look a translation up by. This module works backwards:
//! it knows the English template of every built-in rule, recognises which one produced a message,
//! takes the values out of it, and writes the message again from a translated template.
//!
//! A message that doesn't match a known template, such as one your application wrote, is left alone.

use std::sync::Arc;

use laravel::validation::InvalidInput;

use crate::locale::Locale;
use crate::params::{Params, substitute};
use crate::translator::Translator;

/// The English templates of the framework's rules, and of `laravel-money`'s.
const ENGLISH: &str = include_str!("../resources/lang/en/validation.json");

/// Rules that have exactly the same English text as another. Their translations are shared, but a
/// translation file can use any of the names.
const ALIASES: &[(&str, &[&str])] =
    &[("date", &["datetime"]), ("regex", &["not_regex"]), ("one_of", &["not_one_of", "selected", "exists"])];

/// Rules whose `:values` are names of other fields, so they are translated as field names.
const FIELD_LISTS: &[&str] = &[
    "required_with",
    "required_with_all",
    "required_without",
    "required_without_all",
    "present_with",
    "present_with_all",
    "missing_with",
    "missing_with_all",
];

/// The longest message that is matched. Validation messages are a sentence.
const MAX_MESSAGE_LENGTH: usize = 1000;

/// The most steps one template may take to match one message. A field's name is part of its message
/// and comes from the request, so a crafted name must not be able to make matching expensive. A real
/// message takes a handful of steps; running out means "not a message we know", which is safe.
const MAX_MATCH_STEPS: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Literal(String),
    Hole(String),
}

/// One English template, split into its fixed text and its `:placeholders`.
#[derive(Clone, Debug)]
struct Matcher {
    /// The rule's name, and the names that share its text.
    keys: Vec<String>,
    /// The English text, which the tests compare against.
    #[allow(dead_code)]
    template: String,
    pieces: Vec<Piece>,
    /// How much fixed text there is: a template with more of it is more specific.
    specificity: usize,
}

impl Matcher {
    fn new(key: &str, template: &str) -> Self {
        let mut keys = vec![key.to_owned()];
        if let Some((_, aliases)) = ALIASES.iter().find(|(name, _)| *name == key) {
            keys.extend(aliases.iter().map(|alias| (*alias).to_owned()));
        }

        let mut pieces = Vec::new();
        let mut literal = String::new();
        let mut rest = template;
        while let Some(colon) = rest.find(':') {
            literal.push_str(&rest[..colon]);
            rest = &rest[colon + 1..];
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len());
            if end == 0 {
                literal.push(':');
                continue;
            }
            if !literal.is_empty() {
                pieces.push(Piece::Literal(std::mem::take(&mut literal)));
            }
            pieces.push(Piece::Hole(rest[..end].to_owned()));
            rest = &rest[end..];
        }
        literal.push_str(rest);
        if !literal.is_empty() {
            pieces.push(Piece::Literal(literal));
        }

        let specificity = pieces
            .iter()
            .map(|piece| match piece {
                Piece::Literal(text) => text.len(),
                Piece::Hole(_) => 0,
            })
            .sum();

        Self { keys, template: template.to_owned(), pieces, specificity }
    }

    /// The values of the placeholders, when `message` is this template filled in.
    fn capture(&self, message: &str) -> Option<Vec<(String, String)>> {
        let mut captured = Vec::new();
        let mut budget = MAX_MATCH_STEPS;
        match_pieces(&self.pieces, message, &mut captured, &mut budget).then_some(captured)
    }

    /// Like [`capture`](Self::capture), but with `:attribute` already known to be `attribute`. That
    /// leaves one placeholder fewer to search for, and a field name can't be mistaken for fixed text.
    fn capture_with_attribute(&self, message: &str, attribute: &str) -> Option<Vec<(String, String)>> {
        if !self.pieces.contains(&Piece::Hole("attribute".to_owned())) {
            return None;
        }
        let pieces = self.pieces.iter().fold(Vec::<Piece>::new(), |mut pieces, piece| {
            let text = match piece {
                Piece::Hole(name) if name == "attribute" => attribute,
                Piece::Literal(text) => text,
                hole => {
                    pieces.push(hole.clone());
                    return pieces;
                }
            };
            match pieces.last_mut() {
                Some(Piece::Literal(last)) => last.push_str(text),
                _ => pieces.push(Piece::Literal(text.to_owned())),
            }
            pieces
        });

        let mut captured = Vec::new();
        let mut budget = MAX_MATCH_STEPS;
        match_pieces(&pieces, message, &mut captured, &mut budget).then(|| {
            captured.insert(0, ("attribute".to_owned(), attribute.to_owned()));
            captured
        })
    }
}

/// Matches pieces against text. A placeholder takes the shortest non-empty text that lets the rest
/// match, and backtracks to a longer one when it has to.
fn match_pieces(pieces: &[Piece], text: &str, captured: &mut Vec<(String, String)>, budget: &mut usize) -> bool {
    if *budget == 0 {
        return false;
    }
    *budget -= 1;

    match pieces.split_first() {
        None => text.is_empty(),
        Some((Piece::Literal(literal), rest)) => {
            text.strip_prefix(literal.as_str()).is_some_and(|text| match_pieces(rest, text, captured, budget))
        }
        Some((Piece::Hole(name), rest)) => {
            let mut try_with = |value: &str, remaining: &str| {
                captured.push((name.clone(), value.to_owned()));
                if match_pieces(rest, remaining, captured, budget) {
                    return true;
                }
                captured.pop();
                false
            };

            match rest.first() {
                None => !text.is_empty() && try_with(text, ""),
                Some(Piece::Literal(next)) => text
                    .match_indices(next.as_str())
                    .filter(|(start, _)| *start > 0)
                    .any(|(start, _)| try_with(&text[..start], &text[start..])),
                // Two placeholders in a row can't be told apart: the first takes one character.
                Some(Piece::Hole(_)) => text.chars().next().is_some_and(|first| {
                    let end = first.len_utf8();
                    try_with(&text[..end], &text[end..])
                }),
            }
        }
    }
}

/// Translates the messages of an [`InvalidInput`].
///
/// ```
/// use laravel::validation::InvalidInput;
/// use laravel_localization::{Locale, Translator, ValidationTranslator};
///
/// let translator = Translator::builder().bundled().build();
/// let validation = ValidationTranslator::new(translator);
///
/// let errors = InvalidInput::new()
///     .with("email", "The email field must be a valid email address.")
///     .with("age", "The age field must be at least 18.")
///     .with("note", "A message the application wrote");
///
/// let spanish = validation.translate(&errors, &Locale::parse("es")?).expect("something changed");
/// assert_eq!(spanish.errors()["email"], ["El campo email debe ser una dirección de correo electrónico válida."]);
/// assert_eq!(spanish.errors()["age"], ["El campo age debe ser al menos 18."]);
/// assert_eq!(spanish.errors()["note"], ["A message the application wrote"]); // left alone
/// # Ok::<_, laravel_localization::LocalizationError>(())
/// ```
///
/// Field names are translated through `validation.attributes.<field>`, such as
/// `{"attributes": {"email": "correo electrónico"}}` in `lang/es/validation.json`.
#[derive(Clone)]
pub struct ValidationTranslator {
    translator: Translator,
    matchers: Arc<Vec<Matcher>>,
}

impl ValidationTranslator {
    /// A validation translator that uses the templates of the framework's rules and of
    /// `laravel-money`'s.
    ///
    /// # Panics
    ///
    /// Never in practice: the bundled template file is checked by this crate's tests.
    #[must_use]
    pub fn new(translator: Translator) -> Self {
        Self::with_templates(translator, std::iter::empty::<(&str, &str)>())
    }

    /// Like [`new`](Self::new), and also recognises the English messages of your own rules.
    ///
    /// Each template is a rule name and its English text, with `:placeholders`. The rule's
    /// translations then go under `validation.<name>` in your language files.
    #[must_use]
    pub fn with_templates<K: AsRef<str>, V: AsRef<str>>(
        translator: Translator,
        extra: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        let bundled: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(ENGLISH).expect("the bundled English templates are valid JSON");
        let mut matchers: Vec<Matcher> =
            bundled.iter().filter_map(|(key, template)| Some(Matcher::new(key, template.as_str()?))).collect();
        matchers.extend(extra.into_iter().map(|(key, template)| Matcher::new(key.as_ref(), template.as_ref())));

        Self { translator, matchers: Arc::new(matchers) }
    }

    /// The matcher for a message: the template with the most fixed text that fits it.
    ///
    /// The field's own name is tried first as the `:attribute`, written as its path or as the framework
    /// words it (`first_name` as `first name`), so a name that happens to contain a template's fixed
    /// text can't be mistaken for it. Only a message that doesn't fit that way is searched for freely.
    fn recognise<'a>(&'a self, message: &str, field: &str) -> Option<(&'a Matcher, Vec<(String, String)>)> {
        if message.len() > MAX_MESSAGE_LENGTH {
            return None;
        }

        let most_specific = |found: Vec<(&'a Matcher, Vec<(String, String)>)>| {
            found
                .into_iter()
                .max_by(|(a, _), (b, _)| a.specificity.cmp(&b.specificity).then(std::cmp::Ordering::Greater))
        };

        let names = [field.to_owned(), field.replace('_', " ")];
        let anchored: Vec<_> = self
            .matchers
            .iter()
            .filter_map(|matcher| {
                names.iter().find_map(|name| Some((matcher, matcher.capture_with_attribute(message, name)?)))
            })
            .collect();
        if let Some(found) = most_specific(anchored) {
            return Some(found);
        }

        most_specific(self.matchers.iter().filter_map(|matcher| Some((matcher, matcher.capture(message)?))).collect())
    }

    /// Translates one message for a field, or `None` when it isn't a known message or the
    /// translation reads the same.
    #[must_use]
    pub fn translate_message(&self, field: &str, message: &str, locale: &Locale) -> Option<String> {
        let (matcher, captured) = self.recognise(message, field)?;
        let (_, template) = self.translator.find_text(locale, &prefixed(&matcher.keys))?;

        let mut params = Params::new();
        for (name, value) in captured {
            let value = match name.as_str() {
                "attribute" => self.attribute(locale, field, &value),
                "other" => self.attribute(locale, &value, &value),
                "values" if matcher.keys.iter().any(|key| FIELD_LISTS.contains(&key.as_str())) => {
                    value.split(", ").map(|name| self.attribute(locale, name, name)).collect::<Vec<_>>().join(", ")
                }
                _ => value,
            };
            params.insert(name, value);
        }

        let translated = substitute(template, &params, None);
        // The English template filled in with the same values is the original, so there is nothing
        // to change when the translation is English too.
        (translated != message).then_some(translated)
    }

    /// A field's name for a locale: `validation.attributes.<field>`, then
    /// `validation.attributes.<name as the message wrote it>`, then the name as it was.
    fn attribute(&self, locale: &Locale, field: &str, written: &str) -> String {
        [field, written]
            .iter()
            .find_map(|name| {
                let key = vec![format!("validation.attributes.{name}")];
                self.translator.find_text(locale, &key).map(|(_, text)| text.to_owned())
            })
            .unwrap_or_else(|| written.to_owned())
    }

    /// Translates every recognised message of an [`InvalidInput`], keeping its order and its form
    /// name. Returns `None` when nothing changed.
    #[must_use]
    pub fn translate(&self, errors: &InvalidInput, locale: &Locale) -> Option<InvalidInput> {
        let mut changed = false;
        // `form()` reads `default` when no form was named. Leave it unnamed then, so the framework
        // still picks the form from the request's `_form` field or the validated type.
        let mut translated = InvalidInput::new();
        if errors.form() != "default" {
            translated = translated.for_form(errors.form());
        }

        for (field, messages) in errors.errors() {
            for message in messages {
                let text = match self.translate_message(field, message, locale) {
                    Some(text) => {
                        changed = true;
                        text
                    }
                    None => message.clone(),
                };
                translated.add(field.clone(), text);
            }
        }

        changed.then_some(translated)
    }
}

fn prefixed(keys: &[String]) -> Vec<String> {
    keys.iter().map(|key| format!("validation.{key}")).collect()
}

impl std::fmt::Debug for ValidationTranslator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ValidationTranslator").field("templates", &self.matchers.len()).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value};

    use super::*;

    fn english() -> Map<String, Value> {
        serde_json::from_str(ENGLISH).unwrap()
    }

    fn translator() -> ValidationTranslator {
        ValidationTranslator::new(Translator::builder().bundled().build())
    }

    fn locale(tag: &str) -> Locale {
        Locale::parse(tag).unwrap()
    }

    /// Fills a template's placeholders with values that can't be confused with its own text.
    fn fill(template: &str) -> (String, Vec<(String, String)>) {
        let matcher = Matcher::new("x", template);
        let mut message = String::new();
        let mut values = Vec::new();
        for (index, piece) in matcher.pieces.iter().enumerate() {
            match piece {
                Piece::Literal(text) => message.push_str(text),
                Piece::Hole(name) => {
                    let value = format!("VALUE{index}x");
                    message.push_str(&value);
                    values.push((name.clone(), value));
                }
            }
        }

        (message, values)
    }

    /// The property that matters most: every template is recognised as itself, with its values.
    /// If a template could be mistaken for another, a message would be translated wrongly.
    #[test]
    fn every_english_template_is_recognised_as_itself() {
        let validation = translator();
        let templates = english();
        assert!(templates.len() > 110, "the bundled file lost templates");

        for (key, template) in &templates {
            let template = template.as_str().unwrap();
            let (message, values) = fill(template);
            let (matcher, captured) =
                validation.recognise(&message, "").unwrap_or_else(|| panic!("`{key}` is not recognised: {message}"));

            // Templates that share a text share a matcher, which is the first of them.
            assert_eq!(matcher.template, template, "`{key}` was mistaken for another template: {message}");
            assert_eq!(captured, values, "`{key}` captured the wrong values");
        }
    }

    #[test]
    fn a_template_is_not_mistaken_for_a_longer_one_that_starts_alike() {
        let validation = translator();
        let key = |message: &str| validation.recognise(message, "").map(|(matcher, _)| matcher.keys[0].clone());

        assert_eq!(key("The name field is required.").as_deref(), Some("required"));
        assert_eq!(key("The name field is required when role is admin.").as_deref(), Some("required_if"));
        assert_eq!(key("The name field is required unless role is in a, b.").as_deref(), Some("required_unless"));
        assert_eq!(key("The name field must be at least 3.").as_deref(), Some("min_value"));
        assert_eq!(key("The name field must be at least 3 characters.").as_deref(), Some("min_length"));
        assert_eq!(key("The name field must have at least 3 digits.").as_deref(), Some("min_digits"));
    }

    #[test]
    fn translates_into_each_bundled_language() {
        let validation = translator();
        let message = "The email field must be a valid email address.";

        let translate = |tag: &str| validation.translate_message("email", message, &locale(tag));
        assert_eq!(
            translate("es").as_deref(),
            Some("El campo email debe ser una dirección de correo electrónico válida.")
        );
        assert_eq!(translate("fr").as_deref(), Some("Le champ email doit être une adresse e-mail valide."));
        assert_eq!(translate("de").as_deref(), Some("Das Feld email muss eine gültige E-Mail-Adresse sein."));
        assert_eq!(translate("en"), None, "English reads the same, so nothing changes");
    }

    #[test]
    fn keeps_the_values_that_were_in_the_message() {
        let validation = translator();

        let at_least = validation.translate_message("age", "The age field must be at least 18.", &locale("fr"));
        assert_eq!(at_least.as_deref(), Some("Le champ age doit être supérieur ou égal à 18."));

        let between = validation.translate_message("n", "The n field must be between 1 and 10.", &locale("de"));
        assert_eq!(between.as_deref(), Some("Das Feld n muss zwischen 1 und 10 liegen."));

        let list = validation.translate_message(
            "role",
            "The role field must start with one of the following: admin, staff.",
            &locale("es"),
        );
        assert_eq!(
            list.as_deref(),
            Some("El campo role debe comenzar con uno de los siguientes valores: admin, staff.")
        );
    }

    #[test]
    fn a_value_that_looks_like_a_placeholder_is_not_expanded() {
        let validation = translator();
        let tricky = validation.translate_message("x", "The x field must be at least :attribute.", &locale("es"));

        assert_eq!(tricky.as_deref(), Some("El campo x debe ser al menos :attribute."));
    }

    #[test]
    fn translates_field_names_through_the_attributes_group() {
        let mut catalog = crate::Catalog::bundled();
        let mut app = crate::Catalog::new();
        app.add_json(
            &locale("es"),
            Some("validation"),
            r#"{"attributes": {"email": "correo electrónico", "address": {"city": "ciudad"}, "first name": "nombre"}}"#,
        )
        .unwrap();
        catalog.append(app);
        let validation = ValidationTranslator::new(Translator::builder().catalog(catalog).build());
        let es = locale("es");

        // By the field's path.
        assert_eq!(
            validation.translate_message("email", "The email field is required.", &es).as_deref(),
            Some("El campo correo electrónico es obligatorio.")
        );
        // By a nested path.
        assert_eq!(
            validation.translate_message("address.city", "The address.city field is required.", &es).as_deref(),
            Some("El campo ciudad es obligatorio.")
        );
        // By the name the message printed, for a field whose path isn't what was printed.
        assert_eq!(
            validation.translate_message("first_name", "The first name field is required.", &es).as_deref(),
            Some("El campo nombre es obligatorio.")
        );
        // A field with no translation keeps its name.
        assert_eq!(
            validation.translate_message("phone", "The phone field is required.", &es).as_deref(),
            Some("El campo phone es obligatorio.")
        );
    }

    #[test]
    fn translates_other_fields_named_in_a_message() {
        let mut catalog = crate::Catalog::bundled();
        let mut app = crate::Catalog::new();
        app.add_json(&locale("fr"), Some("validation"), r#"{"attributes": {"password": "mot de passe"}}"#).unwrap();
        catalog.append(app);
        let validation = ValidationTranslator::new(Translator::builder().catalog(catalog).build());

        assert_eq!(
            validation.translate_message("confirm", "The confirm field must match password.", &locale("fr")).as_deref(),
            Some("Le champ confirm doit être identique à mot de passe.")
        );
        // A list of field names.
        assert_eq!(
            validation
                .translate_message("a", "The a field is required when password, b are present.", &locale("fr"))
                .as_deref(),
            Some("Le champ a est obligatoire quand mot de passe, b sont présents.")
        );
    }

    #[test]
    fn an_applications_message_is_left_alone() {
        let validation = translator();

        for message in [
            "Please choose a stronger password.",
            "The email field must be a valid email address. Contact support.",
            "",
            "The field is required.",
        ] {
            assert_eq!(validation.translate_message("x", message, &locale("fr")), None, "{message:?}");
        }
    }

    #[test]
    fn a_locale_without_that_translation_falls_back_to_the_original() {
        let validation = translator();
        // Italian has no bundled translations, so English is found, and it reads the same.
        assert_eq!(validation.translate_message("x", "The x field is required.", &locale("it")), None);
        // pt-BR has none either.
        assert_eq!(validation.translate_message("x", "The x field is required.", &locale("pt-BR")), None);
    }

    #[test]
    fn translates_a_whole_set_of_errors_and_keeps_its_form() {
        let validation = translator();
        let errors = InvalidInput::new()
            .with("email", "The email field is required.")
            .with("email", "The email field must be a valid email address.")
            .with("name", "Custom message")
            .for_form("signup");

        let translated = validation.translate(&errors, &locale("fr")).unwrap();
        assert_eq!(
            translated.errors()["email"],
            ["Le champ email est obligatoire.", "Le champ email doit être une adresse e-mail valide."]
        );
        assert_eq!(translated.errors()["name"], ["Custom message"]);
        assert_eq!(translated.form(), "signup");
        assert_eq!(translated.errors().keys().collect::<Vec<_>>(), ["email", "name"], "order is kept");

        assert!(validation.translate(&errors, &locale("en")).is_none(), "nothing to change in English");
        assert!(validation.translate(&InvalidInput::new(), &locale("fr")).is_none());
    }

    #[test]
    fn recognises_and_translates_laravel_moneys_messages() {
        let validation = translator();
        let fr = locale("fr");

        for (message, expected) in [
            ("The total field must be a valid amount of money.", "Le champ total doit être un montant valide."),
            (
                "The total field must be in one of these currencies: USD, EUR.",
                "Le champ total doit être dans l'une de ces devises : USD, EUR.",
            ),
            ("The total field must be greater than zero.", "Le champ total doit être supérieur à zéro."),
            ("The total field must not be negative.", "Le champ total ne doit pas être négatif."),
            ("The total field must have at most 2 decimal places.", "Le champ total doit avoir au plus 2 décimales."),
            ("The total field is too large.", "Le champ total est trop grand."),
            // Money's min and max are the framework's min_value and max_value, word for word.
            ("The total field must be at least $1.00.", "Le champ total doit être supérieur ou égal à $1.00."),
            (
                "The total field must not be greater than $5,000.00.",
                "Le champ total ne doit pas être supérieur à $5,000.00.",
            ),
        ] {
            assert_eq!(validation.translate_message("total", message, &fr).as_deref(), Some(expected), "{message}");
        }
    }

    #[test]
    fn an_application_can_teach_it_its_own_messages() {
        let mut catalog = crate::Catalog::bundled();
        let mut app = crate::Catalog::new();
        app.add_json(
            &locale("fr"),
            Some("validation"),
            r#"{"no_spaces": "Le champ :attribute ne doit pas contenir d'espaces."}"#,
        )
        .unwrap();
        catalog.append(app);
        let validation = ValidationTranslator::with_templates(
            Translator::builder().catalog(catalog).build(),
            [("no_spaces", "The :attribute field must not contain spaces.")],
        );

        assert_eq!(
            validation.translate_message("slug", "The slug field must not contain spaces.", &locale("fr")).as_deref(),
            Some("Le champ slug ne doit pas contenir d'espaces.")
        );
    }

    #[test]
    fn an_application_can_reword_a_built_in_message_per_language() {
        let mut catalog = crate::Catalog::bundled();
        let mut app = crate::Catalog::new();
        // Using an alias of a shared template still overrides the bundled translation.
        app.add_json(&locale("es"), Some("validation"), r#"{"exists": "Ese :attribute no existe."}"#).unwrap();
        catalog.append(app);
        let validation = ValidationTranslator::new(Translator::builder().catalog(catalog).build());

        assert_eq!(
            validation.translate_message("user", "The selected user is invalid.", &locale("es")).as_deref(),
            Some("Ese user no existe.")
        );
    }

    /// A field's name is in its message, and the name comes from the request. A name built to make
    /// matching expensive must not be able to. This feeds every template a long message that repeats
    /// the fixed text of several of them, with no length cap, so only the step budget is protecting it.
    #[test]
    fn a_crafted_message_cannot_make_matching_expensive() {
        let validation = translator();
        let repeated = " field is required when ".repeat(120);
        let crafted = format!("The a{repeated}b is c{repeated} is d{repeated} is not e.");
        assert!(crafted.len() > 8_000, "long enough to blow up without a budget: {}", crafted.len());

        let started = std::time::Instant::now();
        for _ in 0..20 {
            for matcher in validation.matchers.iter() {
                let _ = matcher.capture(&crafted);
            }
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "took {:?}", started.elapsed());

        // And through the public path, a message within the length cap.
        let short = format!("The a{0}b is c{0} is d.", " field is required when ".repeat(14));
        assert!(short.len() < MAX_MESSAGE_LENGTH, "{}", short.len());
        let started = std::time::Instant::now();
        for _ in 0..200 {
            let _ = validation.translate_message("x", &short, &locale("fr"));
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "took {:?}", started.elapsed());
    }

    #[test]
    fn a_message_that_needs_more_steps_than_the_budget_is_left_alone() {
        let matcher = Matcher::new("x", "The :attribute field is required when :other is :value.");
        let repeated = " field is required when ".repeat(60);
        let message = format!("The a{repeated}b is c{repeated}d is e.");

        // It may match or may give up, but it must finish, and a real message still matches.
        let _ = matcher.capture(&message);
        assert!(matcher.capture("The a field is required when b is c.").is_some());
    }

    #[test]
    fn overly_long_messages_are_not_matched() {
        let validation = translator();
        let long = format!("The {} field is required.", "a".repeat(MAX_MESSAGE_LENGTH));

        assert_eq!(validation.translate_message("x", &long, &locale("fr")), None);
    }

    #[test]
    fn matching_handles_adjacent_and_repeated_text() {
        let matcher = Matcher::new("x", "The :attribute field and :other must be different.");
        let captured = matcher.capture("The a field and b field and c must be different.").unwrap();
        // The shortest attribute that lets the rest match.
        assert_eq!(
            captured,
            [("attribute".to_owned(), "a".to_owned()), ("other".to_owned(), "b field and c".to_owned())]
        );

        assert!(matcher.capture("The  field and  must be different.").is_none(), "an empty placeholder is not a match");
        assert!(matcher.capture("nothing like it").is_none());
        let tail = Matcher::new("t", "Value: :value");
        assert_eq!(tail.capture("Value: 5").unwrap(), [("value".to_owned(), "5".to_owned())]);
        assert!(tail.capture("Value: ").is_none());
        let same = Matcher::new("s", ":a:b");
        assert!(same.capture("xy").is_some(), "adjacent placeholders split without panicking");
    }
}
