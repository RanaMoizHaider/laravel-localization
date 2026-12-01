use std::path::{Path, PathBuf};

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::{ApplicationBuilder, ServiceProvider};
use laravel::http::{IntoResponse, Json, Redirect, Response, StatusCode};
use laravel::validation::InvalidInput;

use crate::catalog::Catalog;
use crate::config::LocalizationConfig;
use crate::detect::{DetectLocale, Detector};
use crate::error::Result;
use crate::locale::Locale;
use crate::translator::Translator;
use crate::validation::ValidationTranslator;

/// What the provider found while it registered, so `boot` can refuse to start with a clear message.
struct Problems(Vec<String>);

/// Builds the translator and the locales an application offers from its configuration.
///
/// The locales are the ones with files in the application's `lang` directory, plus the default
/// locale. The bundled validation messages don't add locales: set
/// [`supported`](LocalizationConfig::supported) (or `APP_LOCALES`) to offer them.
pub(crate) fn build(config: &LocalizationConfig, base_path: &Path) -> Result<(Translator, Vec<Locale>)> {
    let lang =
        if config.lang_path.is_relative() { base_path.join(&config.lang_path) } else { config.lang_path.clone() };

    let mut application = Catalog::new();
    application.add_directory(&lang)?;

    let mut supported: Vec<Locale> = if config.supported.is_empty() {
        application.locales().into_iter().collect()
    } else {
        config.supported.clone()
    };
    if !supported.contains(&config.default_locale) {
        supported.insert(0, config.default_locale.clone());
    }

    let mut catalog = if config.bundled_validation { Catalog::bundled() } else { Catalog::new() };
    catalog.append(application);
    let translator = Translator::builder()
        .catalog(catalog)
        .default_locale(config.default_locale.clone())
        .fallback_locale(config.fallback_locale.clone())
        .build();

    Ok((translator, supported))
}

/// Registers translations, locale detection, and localised validation messages.
///
/// It reads the `lang` directory, installs the [`DetectLocale`] middleware for every request,
/// registers the [`Translator`] and [`Detector`] as services (take them as `Inject<Translator>`),
/// and translates the framework's validation messages. With the `minijinja` feature it also adds
/// the `t`, `tc`, `locale`, and `dir` functions and the `number` filter to views.
///
/// Use [`LocalizationExt::with_localization`] to add it.
pub struct LocalizationServiceProvider;

impl ServiceProvider for LocalizationServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.set(LocalizationConfig::from_env(env));
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<LocalizationConfig>().clone();
        let base_path: PathBuf = app.config().app.base_path.clone();

        let mut problems = config.problems().to_vec();
        let (translator, supported) = build(&config, &base_path).unwrap_or_else(|error| {
            problems.push(error.to_string());
            (Translator::builder().build(), vec![config.default_locale.clone()])
        });
        let detector = Detector::new(&config, supported);

        app.middleware().append(DetectLocale::new(translator.clone(), detector.clone(), &config));

        if config.translate_validation {
            let validation =
                ValidationTranslator::with_templates(translator.clone(), config.validation_templates.clone());
            let detector = detector.clone();
            // The same rendering the framework gives invalid input, with the messages translated: a
            // JSON request gets its 422, and a browser form gets a redirect back with the errors and
            // its input flashed. Anything else is left to the framework's own error page.
            app.errors().render::<InvalidInput, Response>(move |errors, request, status| {
                // The locale the rest of the request used. Detecting it again from the request this
                // renderer is given could differ: that request has already passed through the web
                // group, which drops the plain locale cookie.
                let locale = crate::current_locale().unwrap_or_else(|| detector.detect(request).locale);
                let translated = validation.translate(errors, &locale)?;
                if status.is_server_error() {
                    return None;
                }

                if request.expects_json() {
                    let body = serde_json::json!({ "message": translated.to_string(), "errors": translated });

                    return Some((status, Json(body)).into_response());
                }
                if status != StatusCode::UNPROCESSABLE_ENTITY || request.session().is_err() {
                    return None;
                }

                Some(Redirect::back().with_errors(&translated).with_input(request).into_response())
            });
        }

        #[cfg(feature = "minijinja")]
        app.views().minijinja(crate::view::register);

        app.instance(translator);
        app.instance(detector);
        app.instance(Problems(problems));
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let problems = app.resolve::<Problems>().await?;
        if problems.0.is_empty() {
            return Ok(());
        }

        Err(laravel::abort_with(500, format!("the localization settings are invalid: {}", problems.0.join("; "))))
    }
}

/// Adds localization to an application.
pub trait LocalizationExt: Sized {
    /// Registers [`LocalizationServiceProvider`] with the settings from the environment.
    #[must_use]
    fn with_localization(self) -> Self;

    /// Registers the provider and adjusts its settings. Fields you don't change keep their
    /// defaults and the environment's values.
    ///
    /// Use this *instead of* [`with_localization`](LocalizationExt::with_localization), not as well.
    ///
    /// ```ignore
    /// use laravel_localization::{LocalizationExt, Source};
    ///
    /// laravel::Application::configure()
    ///     .with_localization_config(|localization| {
    ///         localization.sources = vec![Source::Prefix, Source::Cookie];
    ///         localization.remember = false;
    ///     })
    ///     .run()
    /// ```
    #[must_use]
    fn with_localization_config(self, configure: impl FnOnce(&mut LocalizationConfig) + 'static) -> Self;
}

impl LocalizationExt for ApplicationBuilder {
    fn with_localization(self) -> Self {
        self.with_localization_config(|_| {})
    }

    fn with_localization_config(self, configure: impl FnOnce(&mut LocalizationConfig) + 'static) -> Self {
        self.with_providers(|providers| {
            providers.add(LocalizationServiceProvider);
        })
        .with_config(move |config, _| configure(config.section_mut::<LocalizationConfig>()))
    }
}
