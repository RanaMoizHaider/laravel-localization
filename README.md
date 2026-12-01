# Laravel Localization

Translations, plural rules, locale detection, localised validation messages, and translated routes for [Laravel Rust](https://laravel.com/rust/docs) applications.

```rust
use laravel_localization::{Catalog, Locale, Translator};

let mut catalog = Catalog::new();
catalog.add_json(&"en".parse().unwrap(), None, r#"{
    "greeting": "Hello, :name!",
    "apples": { "=0": "No apples", "one": ":count apple", "other": ":count apples" }
}"#).unwrap();
catalog.add_json(&"ru".parse().unwrap(), None, r#"{
    "apples": { "one": ":count яблоко", "few": ":count яблока", "many": ":count яблок", "other": ":count яблока" }
}"#).unwrap();
let translator = Translator::builder().catalog(catalog).build();

let en: Locale = "en".parse().unwrap();
let ru: Locale = "ru".parse().unwrap();

assert_eq!(translator.translate(&en, "greeting", [("name", "Ada")]), "Hello, Ada!");
assert_eq!(translator.choice(&en, "apples", 1234, ()), "1,234 apples");
assert_eq!(translator.choice(&ru, "apples", 2, ()), "2 яблока");   // Russian has four forms
assert_eq!(translator.choice(&ru, "apples", 5, ()), "5 яблок");
```

- **Real plural rules.** Plural forms come from the Unicode CLDR rules through [ICU4X](https://github.com/unicode-org/icu4x), not from hand-written `n == 1` checks. Russian, Polish, Arabic, and Welsh work, and so does French treating `0` as singular.
- **Locale-aware numbers.** `:count` is written the way each language writes numbers: `1,234`, `1.234`, `1 234`, `12,34,567`, `١٬٢٣٤`.
- **A fallback chain.** `fr-CA` falls back to `fr`, then to any custom fallback, then to the fallback locale. A missing key returns the key, or whatever you decide.
- **Locale detection.** From the URL prefix, a query parameter, a cookie, or the `Accept-Language` header, with script-aware matching, so a Taiwanese browser gets Traditional Chinese, not Simplified.
- **Localised validation messages.** The framework's validation errors come out in the visitor's language. Spanish, French, and German are bundled.
- **Translated routes.** `/en/about` and `/fr/a-propos` from one registration.
- **Views and Inertia.** `t()`, `tc()`, and `number` in MiniJinja templates, and translations shared with Inertia pages.
- **Safe with untrusted input.** Locale tags, `Accept-Language` headers, translation files, and the matching of validation messages are all bounded.

> **Status:** early. It is built against `laravel-rust 0.1.1`, which is itself new, so expect the API to move with the framework.

## Requirements

- Rust 1.99 or newer (the framework's own requirement)
- `laravel-rust ^0.1.1`

## Installation

```sh
cargo add laravel-localization
```

| Feature | Default | What it does |
| --- | --- | --- |
| `minijinja` | yes | Adds `t`, `tc`, `locale`, `dir`, and the `number` filter to MiniJinja views. |
| `inertia` | yes | Adds `inertia::shared`. |

## Quick start

**1. Register it.** One line on your application builder:

```rust,ignore
use laravel::Application;
use laravel_localization::LocalizationExt;

fn main() -> std::process::ExitCode {
    Application::configure()
        .with_localization()
        .run()
}
```

**2. Add translation files** under `lang/` in your project:

```text
lang/
  en.json
  en/messages.json
  fr.json
  fr/messages.json
```

```json
// lang/en/messages.json
{
  "greeting": "Hello, :name!",
  "apples": { "=0": "No apples", "one": ":count apple", "other": ":count apples" }
}
```

```json
// lang/fr/messages.json
{
  "greeting": "Bonjour, :name !",
  "apples": { "one": ":count pomme", "many": ":count de pommes", "other": ":count pommes" }
}
```

**3. Translate.** Inside a handler, the locale is already the visitor's:

```rust,ignore
use laravel_localization::{t, tc};

async fn show(user: User, cart: Cart) -> String {
    let greeting = t!("messages.greeting", name = user.name);
    let apples = tc!("messages.apples", cart.len());

    format!("{greeting} {apples}")
}
```

That's all. A French browser, or `?lang=fr`, or `/fr/...` now gets `Bonjour, Ada ! 3 pommes`, and a validation error comes back in French too.

## Translation files

```text
lang/
  en.json                 {"Welcome": "Welcome", "nav": {"home": "Home"}}    keys: Welcome, nav.home
  en/
    messages.json         {"greeting": "Hello, :name!"}                       key:  messages.greeting
    validation.json       {"attributes": {"email": "email address"}}          key:  validation.attributes.email
  fr.json
  fr/messages.json
```

- **`lang/<locale>.json`** holds keys as they are. Nested objects become dotted keys, so `{"nav": {"home": "Home"}}` is `nav.home`. A key can also be a whole sentence, as in Laravel's JSON translations: `{"Welcome to our site": "Bienvenue sur notre site"}`.
- **`lang/<locale>/<group>.json`** is a group: its keys get the group's name as a prefix, as `lang/en/messages.json` does for `messages.`.
- A locale may be written `pt-BR` or `pt_BR`. A folder or file that isn't a locale is skipped, and a missing `lang` directory is fine.
- A file that isn't valid JSON, or has a value that isn't text, a plural message, or a group, stops the application at startup with the file and the key named.

The directory is `lang` in your project, or `LANG_PATH`. Change it in code with [`with_localization_config`](#configuration).

### Placeholders

A placeholder is a colon and a name. For a value named `name`:

| Written | Becomes |
| --- | --- |
| `:name` | the value as given: `ada lovelace` |
| `:Name` | the first letter capitalised: `Ada lovelace` |
| `:NAME` | in capitals: `ADA LOVELACE` |

A placeholder with no value stays as written, so `Time: 10:30` is untouched. The template is read once, so a value that happens to contain `:something` is never expanded again.

### Plural messages

A plural message is an object whose keys are the CLDR plural categories, `zero`, `one`, `two`, `few`, `many`, and `other`, and it must have `other`:

```json
{ "apples": { "one": ":count apple", "other": ":count apples" } }
```

Add an exact count with `=N`, which beats the language's rule for that number:

```json
{ "apples": { "=0": "No apples", "one": ":count apple", "other": ":count apples" } }
```

Each language needs only the categories it uses. English has `one` and `other`; Russian, Polish, and Arabic have more, and a category you leave out falls back to `other`.

An object is read as a plural message when every key is a plural category or `=N`, every value is text, and it has `other`. That means a *group* whose keys happen to be `one` and `other` is read as a plural message, so don't name group keys after plural categories. The categories each language uses are in the [CLDR plural rules chart](https://www.unicode.org/cldr/charts/latest/supplemental/language_plural_rules.html).

`:count` is the count, written with the language's own number conventions. Pass a `count` of your own to override it. Choosing a form is exact: `1.0` and `1` are different counts, because some languages treat "1.0 items" differently from "1 item".

### Fallbacks

For `fr-CA`, a key is looked up in `fr-CA`, then `fr`, then any [custom fallback](https://docs.rs/laravel-localization/latest/laravel_localization/struct.TranslatorBuilder.html#method.fallback) you set (for example Brazilian Portuguese before English), then the fallback locale (`en`) and its parents. The first locale with the key wins.

A message uses the plural rules and number conventions of the locale it was **found in**, so a message that fell back to English reads as consistent English, not English words with Russian numbers.

### Missing keys

A key with no translation anywhere in the chain is returned as it is, so a page never breaks. To find them, give the translator a handler:

```rust
use laravel_localization::Translator;

let translator = Translator::builder()
    .on_missing(|locale, key| {
        eprintln!("missing translation: {key} ({locale})");
        None // keep the key as the text; return Some("...") to replace it
    })
    .build();

// Nothing translates this key, so the handler runs and the key is returned.
assert_eq!(translator.translate(&"en".parse().unwrap(), "no.such.key", ()), "no.such.key");
```

## Using the translator directly

Inside a request, `t!`, `tc!`, and the free functions `trans`, `trans_with`, `trans_choice`, and `locale` use the visitor's locale. Anywhere else, such as a queued job or a console command, use a `Translator` and pass the locale:

```rust
use laravel_localization::{Catalog, Locale, Translator};

let mut catalog = Catalog::new();
catalog.add_json(&"en".parse().unwrap(), Some("mail"), r#"{"subject": "Your receipt, :name"}"#).unwrap();
catalog.add_json(&"fr".parse().unwrap(), Some("mail"), r#"{"subject": "Votre reçu, :name"}"#).unwrap();
let translator = Translator::builder().catalog(catalog).build();

let customer_locale: Locale = "fr-CA".parse().unwrap();
assert_eq!(translator.translate(&customer_locale, "mail.subject", [("name", "Ada")]), "Votre reçu, Ada");
```

The `Translator` is a service, so a handler or a job can ask for it: `Inject<Translator>`. It is cheap to clone, and safe to share between threads.

### Numbers and direction

```rust
use laravel_localization::{Locale, Translator};

let translator = Translator::builder().build();
let number = "1234567.891".parse().unwrap();

assert_eq!(translator.number(&"en".parse().unwrap(), &number), "1,234,567.891");
assert_eq!(translator.number(&"de".parse().unwrap(), &number), "1.234.567,891");
assert_eq!(translator.number(&"en-IN".parse().unwrap(), &number), "12,34,567.891");

assert!(Locale::parse("ar").unwrap().is_rtl());
assert!(!Locale::parse("en").unwrap().is_rtl());
```

`Count` is exact, with no `From<f64>`: build one from an integer or parse text such as `"1.5"`.

## Locale detection

The `DetectLocale` middleware runs for every request. It tries these sources in order, and the first one that names a **supported** locale wins:

| Source | Example | Notes |
| --- | --- | --- |
| URL prefix | `/fr/about` | The first path segment, if it is exactly a supported locale (in any letter case). `/fr.json` and `/fr_FR/x` are other paths, not the French site. |
| Query parameter | `?lang=fr` | Matched like `Accept-Language`, so `?lang=fr-CA` finds `fr`. |
| Cookie | `locale=fr` | The remembered choice. |
| `Accept-Language` | `fr-CA,fr;q=0.9,en;q=0.8` | The browser's preferences. |

When none match, the default locale is used. The response gets `Content-Language` (unless a handler set its own), and `Vary: Accept-Language` and `Vary: Cookie` for the sources that can decide, so a cache doesn't serve one visitor's language to another. When the URL prefix or the query parameter chose the locale, a cookie remembers it for the next visit, but only after a page that succeeded, so a link to `/fr/does-not-exist` doesn't change anyone's language (turn remembering off with `remember = false`).

### Which locales are supported

The locales that have files in your `lang` directory, plus the default locale. The bundled validation translations don't add locales, because you may not want to offer Spanish just because its validation messages ship with the package. To offer a locale that has no files of its own, list it:

```env
APP_LOCALES=en,fr,de,es
```

### Matching `Accept-Language`

`negotiate` is available on its own:

```rust
use laravel_localization::{Locale, negotiate};

let supported: Vec<Locale> = ["en", "fr", "zh-Hans", "zh-Hant"].iter().map(|tag| tag.parse().unwrap()).collect();
let pick = |header| negotiate(header, &supported).map(|locale| locale.tag());

assert_eq!(pick("fr-CA,fr;q=0.9,en;q=0.8").as_deref(), Some("fr"));
assert_eq!(pick("zh-TW").as_deref(), Some("zh-Hant")); // Traditional, never Simplified
assert_eq!(pick("zh-CN").as_deref(), Some("zh-Hans"));
assert_eq!(pick("de,ja").as_deref(), None);
```

Entries are tried by quality, then in the order the browser sent them. The same locale wins, then the same language and writing system with the closest region: `fr-CA` is served by `fr`, a bare `fr` prefers `fr-FR` over `fr-CA`, and `zh-TW` is served by `zh-Hant`. `q=0` rules a locale out, `*` ends the search, malformed entries are skipped, and a hostile header is cut off at a sane length.

### The request scope, and spawned tasks

The middleware keeps the locale in a task-local `Scope`, so concurrent requests never see each other's locale. A task you spawn yourself runs separately and does not inherit it. Carry it across:

```rust,ignore
use laravel_localization::Scope;

let scope = Scope::current();
tokio::spawn(async move {
    let work = async { send_receipt().await };
    match scope {
        Some(scope) => scope.run(work).await,
        None => work.await,
    }
});
```

## Validation messages

The framework words its validation errors in English. This package translates them: a visitor who sends `Accept-Language: es` gets

```json
{ "errors": { "email": ["El campo correo electrónico debe ser una dirección de correo electrónico válida."] } }
```

A JSON request still gets its `422`, and a browser form still gets its redirect with the errors and input flashed, now in the visitor's language.

Spanish, French, and German are **bundled**, for all of the framework's rules and for `laravel-money`'s. Treat them as a good starting point and have a native speaker review them before you rely on the wording. Override any of them in `lang/<locale>/validation.json`:

```json
{
  "required": "¡Falta :attribute!",
  "attributes": { "email": "correo electrónico", "first_name": "nombre" }
}
```

`attributes` translates the field names that go into `:attribute`, by the field's path (`first_name`, or `address.city`), or by the name as the English message printed it (`first name`).

### How it works, and what it doesn't touch

The framework keeps no rule names once an error is built, so there is nothing to look a translation up by. This package knows the English template of every built-in rule, recognises which one produced a message, takes the values out of it, and writes it again from the translated template. So:

- **A message your application wrote is left alone**, such as one from `invalid!` or a custom message on a field. Only text that matches a known template is translated.
- **The summary line is partly English.** The top-level `message` of a JSON response, such as `... (and 1 more error)`, is built by the framework, and its suffix stays English. The `errors` are all translated.
- **Rules with the same English text share a translation.** `exists`, `selected`, `one_of`, and `not_one_of` all say "The selected :attribute is invalid.", so one translation serves them all. You can override it under any of those names.
- **A label you set overrides nothing.** A field with a custom label keeps it, unless `validation.attributes` has an entry for the field's path, which takes precedence.
- **Languages other than English** fall back to the English wording for a rule that has no translation.
- **A value can read like another rule.** The framework's `required_if` message for a field whose condition value is literally `accepted`, `declined`, or `present` is worded exactly like `required_if_accepted`, `required_if_declined`, or `required_with`, so it is translated as that rule. The meaning is the same.

### Your own rules

Tell the translator the English message of a rule you wrote, then put its translations under `validation.<name>`:

```rust,ignore
Application::configure()
    .with_localization_config(|localization| {
        localization.add_validation_template("no_spaces", "The :attribute field must not contain spaces.");
    })
    .run()
```

```json
// lang/fr/validation.json
{ "no_spaces": "Le champ :attribute ne doit pas contenir d'espaces." }
```

To turn the whole feature off, set `translate_validation = false`.

## Translated routes

`LocalizedRoutes` registers a route once for each supported locale, under a locale prefix, with a translated path:

```rust,ignore
use laravel_localization::{LocalizedRoutes, redirect_to_locale};

Application::configure()
    .with_localization()
    .with_routing(|routing, config| {
        let localized = LocalizedRoutes::new(config).expect("the translations load");
        routing.web(move |route| {
            localized.get(route, "", home);
            localized.get(route, "about", about);
            localized.get(route, "blog/{post}", show_post);
            route.get("/", redirect_to_locale); // `/` sends each visitor to their language
        });
    })
    .run()
```

```json
// lang/fr/routes.json
{ "about": "a-propos", "blog": "journal" }
```

| Key | `en` | `fr` |
| --- | --- | --- |
| `` (empty) | `/en` | `/fr` |
| `about` | `/en/about` | `/fr/a-propos` |
| `blog/{post}` | `/en/blog/{post}` | `/fr/journal/{post}` |

Each static segment is translated from `routes.<segment>` through the usual fallback chain, a segment nothing translates stays as written, and `{parameters}` are never translated. Handlers are cloned for each locale, and `trans` already speaks the right language inside them, because the URL prefix chose it. `get`, `post`, `put`, `patch`, and `delete` are available, and `localized.path(&locale, "about")` builds a link.

This uses the URL prefix, so keep `Source::Prefix` in the configured sources (it is by default). Route caching is not a concern: Rust routes are compiled, so translated routes are registered once at startup.

## Views

With the `minijinja` feature, the provider adds these to your templates:

```jinja
<html lang="{{ locale() }}" dir="{{ dir() }}">

{{ t("messages.greeting", name=user.name) }}
{{ tc("messages.apples", cart.count) }}
{{ product.stock|number }}
```

`t` and `tc` take their placeholders as keyword arguments, and `tc` takes the count as an integer or as text such as `"1.5"`. `dir()` is `rtl` for Arabic, Hebrew, Persian, and similar, and `ltr` otherwise. `number` writes a number with the visitor's conventions. Output is escaped like any other expression. A translation that contains HTML needs `|safe`, but **never apply `|safe` to a `t()` call that has a placeholder filled from user input**, such as `{{ t("welcome", name=user.name)|safe }}`: the value goes in unescaped. Put the markup in the translation and the user's text outside it, or escape the value yourself.

## Inertia

Share the locale and the translations a page needs with every Inertia page from your `HandleInertiaRequests` middleware, which runs inside the locale middleware:

```rust,ignore
use laravel::inertia::{self, Props};

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, _request: &Request) -> laravel::Result<Props> {
        Ok(laravel_localization::inertia::shared(&["messages", "nav"]))
    }
}
```

The props are `locale`, `fallbackLocale`, `dir`, `locales`, and `translations`. Name the groups you need, rather than sending every translation to every page. Plural messages are sent as objects of their forms, so a client can choose one with `Intl.PluralRules`.

## Configuration

`with_localization()` reads the environment. To change anything else, use `with_localization_config` instead of it:

```rust,ignore
use laravel_localization::{LocalizationExt, Source};

Application::configure()
    .with_localization_config(|localization| {
        localization.sources = vec![Source::Prefix, Source::Cookie]; // ignore the browser's header
        localization.remember = false;
    })
    .run()
```

| Field | Variable | Default | Description |
| --- | --- | --- | --- |
| `default_locale` | `APP_LOCALE` | `en` | Used when a request names no supported locale. |
| `fallback_locale` | `APP_FALLBACK_LOCALE` | `en` | Tried last when a key is missing. |
| `supported` | `APP_LOCALES` (`en,fr,pt-BR`) | locales with files | The locales you offer, most preferred first. |
| `lang_path` | `LANG_PATH` | `lang` | The translation directory, relative to the project. |
| `sources` | none | prefix, query, cookie, header | Where to look for a request's locale, in order. |
| `query_parameter` | none | `lang` | The query parameter that names a locale. |
| `cookie` | none | `locale` | The cookie that remembers one. |
| `remember` | none | `true` | Set the cookie when the URL prefix or the query parameter chose the locale. |
| `bundled_validation` | none | `true` | Load the validation messages that ship with the package. |
| `translate_validation` | none | `true` | Translate the framework's validation messages. |

A value in the environment that isn't a locale, such as `APP_LOCALE=nope!`, or a translation file that can't be read, **stops the application at startup** with a message that names the problem, rather than failing on the first request.

## Errors

Translating never fails: a missing key returns the key. Errors come from the edges, as a `LocalizationError`, which implements `std::error::Error`:

| Variant | When |
| --- | --- |
| `InvalidLocale` | text that isn't a locale such as `en` or `pt-BR` |
| `InvalidCount` | text that isn't a number a plural rule can use |
| `Io` | a translation file or directory can't be read |
| `InvalidFile` | a translation file isn't valid JSON, is too large, or has a value that isn't text, a plural message, or a group |

## Limitations

- **No date or currency formatting yet.** Numbers are formatted with the visitor's conventions; dates and money are not. To format an amount of money, round it with `laravel-money` and write the number with `Translator::number`.
- **No translated model attributes.** Storing a model's own fields in several languages, as `spatie/laravel-translatable` does, is not part of this package.
- **Bundled languages are Spanish, French, and German.** Other languages work, and fall back to English for the validation messages you don't translate.
- **Validation translation depends on the framework's wording.** It recognises the English messages of `laravel-rust 0.1.x`. A newer framework that rewords a message would need a matching update here, until the framework offers a message catalog to hook into.

## Testing

```sh
cargo test
```

## License

Released under the [MIT License](https://github.com/RanaMoizHaider/laravel-localization/blob/main/LICENSE).
