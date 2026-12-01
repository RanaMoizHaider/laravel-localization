use std::path::PathBuf;

use laravel::config::Env;

use crate::locale::Locale;

/// Where the locale of a request can come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// The first segment of the URL path, such as `/fr/about`. Only a supported locale counts.
    Prefix,
    /// A query parameter, such as `?lang=fr`. See [`LocalizationConfig::query_parameter`].
    Query,
    /// A cookie. See [`LocalizationConfig::cookie`].
    Cookie,
    /// The browser's `Accept-Language` header.
    AcceptLanguage,
}

/// The settings of the localization package.
///
/// | Field | Variable | Default |
/// | --- | --- | --- |
/// | `default_locale` | `APP_LOCALE` | `en` |
/// | `fallback_locale` | `APP_FALLBACK_LOCALE` | `en` |
/// | `supported` | `APP_LOCALES`, such as `en,fr,pt-BR` | every locale with translations |
/// | `lang_path` | `LANG_PATH` | `lang` |
///
/// Set the rest in code with [`LocalizationExt::with_localization_config`](crate::LocalizationExt::with_localization_config).
#[derive(Clone, Debug)]
pub struct LocalizationConfig {
    /// The locale used when a request doesn't name a supported one.
    pub default_locale: Locale,
    /// The locale tried last when a key is missing.
    pub fallback_locale: Locale,
    /// The locales the application offers, most preferred first. Empty means every locale that has
    /// translations, plus the default.
    pub supported: Vec<Locale>,
    /// The translation directory. A relative path is resolved against the application's base path.
    pub lang_path: PathBuf,
    /// Where to look for a request's locale, in order. The default is the URL prefix, the query
    /// parameter, the cookie, and the `Accept-Language` header.
    pub sources: Vec<Source>,
    /// The query parameter that names a locale. Defaults to `lang`.
    pub query_parameter: String,
    /// The cookie that remembers a locale. Defaults to `locale`.
    pub cookie: String,
    /// Whether to set the cookie when a request chose its locale with the URL prefix or the query
    /// parameter, so the next visit remembers it. Defaults to `true`.
    pub remember: bool,
    /// Whether to load the validation messages that ship with this package. Defaults to `true`.
    pub bundled_validation: bool,
    /// Whether to translate the framework's validation messages. Defaults to `true`.
    pub translate_validation: bool,
    /// English messages from your own validation rules, as `(rule name, template)`, so they can be
    /// translated too. See [`add_validation_template`](Self::add_validation_template).
    pub validation_templates: Vec<(String, String)>,
    /// Problems found in the environment, such as an `APP_LOCALE` that isn't a locale. The provider
    /// refuses to boot when this isn't empty, and says what is wrong.
    pub(crate) problems: Vec<String>,
}

impl Default for LocalizationConfig {
    fn default() -> Self {
        Self {
            default_locale: Locale::english(),
            fallback_locale: Locale::english(),
            supported: Vec::new(),
            lang_path: PathBuf::from("lang"),
            sources: vec![Source::Prefix, Source::Query, Source::Cookie, Source::AcceptLanguage],
            query_parameter: "lang".to_owned(),
            cookie: "locale".to_owned(),
            remember: true,
            bundled_validation: true,
            translate_validation: true,
            validation_templates: Vec::new(),
            problems: Vec::new(),
        }
    }
}

impl LocalizationConfig {
    /// The defaults, with the `APP_LOCALE`, `APP_FALLBACK_LOCALE`, `APP_LOCALES`, and `LANG_PATH`
    /// variables applied.
    #[must_use]
    pub fn from_env(env: &Env) -> Self {
        let mut config = Self::default();

        let mut locale = |variable: &str| -> Option<Locale> {
            let value = env.get::<String>(variable)?;
            match Locale::parse(&value) {
                Ok(locale) => Some(locale),
                Err(_) => {
                    config
                        .problems
                        .push(format!("{variable} is `{value}`, which is not a locale such as `en` or `pt-BR`"));
                    None
                }
            }
        };
        let default_locale = locale("APP_LOCALE");
        let fallback_locale = locale("APP_FALLBACK_LOCALE");
        if let Some(locale) = default_locale {
            config.default_locale = locale;
        }
        if let Some(locale) = fallback_locale {
            config.fallback_locale = locale;
        }

        if let Some(list) = env.get::<String>("APP_LOCALES") {
            for tag in list.split(',').map(str::trim).filter(|tag| !tag.is_empty()) {
                match Locale::parse(tag) {
                    Ok(locale) => config.supported.push(locale),
                    Err(_) => config
                        .problems
                        .push(format!("APP_LOCALES lists `{tag}`, which is not a locale such as `en` or `pt-BR`")),
                }
            }
        }
        if let Some(path) = env.get::<String>("LANG_PATH") {
            config.lang_path = PathBuf::from(path);
        }

        config
    }

    /// Teaches the validation translator the English message of one of your own rules, such as
    /// `"The :attribute field must not contain spaces."`. Put its translations under
    /// `validation.<name>` in your language files.
    pub fn add_validation_template(&mut self, name: impl Into<String>, english: impl Into<String>) -> &mut Self {
        self.validation_templates.push((name.into(), english.into()));
        self
    }

    /// The problems found in the environment: an empty list when it is fine.
    #[must_use]
    pub fn problems(&self) -> &[String] {
        &self.problems
    }
}
