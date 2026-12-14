# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.2.0] - 2026-12-14

### Changed

- Requires `laravel-rust` 0.3. The crate's own API is unchanged.

## [0.1.0] - 2026-12-01

First release.

### Added

- `Translator`: looks up translations by key with a fallback chain (`fr-CA`, `fr`, any custom
  fallback, then the fallback locale), fills `:name`, `:Name`, and `:NAME` placeholders in a single
  pass, and returns the key (or whatever a missing-key handler says) when nothing translates it.
- Plural messages chosen by the real CLDR plural rules of the message's language, through ICU4X:
  `one`, `few`, `many`, and the other categories, plus exact counts such as `=0`. `:count` is written
  with the language's own number conventions.
- `Catalog`: loads `lang/<locale>.json` and `lang/<locale>/<group>.json`, flattens nested groups
  into dotted keys, layers sources so an application overrides a package, and reads embedded files.
- `Locale`: BCP 47 tags that accept Laravel's `en_US` and POSIX names, with a fallback chain and
  `is_rtl`.
- `negotiate`: `Accept-Language` matching that is script-aware (`zh-TW` is served by `zh-Hant`, never
  `zh-Hans`), region-aware, honours `q` and `q=0`, and bounds hostile headers.
- `DetectLocale` middleware and `Detector`: pick the locale from the URL prefix, a query parameter,
  a cookie, or `Accept-Language`, set `Content-Language` and `Vary`, and optionally remember the
  choice in a cookie.
- `Scope`, `trans`, `trans_with`, `trans_choice`, `locale`, and the `t!` and `tc!` macros: the
  current request's locale, available anywhere inside the request, isolated between concurrent
  requests.
- `ValidationTranslator`: translates the framework's validation messages, including field names
  through `validation.attributes.*`, and leaves messages an application wrote alone. Bundled
  translations in English, Spanish, French, and German, including `laravel-money`'s messages.
- `LocalizedRoutes` and `redirect_to_locale`: one route per language with translated paths such as
  `/fr/a-propos`.
- MiniJinja functions `t`, `tc`, `locale`, and `dir`, and the `number` filter.
- `inertia::shared`, which shares the locale and chosen translation groups with Inertia pages.
- `LocalizationServiceProvider`, `LocalizationExt::with_localization`, and `LocalizationConfig`
  with `APP_LOCALE`, `APP_FALLBACK_LOCALE`, `APP_LOCALES`, and `LANG_PATH`.
- Locale-detection details: URL prefixes must be exactly a supported locale, `Content-Language` is
  not overwritten, `Vary: Accept-Language` and `Vary: Cookie` follow the sources in use, and a
  choice is remembered only after a successful response.
- Bounded work on untrusted input: locale tags, `Accept-Language` headers, translation file sizes,
  the matching of validation messages, and the number of cached locales.
