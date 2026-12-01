//! Sharing the locale and translations with Inertia pages.

use laravel::inertia::Props;

use crate::scope::Scope;

/// Props to share with every Inertia page: the locale, the fallback locale, the text direction, the
/// supported locales, and the translations the page needs.
///
/// Give the groups of translation keys to send, such as `["messages"]`: sending everything would put
/// every translation in every page. Plural messages are sent as objects of their forms, which a
/// client can choose from with `Intl.PluralRules`.
///
/// Call it from your `HandleInertiaRequests` middleware, which runs inside the locale middleware:
///
/// ```ignore
/// use laravel::inertia::{self, Props};
///
/// impl inertia::Middleware for HandleInertiaRequests {
///     async fn share(&self, _request: &Request) -> laravel::Result<Props> {
///         Ok(laravel_localization::inertia::shared(&["messages", "nav"]))
///     }
/// }
/// ```
///
/// The props are `locale`, `fallbackLocale`, `dir`, `locales`, and `translations`. Outside a request
/// there is no locale, so the result is empty.
#[must_use]
pub fn shared(groups: &[&str]) -> Props {
    let Some(scope) = Scope::current() else {
        return Props::new();
    };
    let translator = scope.translator();
    // The locales the application offers, not every locale that happens to have a translation: the
    // bundled validation messages cover languages the application may not offer.
    let locales: Vec<String> = scope.supported().map_or_else(
        || translator.locales().iter().map(crate::Locale::tag).collect(),
        |supported| supported.iter().map(crate::Locale::tag).collect(),
    );

    laravel::inertia::props! {
        locale => scope.locale().tag(),
        fallbackLocale => translator.fallback_locale().tag(),
        dir => if scope.locale().is_rtl() { "rtl" } else { "ltr" },
        locales => locales,
        translations => translator.export(scope.locale(), groups),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, Locale, Translator};

    fn scope(tag: &str) -> Scope {
        let mut catalog = Catalog::new();
        catalog.add_json(&Locale::parse("en").unwrap(), Some("messages"), r#"{"hi": "Hello"}"#).unwrap();
        catalog.add_json(&Locale::parse("fr").unwrap(), Some("messages"), r#"{"hi": "Bonjour"}"#).unwrap();

        Scope::new(Translator::builder().catalog(catalog).build(), Locale::parse(tag).unwrap())
    }

    #[tokio::test]
    async fn shares_the_locale_and_the_requested_translations() {
        let props = scope("fr").run(async { shared(&["messages"]) }).await;

        let mut keys: Vec<_> = props.keys().collect();
        keys.sort_unstable();
        assert_eq!(keys, ["dir", "fallbackLocale", "locale", "locales", "translations"]);
    }

    #[tokio::test]
    async fn is_empty_outside_a_request() {
        assert!(shared(&["messages"]).is_empty());
    }
}
