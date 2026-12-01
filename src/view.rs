//! Translation functions for MiniJinja views.

use laravel::view::minijinja::value::{Kwargs, Value, ValueKind};
use laravel::view::minijinja::{Environment, Error, ErrorKind};

use crate::count::Count;
use crate::params::Params;
use crate::scope::{Scope, locale as current};

/// Adds `t`, `tc`, `locale`, `dir`, and the `number` filter.
pub(crate) fn register(environment: &mut Environment<'static>) {
    environment.add_function("t", translate);
    environment.add_function("tc", translate_choice);
    environment.add_function("locale", || current().tag());
    environment.add_function("dir", || if current().is_rtl() { "rtl" } else { "ltr" });
    environment.add_filter("number", number);
}

fn failure(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidOperation, message.into())
}

/// The remaining keyword arguments as placeholder values.
fn params(kwargs: &Kwargs) -> Result<Params, Error> {
    let mut params = Params::new();
    for name in kwargs.args() {
        let value: Value = kwargs.get(name)?;
        match value.as_str() {
            Some(text) => params.insert(name, text),
            None => params.insert(name, &value),
        };
    }
    kwargs.assert_all_used()?;

    Ok(params)
}

/// `{{ t("messages.greeting", name="Ada") }}`
fn translate(key: String, kwargs: Kwargs) -> Result<String, Error> {
    let params = params(&kwargs)?;

    Ok(crate::trans_with(&key, params))
}

/// `{{ tc("messages.apples", 3) }}` and `{{ tc("messages.carts", count, owner="Ada") }}`
fn translate_choice(key: String, count: Value, kwargs: Kwargs) -> Result<String, Error> {
    let params = params(&kwargs)?;

    Ok(crate::trans_choice(&key, to_count(&count)?, params))
}

/// `{{ 1234567.5|number }}` writes the number with the locale's conventions. Outside a request there
/// is no locale, so the number is written as it is.
fn number(value: Value) -> Result<String, Error> {
    let count = to_count(&value)?;

    Ok(Scope::current().map_or_else(|| count.to_string(), |scope| scope.translator().number(scope.locale(), &count)))
}

/// The key serde_json uses to hand a number to a template when exact numbers are on, so a number
/// that came from a JSON value, such as a JSON column, arrives as a one-key map.
const JSON_NUMBER: &str = "$serde_json::private::Number";

/// A count from an integer, or from text that holds a number, such as `"1.5"`. A float is written
/// out as the shortest text that reads back as the same float, which is what a template shows.
fn to_count(value: &Value) -> Result<Count, Error> {
    let text = match value.kind() {
        ValueKind::Number | ValueKind::String => value.to_string(),
        ValueKind::Map => value
            .get_item(&Value::from(JSON_NUMBER))
            .ok()
            .filter(|number| !number.is_undefined())
            .map(|number| number.to_string())
            .ok_or_else(|| failure("expected a number"))?,
        _ => return Err(failure("expected a number")),
    };

    text.parse().map_err(|_| failure(format!("`{value}` is not a number a plural rule can use")))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{Catalog, Locale, Translator};

    async fn render(template: &str, locale: &str, context: serde_json::Value) -> Result<String, Error> {
        let mut catalog = Catalog::new();
        catalog
            .add_json(
                &Locale::parse("en").unwrap(),
                None,
                r#"{"hi": "Hello, :name!", "apples": {"=0": "No apples", "one": ":count apple", "other": ":count apples"}}"#,
            )
            .unwrap();
        catalog.add_json(&Locale::parse("fr").unwrap(), None, r#"{"hi": "Bonjour, :name !"}"#).unwrap();
        let translator = Translator::builder().catalog(catalog).build();

        let mut environment = Environment::new();
        register(&mut environment);
        let template = template.to_owned();
        let scope = Scope::new(translator, Locale::parse(locale).unwrap());

        scope.run(async move { environment.render_str(&template, Value::from_serialize(&context)) }).await
    }

    #[tokio::test]
    async fn t_translates_with_placeholders() {
        assert_eq!(render(r#"{{ t("hi", name="Ada") }}"#, "en", json!({})).await.unwrap(), "Hello, Ada!");
        assert_eq!(render(r#"{{ t("hi", name="Ada") }}"#, "fr", json!({})).await.unwrap(), "Bonjour, Ada !");
        assert_eq!(render(r#"{{ t("hi", name=user) }}"#, "en", json!({"user": "Bo"})).await.unwrap(), "Hello, Bo!");
        assert_eq!(render(r#"{{ t("missing") }}"#, "en", json!({})).await.unwrap(), "missing");
        assert_eq!(render(r#"{{ t("hi", name=3) }}"#, "en", json!({})).await.unwrap(), "Hello, 3!");
    }

    #[tokio::test]
    async fn tc_chooses_a_plural_form() {
        assert_eq!(render(r#"{{ tc("apples", 0) }}"#, "en", json!({})).await.unwrap(), "No apples");
        assert_eq!(render(r#"{{ tc("apples", 1) }}"#, "en", json!({})).await.unwrap(), "1 apple");
        assert_eq!(render(r#"{{ tc("apples", n) }}"#, "en", json!({"n": 1200})).await.unwrap(), "1,200 apples");
        assert_eq!(render(r#"{{ tc("apples", "1.5") }}"#, "en", json!({})).await.unwrap(), "1.5 apples");
    }

    #[tokio::test]
    async fn locale_and_direction() {
        assert_eq!(render("{{ locale() }}", "pt_br", json!({})).await.unwrap(), "pt-BR");
        assert_eq!(render("{{ dir() }}", "ar", json!({})).await.unwrap(), "rtl");
        assert_eq!(render("{{ dir() }}", "en", json!({})).await.unwrap(), "ltr");
    }

    #[tokio::test]
    async fn number_follows_the_locale() {
        assert_eq!(render("{{ 1234567.5|number }}", "en", json!({})).await.unwrap(), "1,234,567.5");
        assert_eq!(render("{{ 1234567.5|number }}", "de", json!({})).await.unwrap(), "1.234.567,5");
        assert_eq!(render("{{ n|number }}", "de", json!({"n": 1000})).await.unwrap(), "1.000");
        assert_eq!(render(r#"{{ "9876.54"|number }}"#, "fr", json!({})).await.unwrap(), "9\u{202f}876,54");
    }

    #[tokio::test]
    async fn bad_arguments_are_errors_not_panics() {
        assert!(render(r#"{{ tc("apples", "many") }}"#, "en", json!({})).await.is_err());
        assert!(render(r#"{{ tc("apples", none) }}"#, "en", json!({})).await.is_err());
        assert!(render(r#"{{ "abc"|number }}"#, "en", json!({})).await.is_err());
        assert!(render(r#"{{ [1]|number }}"#, "en", json!({})).await.is_err());
    }

    #[tokio::test]
    async fn outside_a_request_the_key_is_returned() {
        let mut environment = Environment::new();
        register(&mut environment);

        assert_eq!(environment.render_str(r#"{{ t("hi", name="x") }}"#, ()).unwrap(), "hi");
        assert_eq!(environment.render_str("{{ locale() }}", ()).unwrap(), "en");
        assert_eq!(environment.render_str("{{ 1234|number }}", ()).unwrap(), "1234", "no locale, so as it is");
    }
}
