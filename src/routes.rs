//! Translated routes: one path per language, such as `/en/about` and `/fr/a-propos`.

use std::sync::Arc;

use laravel::config::Config;
use laravel::http::Redirect;
use laravel::routing::{Handler, Route, Router};

use crate::config::LocalizationConfig;
use crate::error::Result;
use crate::locale::Locale;
use crate::provider::build;
use crate::translator::Translator;

/// Registers a route once for each supported locale, under a locale prefix, with a translated path.
///
/// A route's path is translated segment by segment from `routes.<segment>` in your language files.
/// With `{"about": "a-propos"}` in `lang/fr/routes.json`:
///
/// | Key | `en` | `fr` |
/// | --- | --- | --- |
/// | `about` | `/en/about` | `/fr/a-propos` |
/// | `blog/{post}` | `/en/blog/{post}` | `/fr/journal/{post}` (with `"blog": "journal"`) |
/// | `` (empty) | `/en` | `/fr` |
///
/// A segment is translated like any other key, so it falls back along the locale's chain (`fr-CA`,
/// `fr`, then English), and a segment with no translation anywhere stays as written.
/// `{parameters}` are never translated. The
/// handler is cloned for each locale, and reads the locale from the URL prefix through the
/// [`DetectLocale`](crate::DetectLocale) middleware, so [`trans`](crate::trans) already speaks the
/// right language inside it.
///
/// ```ignore
/// use laravel_localization::LocalizedRoutes;
///
/// Application::configure()
///     .with_localization()
///     .with_routing(|routing, config| {
///         let localized = LocalizedRoutes::new(config).expect("the translations load");
///         routing.web(move |route| {
///             localized.get(route, "", home);
///             localized.get(route, "about", about);
///             localized.get(route, "blog/{post}", show_post);
///             route.get("/", laravel_localization::redirect_to_locale);
///         });
///     })
///     .run()
/// ```
///
/// This uses the URL prefix, so keep [`Source::Prefix`](crate::Source::Prefix) in the configured
/// sources, which it is by default.
#[derive(Clone)]
pub struct LocalizedRoutes {
    translator: Translator,
    locales: Arc<Vec<Locale>>,
}

impl LocalizedRoutes {
    /// Reads the translations and the supported locales from the application's configuration, the
    /// same way the service provider does.
    ///
    /// # Errors
    ///
    /// When a translation file can't be read or isn't valid.
    ///
    /// # Panics
    ///
    /// When the localization provider isn't registered, because the settings aren't there.
    pub fn new(config: &Config) -> Result<Self> {
        let localization = config.section::<LocalizationConfig>();
        let (translator, locales) = build(localization, &config.app.base_path)?;

        Ok(Self { translator, locales: Arc::new(locales) })
    }

    /// The locales routes are registered for.
    #[must_use]
    pub fn locales(&self) -> &[Locale] {
        &self.locales
    }

    /// The path of a route key in a locale, such as `/fr/a-propos` for `about`.
    #[must_use]
    pub fn path(&self, locale: &Locale, key: &str) -> String {
        let mut path = format!("/{}", locale.tag());
        for segment in key.split('/').filter(|segment| !segment.is_empty()) {
            path.push('/');
            if segment.starts_with('{') {
                path.push_str(segment);
            } else {
                path.push_str(&self.slug(locale, segment));
            }
        }

        path
    }

    /// A segment in a locale: `routes.<segment>` through the locale's fallback chain, or the
    /// segment itself when nothing translates it.
    fn slug(&self, locale: &Locale, segment: &str) -> String {
        let key = format!("routes.{segment}");
        let translated = self.translator.translate(locale, &key, ());

        if translated == key { segment.to_owned() } else { translated }
    }

    /// Registers a `GET` route for every locale.
    pub fn get<H, T: 'static>(&self, router: &mut Router, key: &str, handler: H)
    where
        H: Handler<T>,
    {
        self.each(router, key, handler, |router, path, handler| router.get(path, handler));
    }

    /// Registers a `POST` route for every locale.
    pub fn post<H, T: 'static>(&self, router: &mut Router, key: &str, handler: H)
    where
        H: Handler<T>,
    {
        self.each(router, key, handler, |router, path, handler| router.post(path, handler));
    }

    /// Registers a `PUT` route for every locale.
    pub fn put<H, T: 'static>(&self, router: &mut Router, key: &str, handler: H)
    where
        H: Handler<T>,
    {
        self.each(router, key, handler, |router, path, handler| router.put(path, handler));
    }

    /// Registers a `PATCH` route for every locale.
    pub fn patch<H, T: 'static>(&self, router: &mut Router, key: &str, handler: H)
    where
        H: Handler<T>,
    {
        self.each(router, key, handler, |router, path, handler| router.patch(path, handler));
    }

    /// Registers a `DELETE` route for every locale.
    pub fn delete<H, T: 'static>(&self, router: &mut Router, key: &str, handler: H)
    where
        H: Handler<T>,
    {
        self.each(router, key, handler, |router, path, handler| router.delete(path, handler));
    }

    fn each<H, T: 'static>(
        &self,
        router: &mut Router,
        key: &str,
        handler: H,
        register: impl for<'a> Fn(&'a mut Router, &'a str, H) -> &'a mut Route,
    ) where
        H: Handler<T>,
    {
        for locale in self.locales.iter() {
            register(router, &self.path(locale, key), handler.clone());
        }
    }
}

/// Redirects a request for `/` to the visitor's language: `/fr` for a French browser, or the
/// default locale's home when nothing says otherwise.
///
/// ```ignore
/// route.get("/", laravel_localization::redirect_to_locale);
/// ```
pub async fn redirect_to_locale() -> Redirect {
    Redirect::to(format!("/{}", crate::locale().tag()))
}
