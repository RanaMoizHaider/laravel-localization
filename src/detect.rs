//! Finding the locale of a request, and the middleware that applies it.

use std::sync::Arc;

use laravel::cookie::{Cookie, SameSite};
use laravel::http::{Middleware, Next, Request, Response};

use crate::config::{LocalizationConfig, Source};
use crate::locale::Locale;
use crate::negotiate::negotiate;
use crate::scope::Scope;
use crate::translator::Translator;

/// How a request's locale was chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detected {
    /// The locale to use. Always one the application supports.
    pub locale: Locale,
    /// Where it came from, or `None` when nothing named a supported locale and the default was used.
    pub source: Option<Source>,
}

/// Finds the locale of a request.
///
/// The sources are tried in order, and the first that names a *supported* locale wins:
///
/// - **Prefix**: the first path segment, such as `/fr/about`, if it is exactly a supported locale.
/// - **Query**: `?lang=fr`. It is matched like `Accept-Language`, so `?lang=fr-CA` finds `fr`.
/// - **Cookie**: the remembered choice, matched the same way.
/// - **Accept-Language**: the browser's preferences. See [`negotiate`].
///
/// When none match, the default locale is used.
#[derive(Clone, Debug)]
pub struct Detector {
    supported: Vec<Locale>,
    default: Locale,
    sources: Vec<Source>,
    query_parameter: String,
    cookie: String,
}

impl Detector {
    /// A detector for a configuration and the locales that are supported. The default locale is
    /// supported whether or not it is listed.
    #[must_use]
    pub fn new(config: &LocalizationConfig, mut supported: Vec<Locale>) -> Self {
        if !supported.contains(&config.default_locale) {
            supported.push(config.default_locale.clone());
        }

        Self {
            supported,
            default: config.default_locale.clone(),
            sources: config.sources.clone(),
            query_parameter: config.query_parameter.clone(),
            cookie: config.cookie.clone(),
        }
    }

    /// The locales that can be chosen.
    #[must_use]
    pub fn supported(&self) -> &[Locale] {
        &self.supported
    }

    /// Detects a request's locale.
    #[must_use]
    pub fn detect(&self, request: &Request) -> Detected {
        for source in &self.sources {
            let found = match source {
                Source::Prefix => self.prefix_locale(request.path()),
                Source::Query => request
                    .uri()
                    .query()
                    .and_then(|query| query_value(query, &self.query_parameter))
                    .and_then(|value| negotiate(&value, &self.supported)),
                Source::Cookie => request.cookie(&self.cookie).and_then(|value| negotiate(&value, &self.supported)),
                Source::AcceptLanguage => {
                    request.header("accept-language").and_then(|header| negotiate(header, &self.supported))
                }
            };

            if let Some(locale) = found {
                return Detected { locale, source: Some(*source) };
            }
        }

        Detected { locale: self.default.clone(), source: None }
    }

    /// Whether `Accept-Language` is one of the sources, so a response varies by it.
    #[must_use]
    pub fn uses_accept_language(&self) -> bool {
        self.sources.contains(&Source::AcceptLanguage)
    }

    /// Whether the cookie is one of the sources, so a response varies by it.
    #[must_use]
    pub fn uses_cookie(&self) -> bool {
        self.sources.contains(&Source::Cookie)
    }

    /// The supported locale named by the first path segment. The segment must be the locale's tag,
    /// in any letter case: `/fr/about` and `/FR/about` match, but `/fr.json`, `/fr_FR/x`, and `/fr@x`
    /// are other paths, not the French site.
    fn prefix_locale(&self, path: &str) -> Option<Locale> {
        let segment = path.trim_start_matches('/').split('/').next()?;

        self.supported.iter().find(|supported| supported.tag().eq_ignore_ascii_case(segment)).cloned()
    }
}

/// The value of a query parameter, without decoding: a locale tag has nothing to decode, and a value
/// that needed it isn't a locale.
fn query_value(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then(|| value.to_owned())
    })
}

/// Sets the locale of each request.
///
/// It detects the locale with a [`Detector`], runs the rest of the request inside a [`Scope`] (so
/// [`trans`](crate::trans) and [`locale`](crate::locale) work), and adds to the response:
///
/// - `Content-Language: <locale>`;
/// - `Vary: Accept-Language`, when the browser's header can decide the locale, so a cache doesn't
///   serve one language to everyone;
/// - a cookie that remembers the locale, when the request chose it with the URL prefix or the query
///   parameter and [`remember`](LocalizationConfig::remember) is on.
///
/// [`with_localization`](crate::LocalizationExt::with_localization) adds it to the application for
/// you, as global middleware.
#[derive(Clone, Debug)]
pub struct DetectLocale {
    translator: Translator,
    detector: Arc<Detector>,
    remember: bool,
    cookie: String,
}

impl DetectLocale {
    /// Middleware for a translator, detector, and configuration.
    #[must_use]
    pub fn new(translator: Translator, detector: Detector, config: &LocalizationConfig) -> Self {
        Self { translator, detector: Arc::new(detector), remember: config.remember, cookie: config.cookie.clone() }
    }
}

impl Middleware for DetectLocale {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let detected = self.detector.detect(&request);
        let current_cookie = request.cookie(&self.cookie);
        let tag = detected.locale.tag();

        let scope = Scope::new(self.translator.clone(), detected.locale.clone())
            .with_supported(self.detector.supported().to_vec());
        let mut response = scope.run(next.run(request)).await;

        // A handler that set its own `Content-Language` knows better.
        if !response.headers().contains_key("content-language")
            && let Ok(value) = laravel::http::HeaderValue::from_str(&tag)
        {
            response.headers_mut().insert("content-language", value);
        }
        // The page depends on whatever chose the locale, so a cache must not share it between visitors
        // who differ in those.
        for (used, header) in
            [(self.detector.uses_accept_language(), "Accept-Language"), (self.detector.uses_cookie(), "Cookie")]
        {
            let already = response.headers().get_all("vary").iter().any(|value| {
                value.to_str().is_ok_and(|vary| {
                    vary.split(',').any(|part| part.trim().eq_ignore_ascii_case(header) || part.trim() == "*")
                })
            });
            if used && !already {
                response.headers_mut().append("vary", laravel::http::HeaderValue::from_static(header));
            }
        }

        // Remember a choice made in the URL or the query, but not from a page that failed: a link to
        // `/fr/does-not-exist` must not change a visitor's language.
        let chose_it = matches!(detected.source, Some(Source::Prefix | Source::Query));
        let succeeded = !response.status().is_client_error() && !response.status().is_server_error();
        if self.remember && chose_it && succeeded && current_cookie.as_deref() != Some(tag.as_str()) {
            response = response
                .with_cookie(Cookie::new(self.cookie.clone(), tag).forever().path("/").same_site(SameSite::Lax));
        }

        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_query_parameter_without_decoding() {
        assert_eq!(query_value("lang=fr", "lang").as_deref(), Some("fr"));
        assert_eq!(query_value("a=1&lang=pt-BR&b=2", "lang").as_deref(), Some("pt-BR"));
        assert_eq!(query_value("a=1", "lang"), None);
        assert_eq!(query_value("language=fr", "lang"), None, "a longer name is a different parameter");
        assert_eq!(query_value("lang", "lang"), None, "no value");
        assert_eq!(query_value("", "lang"), None);
        assert_eq!(query_value("lang=fr&lang=de", "lang").as_deref(), Some("fr"), "the first one");
    }
}
