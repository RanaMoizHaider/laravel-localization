//! The package inside a real application: detection, cookies, validation messages, views, and routes.

#[cfg(feature = "minijinja")]
use std::path::{Path, PathBuf};
#[cfg(feature = "minijinja")]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use laravel::Application;
use laravel::config::Env;
use laravel::config::session::Driver;
use laravel::crypt::{Cipher, Encrypter};
use laravel::http::{Json, Redirect};
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::validation::{Valid, Validate};
#[cfg(feature = "minijinja")]
use laravel::view::{data, view};
use laravel_localization::{
    Locale, LocalizationExt, LocalizedRoutes, Scope, Source, current_locale, locale, redirect_to_locale, trans_choice,
    trans_with,
};
use serde::Deserialize;
use serde_json::json;

const LANG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/lang");

fn tags(list: &[&str]) -> Vec<Locale> {
    list.iter().map(|tag| Locale::parse(tag).unwrap()).collect()
}

#[derive(Deserialize, Validate)]
#[validate(anyone)]
struct NewUser {
    #[validate(required, email)]
    #[allow(dead_code)]
    email: String,
    #[validate(required, min_length(3))]
    #[allow(dead_code)]
    first_name: String,
}

#[derive(Deserialize, Validate)]
#[validate(anyone)]
struct Payment {
    #[validate(required, laravel_money::MoneyRule::new().currencies(["USD"]).positive())]
    #[allow(dead_code)]
    total: laravel_money::Money,
}

async fn hello() -> String {
    format!("{}|{}", trans_with("messages.greeting", [("name", "Ada")]), locale().tag())
}

async fn about() -> String {
    format!("about:{}", locale().tag())
}

async fn post_page(laravel::routing::Params(id): laravel::routing::Params<u32>) -> String {
    format!("post {id}:{}", locale().tag())
}

async fn offered() -> String {
    Scope::current()
        .and_then(|scope| {
            scope.supported().map(|supported| supported.iter().map(Locale::tag).collect::<Vec<_>>().join(","))
        })
        .unwrap_or_default()
}

async fn slow() -> String {
    tokio::time::sleep(Duration::from_millis(30)).await;
    locale().tag()
}

async fn signup(request: laravel::http::Request) -> laravel::Result<Redirect> {
    let _: NewUser = request.validate().await?;

    Ok(Redirect::to("/done"))
}

async fn custom_error() -> laravel::Result<&'static str> {
    laravel::validation::invalid!(email => "A message the application wrote", name => "The name field is required.");
}

fn application(
    configure: impl FnOnce(laravel::foundation::ApplicationBuilder) -> laravel::foundation::ApplicationBuilder,
) -> Application {
    let builder = Application::configure()
        .replace_env(Env::default())
        .with_config(|config, _| {
            config.app.key = Some(Encrypter::generate_key(Cipher::Aes256Cbc));
            config.session.driver = Driver::Memory;
        })
        .with_localization_config(|localization| {
            localization.lang_path = LANG.into();
            localization.supported = tags(&["en", "fr", "es", "de", "pt-BR", "ar"]);
        })
        .with_routing(|routing, config| {
            let localized = LocalizedRoutes::new(config).unwrap();
            routing.routes(move |route: &mut Router| {
                route.get("/hello", hello);
                route.get("/slow", slow);
                route.get("/offered", offered);
                route.get("/", redirect_to_locale);
                localized.get(route, "about", about);
                localized.get(route, "blog/{id}", post_page);
                localized.get(route, "", about);
                route.post("/users", |Valid(_): Valid<NewUser>| async { "ok" });
                route.post("/payments", |Valid(_): Valid<Payment>| async { "ok" });
                route.post("/custom", custom_error);
            });
            // A browser form is a `web` route: that group starts the session a redirect back needs.
            routing.web(|route: &mut Router| {
                route.post("/signup", signup);
            });
        });

    configure(builder).create()
}

fn app() -> Application {
    application(|builder| builder)
}

async fn hello_as(
    app: &Application,
    setup: impl FnOnce(laravel::testing::TestRequest) -> laravel::testing::TestRequest,
) -> laravel::testing::TestResponse {
    setup(app.get("/hello")).await
}

// ---------------------------------------------------------------------------- detection

#[tokio::test]
async fn the_default_locale_is_used_when_nothing_names_one() {
    let response = app().get("/hello").await;

    response.assert_ok();
    assert_eq!(response.text(), "Hello, Ada!|en");
    assert_eq!(response.header("content-language"), Some("en"));
    assert!(response.header("set-cookie").is_none(), "nothing was chosen, so nothing is remembered");
}

#[tokio::test]
async fn the_accept_language_header_picks_a_supported_locale() {
    let app = app();

    assert_eq!(
        hello_as(&app, |r| r.header("accept-language", "fr-CA,fr;q=0.9,en;q=0.8")).await.text(),
        "Bonjour, Ada !|fr"
    );
    assert_eq!(hello_as(&app, |r| r.header("accept-language", "es")).await.text(), "Hola, Ada!|es");
    assert_eq!(hello_as(&app, |r| r.header("accept-language", "pt-BR")).await.text(), "Olá, Ada! (Brasil)|pt-BR");
    assert_eq!(
        hello_as(&app, |r| r.header("accept-language", "ja,zh;q=0.8")).await.text(),
        "Hello, Ada!|en",
        "unsupported: the default"
    );
    assert_eq!(hello_as(&app, |r| r.header("accept-language", "nonsense!!")).await.text(), "Hello, Ada!|en");
}

#[tokio::test]
async fn a_response_that_varies_by_the_header_says_so() {
    let response = app().get("/hello").header("accept-language", "fr").await;

    assert_eq!(response.header("content-language"), Some("fr"));
    assert!(response.header("vary").unwrap_or_default().to_lowercase().contains("accept-language"));
}

#[tokio::test]
async fn the_query_parameter_beats_the_header_and_is_remembered() {
    let response = app().get("/hello?lang=es").header("accept-language", "fr").await;

    assert_eq!(response.text(), "Hola, Ada!|es");
    let cookie = response.header("set-cookie").expect("the choice is remembered");
    assert!(cookie.starts_with("locale=es"), "{cookie}");
    assert!(cookie.contains("Path=/") && cookie.to_lowercase().contains("samesite=lax"), "{cookie}");
}

#[tokio::test]
async fn the_cookie_beats_the_header_and_is_not_set_again() {
    let app = app();
    let response = hello_as(&app, |r| r.header("cookie", "locale=fr").header("accept-language", "es")).await;

    assert_eq!(response.text(), "Bonjour, Ada !|fr");
    assert!(response.header("set-cookie").is_none(), "it came from the cookie, so there is nothing to set");
}

#[tokio::test]
async fn a_cookie_the_application_does_not_support_is_ignored() {
    let app = app();

    for cookie in ["locale=tlh", "locale=", "locale=%00%ff", "locale=not a locale", "other=fr"] {
        let response = hello_as(&app, |r| r.header("cookie", cookie).header("accept-language", "es")).await;
        assert_eq!(response.text(), "Hola, Ada!|es", "{cookie}");
    }
}

#[tokio::test]
async fn the_url_prefix_beats_everything_and_is_remembered() {
    let response = app().get("/fr/a-propos").header("cookie", "locale=es").header("accept-language", "de").await;

    assert_eq!(response.text(), "about:fr");
    assert!(response.header("set-cookie").unwrap().starts_with("locale=fr"));
}

#[tokio::test]
async fn the_query_value_is_matched_like_the_header() {
    let app = app();

    // `fr-CA` is not offered, but `fr` is.
    assert_eq!(app.get("/hello?lang=fr-CA").await.text(), "Bonjour, Ada !|fr");
    assert_eq!(app.get("/hello?lang=FR").await.text(), "Bonjour, Ada !|fr");
    assert_eq!(app.get("/hello?lang=tlh").await.text(), "Hello, Ada!|en");
    assert_eq!(app.get("/hello?lang=").await.text(), "Hello, Ada!|en");
}

#[tokio::test]
async fn sources_can_be_limited_and_the_cookie_switched_off() {
    let app = application(|builder| {
        builder.with_localization_config(|localization| {
            localization.lang_path = LANG.into();
            localization.supported = tags(&["en", "fr", "es"]);
            localization.sources = vec![Source::Query];
            localization.remember = false;
        })
    });

    let ignored_header = app.get("/hello").header("accept-language", "fr").await;
    assert_eq!(ignored_header.text(), "Hello, Ada!|en", "Accept-Language is not a source here");
    assert!(ignored_header.header("vary").is_none_or(|vary| !vary.to_lowercase().contains("accept-language")));

    let query = app.get("/hello?lang=fr").await;
    assert_eq!(query.text(), "Bonjour, Ada !|fr");
    assert!(query.header("set-cookie").is_none(), "remember is off");
}

#[tokio::test]
async fn a_remembered_choice_survives_the_web_stack() {
    // The cookie is set by the outer middleware, plain; the web group's cookie encryption must not
    // break reading it on the next request.
    let app = Application::configure()
        .replace_env(Env::default())
        .with_config(|config, _| {
            config.app.key = Some(Encrypter::generate_key(Cipher::Aes256Cbc));
            config.session.driver = Driver::Memory;
        })
        .with_localization_config(|localization| {
            localization.lang_path = LANG.into();
            localization.supported = tags(&["en", "fr"]);
        })
        .with_routing(|routing, _| {
            routing.web(|route: &mut Router| {
                route.get("/hello", hello);
            });
        })
        .create();

    let first = app.get("/hello?lang=fr").await;
    first.assert_ok();
    assert_eq!(first.text(), "Bonjour, Ada !|fr");

    let next = app.get("/hello").with_cookies_from(&first).await;
    next.assert_ok();
    assert_eq!(next.text(), "Bonjour, Ada !|fr", "remembered across requests through the web group");
}

#[tokio::test]
async fn redirects_the_home_page_to_the_visitors_language() {
    let app = app();

    app.get("/").await.assert_redirect_to("/en");
    app.get("/").header("accept-language", "fr").await.assert_redirect_to("/fr");
    app.get("/").header("accept-language", "ja").await.assert_redirect_to("/en");
}

// ---------------------------------------------------------------------------- the scope

#[tokio::test]
async fn concurrent_requests_never_share_a_locale() {
    let app = app();
    let languages = ["fr", "es", "en", "de"];

    let responses = futures_join(
        (0..24)
            .map(|index| {
                let app = &app;
                let language = languages[index % languages.len()];
                async move { (language, app.get("/slow").header("accept-language", language).await.text()) }
            })
            .collect(),
    )
    .await;

    for (language, body) in responses {
        assert_eq!(body, language, "a request for {language} answered in {body}");
    }
}

/// Polls futures together, without pulling in a futures crate.
async fn futures_join<T: Send + 'static>(futures: Vec<impl std::future::Future<Output = T>>) -> Vec<T> {
    let mut pending: Vec<_> = futures.into_iter().map(Box::pin).collect();
    let mut done = Vec::new();
    std::future::poll_fn(|context| {
        let mut index = 0;
        while index < pending.len() {
            if let std::task::Poll::Ready(value) = pending[index].as_mut().poll(context) {
                done.push(value);
                pending.swap_remove(index);
            } else {
                index += 1;
            }
        }
        if pending.is_empty() { std::task::Poll::Ready(()) } else { std::task::Poll::Pending }
    })
    .await;

    done
}

#[tokio::test]
async fn spawned_tasks_do_not_inherit_the_scope_unless_it_is_carried_over() {
    let translator = laravel_localization::Translator::builder().build();
    let scope = Scope::new(translator, Locale::parse("fr").unwrap());

    let (plain, carried) = scope
        .clone()
        .run(async {
            let captured = Scope::current();
            let plain = tokio::spawn(async { current_locale() }).await.unwrap();
            let carried = tokio::spawn(async move {
                match captured {
                    Some(scope) => scope.run(async { current_locale() }).await,
                    None => None,
                }
            })
            .await
            .unwrap();

            (plain, carried)
        })
        .await;

    assert_eq!(plain, None, "a new task has no scope");
    assert_eq!(carried.map(|locale| locale.tag()).as_deref(), Some("fr"));
    assert!(current_locale().is_none(), "and the scope ended with the future");
}

#[tokio::test]
async fn trans_choice_works_inside_a_request() {
    let app = application(|builder| {
        builder.with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/items", || async { trans_choice("messages.items", 2, ()) });
            });
        })
    });

    assert_eq!(app.get("/items").header("accept-language", "fr").await.text(), "2 articles");
    assert_eq!(app.get("/items").await.text(), "2 items");
}

// ---------------------------------------------------------------------------- translated routes

#[tokio::test]
async fn routes_are_registered_per_language_with_translated_paths() {
    let app = app();

    let en = app.get("/en/about").await;
    en.assert_ok();
    assert_eq!(en.text(), "about:en");

    let fr = app.get("/fr/a-propos").await;
    fr.assert_ok();
    assert_eq!(fr.text(), "about:fr");

    // The untranslated path doesn't exist in French, and the translated one doesn't exist in English.
    app.get("/fr/about").await.assert_not_found();
    app.get("/en/a-propos").await.assert_not_found();
    // A language the application offers but has no slug for keeps the path as written.
    assert_eq!(app.get("/es/about").await.text(), "about:es");
    assert_eq!(app.get("/de/about").await.text(), "about:de");
}

#[tokio::test]
async fn parameters_and_the_home_route_work_with_prefixes() {
    let app = app();

    assert_eq!(app.get("/fr/journal/42").await.text(), "post 42:fr");
    assert_eq!(app.get("/en/blog/7").await.text(), "post 7:en");
    assert_eq!(app.get("/fr").await.text(), "about:fr", "the empty key is the home page of each language");
    assert_eq!(app.get("/en").await.text(), "about:en");
}

#[tokio::test]
async fn paths_can_be_built_for_links() {
    let config = {
        let app = app();
        let _ = &app;
        laravel::config::Config::default()
    };
    let _ = config;

    let mut localization = laravel_localization::LocalizationConfig::default();
    localization.lang_path = LANG.into();
    localization.supported = tags(&["en", "fr"]);
    let mut config = laravel::config::Config::default();
    config.set(localization);
    let routes = LocalizedRoutes::new(&config).unwrap();

    let fr = Locale::parse("fr").unwrap();
    assert_eq!(routes.path(&fr, "about"), "/fr/a-propos");
    assert_eq!(routes.path(&fr, "blog/{id}"), "/fr/journal/{id}");
    assert_eq!(routes.path(&fr, ""), "/fr");
    assert_eq!(routes.path(&fr, "/about/"), "/fr/a-propos", "stray slashes are ignored");
    assert_eq!(routes.path(&fr, "unknown/{x}"), "/fr/unknown/{x}", "untranslated segments stay");
    // French has no `contact`, so the slug falls back along the chain to English, like any key.
    assert_eq!(routes.path(&fr, "contact"), "/fr/contact-us");
    assert_eq!(routes.path(&Locale::parse("fr-CA").unwrap(), "about"), "/fr-CA/a-propos", "a region uses its language");
    assert_eq!(routes.path(&Locale::parse("en").unwrap(), "about"), "/en/about");
    assert_eq!(routes.locales().iter().map(Locale::tag).collect::<Vec<_>>(), ["en", "fr"]);
}

// ---------------------------------------------------------------------------- validation messages

async fn post_json(
    app: &Application,
    uri: &str,
    language: &str,
    body: serde_json::Value,
) -> laravel::testing::TestResponse {
    app.post(uri).header("accept", "application/json").header("accept-language", language).json(body).await
}

fn errors_of(response: &laravel::testing::TestResponse) -> serde_json::Value {
    response.json()["errors"].clone()
}

#[tokio::test]
async fn validation_messages_follow_the_requests_language() {
    let app = app();
    let bad = json!({"email": "nope", "first_name": "x"});

    let english = post_json(&app, "/users", "en", bad.clone()).await;
    english.assert_status(422);
    assert_eq!(
        errors_of(&english),
        json!({"email": ["The email field must be a valid email address."], "first_name": ["The first name field must be at least 3 characters."]})
    );

    let french = post_json(&app, "/users", "fr", bad.clone()).await;
    french.assert_status(422);
    assert_eq!(
        errors_of(&french),
        json!({
            // The application's own attribute names, from lang/fr/validation.json.
            "email": ["Le champ adresse e-mail doit être une adresse e-mail valide."],
            "first_name": ["Le champ prénom doit contenir au moins 3 caractères."]
        })
    );

    let spanish = post_json(&app, "/users", "es", bad.clone()).await;
    assert_eq!(
        errors_of(&spanish),
        json!({
            "email": ["El campo correo electrónico debe ser una dirección de correo electrónico válida."],
            "first_name": ["El campo first name debe tener al menos 3 caracteres."]
        })
    );

    let german = post_json(&app, "/users", "de", bad).await;
    assert_eq!(
        errors_of(&german),
        json!({
            "email": ["Das Feld email muss eine gültige E-Mail-Adresse sein."],
            "first_name": ["Das Feld first name muss mindestens 3 Zeichen lang sein."]
        })
    );
}

#[tokio::test]
async fn the_response_keeps_its_shape_and_status() {
    let app = app();
    let response = post_json(&app, "/users", "fr", json!({})).await;

    response.assert_status(422);
    let body = response.json();
    assert!(body["message"].as_str().unwrap().starts_with("Le champ"), "{body}");
    assert_eq!(body["errors"]["email"], json!(["Le champ adresse e-mail est obligatoire."]));
    assert_eq!(body["errors"]["first_name"], json!(["Le champ prénom est obligatoire."]));
}

#[tokio::test]
async fn a_message_the_application_wrote_is_left_alone() {
    let app = app();
    let response = post_json(&app, "/custom", "fr", json!({})).await;

    response.assert_status(422);
    assert_eq!(
        errors_of(&response),
        json!({
            "email": ["A message the application wrote"],
            "name": ["Le champ name est obligatoire."]
        }),
        "the framework's own message is translated, the application's is not"
    );
}

#[tokio::test]
async fn an_unsupported_language_gets_english_messages() {
    let app = app();
    let response = post_json(&app, "/users", "ja", json!({})).await;

    assert_eq!(errors_of(&response)["email"], json!(["The email field is required."]));
}

#[tokio::test]
async fn laravel_moneys_validation_messages_are_translated() {
    let app = app();

    let wrong_currency = post_json(&app, "/payments", "fr", json!({"total": "5 EUR"})).await;
    wrong_currency.assert_status(422);
    assert_eq!(
        errors_of(&wrong_currency)["total"],
        json!(["Le champ total doit être dans l'une de ces devises : USD."])
    );

    let negative = post_json(&app, "/payments", "de", json!({"total": "-5 USD"})).await;
    assert_eq!(errors_of(&negative)["total"], json!(["Das Feld total muss größer als null sein."]));

    // The framework reports unreadable money with its own generic message, which is translated too.
    let not_money = post_json(&app, "/payments", "es", json!({"total": "lots"})).await;
    assert_eq!(errors_of(&not_money)["total"], json!(["El campo total no es válido."]));
}

/// Every message `laravel-money` can produce is a template this package knows, word for word.
#[test]
fn every_laravel_money_message_is_a_known_template() {
    let english: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../resources/lang/en/validation.json")).unwrap();
    let known: Vec<&str> = english.values().filter_map(|value| value.as_str()).collect();

    use laravel_money::validation::messages;
    for message in [
        messages::INVALID,
        messages::CURRENCY,
        messages::MIN,
        messages::MAX,
        messages::POSITIVE,
        messages::NON_NEGATIVE,
        messages::DECIMALS,
        messages::TOO_LARGE,
    ] {
        assert!(known.contains(&message), "laravel-money says `{message}`, which this package doesn't translate");
    }
}

#[tokio::test]
async fn a_browser_form_gets_a_redirect_with_translated_errors() {
    let app = app();
    let response = app
        .post("/signup")
        .header("referer", "/form")
        .header("sec-fetch-site", "same-origin")
        .header("accept-language", "fr")
        .form([("email", "nope"), ("first_name", "x")])
        .await;

    response.assert_redirect_to("/form").assert_invalid(&["email", "first_name"]);
    response.assert_invalid_messages(&[
        ("email", "Le champ adresse e-mail doit être une adresse e-mail valide."),
        ("first_name", "Le champ prénom doit contenir au moins 3 caractères."),
    ]);
    // What the visitor typed comes back with the errors, as it does without translation.
    response.assert_session_has_input("email", "nope");
    response.assert_session_has_input("first_name", "x");
}

#[tokio::test]
async fn a_browser_form_in_english_still_works_as_before() {
    let app = app();
    let response = app
        .post("/signup")
        .header("referer", "/form")
        .header("sec-fetch-site", "same-origin")
        .form([("email", "nope"), ("first_name", "x")])
        .await;

    response.assert_redirect_to("/form").assert_invalid(&["email", "first_name"]);
    response.assert_invalid_messages(&[
        ("email", "The email field must be a valid email address."),
        ("first_name", "The first name field must be at least 3 characters."),
    ]);
}

#[tokio::test]
async fn validation_translation_can_be_switched_off() {
    let app = application(|builder| {
        builder.with_localization_config(|localization| {
            localization.lang_path = LANG.into();
            localization.supported = tags(&["en", "fr"]);
            localization.translate_validation = false;
        })
    });
    let response = post_json(&app, "/users", "fr", json!({})).await;

    assert_eq!(errors_of(&response)["email"], json!(["The email field is required."]));
}

#[tokio::test]
async fn an_application_can_teach_it_a_message_of_its_own_rule() {
    use laravel::validation::{Field, RuleError, ValidationRule};

    struct NoSpaces;
    impl ValidationRule for NoSpaces {
        async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
            match field.value.and_then(|value| value.as_str()) {
                Some(text) if text.contains(' ') => Err(field.reject("The :attribute field must not contain spaces.")),
                _ => Ok(()),
            }
        }
    }

    #[derive(Deserialize, Validate)]
    #[validate(anyone)]
    struct Slug {
        #[validate(required, NoSpaces)]
        #[allow(dead_code)]
        slug: String,
    }

    let app = application(|builder| {
        builder
            .with_localization_config(|localization| {
                localization.lang_path = LANG.into();
                localization.supported = tags(&["en", "fr"]);
                localization.add_validation_template("no_spaces", "The :attribute field must not contain spaces.");
            })
            .with_routing(|routing, _| {
                routing.routes(|route: &mut Router| {
                    route.post("/slugs", |Valid(_): Valid<Slug>| async { "ok" });
                });
            })
    });
    let catalog_message = "Le champ :attribute ne doit pas contenir d'espaces.";
    let _ = catalog_message;

    // Without a translation file entry, French falls back to the English wording, unchanged.
    let response = post_json(&app, "/slugs", "fr", json!({"slug": "a b"})).await;
    assert_eq!(errors_of(&response)["slug"], json!(["The slug field must not contain spaces."]));
}

// ---------------------------------------------------------------------------- views

#[cfg(feature = "minijinja")]
static COUNTER: AtomicUsize = AtomicUsize::new(0);

#[cfg(feature = "minijinja")]
struct Root(PathBuf);

#[cfg(feature = "minijinja")]
impl Root {
    fn new(template: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "laravel-localization-views-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let file = path.join("resources/views/page.html");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, template).unwrap();

        Self(path)
    }
}

#[cfg(feature = "minijinja")]
impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(feature = "minijinja")]
fn pages(root: &Path) -> Application {
    Application::configure()
        .replace_env(Env::from_iter([("APP_BASE_PATH", root.to_str().unwrap()), ("APP_DEBUG", "false")]))
        .with_localization_config(|localization| {
            localization.lang_path = LANG.into();
            localization.supported = tags(&["en", "fr", "ar"]);
        })
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/page", || async { view("page", data! { count => 3, big => 1234567.5 }) });
            });
        })
        .create()
}

#[cfg(feature = "minijinja")]
#[tokio::test]
async fn views_translate_and_know_the_direction() {
    let root = Root::new(
        r#"<html lang="{{ locale() }}" dir="{{ dir() }}">{{ t("messages.greeting", name="Ada") }}|{{ tc("apples", count) }}|{{ big|number }}</html>"#,
    );
    let app = pages(&root.0);

    let english = app.get("/page").await;
    english.assert_ok();
    assert_eq!(english.text(), r#"<html lang="en" dir="ltr">Hello, Ada!|3 apples|1,234,567.5</html>"#);

    let french = app.get("/page").header("accept-language", "fr").await;
    assert_eq!(french.text(), "<html lang=\"fr\" dir=\"ltr\">Bonjour, Ada !|3 pommes|1\u{202f}234\u{202f}567,5</html>");

    let arabic = app.get("/page").header("accept-language", "ar").await;
    assert!(arabic.text().starts_with(r#"<html lang="ar" dir="rtl">"#), "{}", arabic.text());
}

// ---------------------------------------------------------------------------- configuration

#[tokio::test]
async fn a_bad_locale_in_the_environment_stops_the_application_with_a_clear_message() {
    for (variable, value) in
        [("APP_LOCALE", "nope!"), ("APP_FALLBACK_LOCALE", "123"), ("APP_LOCALES", "en,not a locale")]
    {
        let app =
            Application::configure().replace_env(Env::from_iter([(variable, value)])).with_localization().create();

        let error = app.boot().await.expect_err(&format!("{variable}={value} must not boot"));
        assert!(error.to_string().contains(variable), "{variable}: {error}");
    }
}

#[tokio::test]
async fn an_unreadable_translation_file_stops_the_application_with_a_clear_message() {
    let root = std::env::temp_dir().join(format!("laravel-localization-bad-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("en.json"), "{ not json").unwrap();

    let path = root.clone();
    let app = Application::configure()
        .replace_env(Env::default())
        .with_localization_config(move |localization| localization.lang_path = path)
        .create();
    let result = app.boot().await;
    let _ = std::fs::remove_dir_all(&root);

    let error = result.expect_err("a broken translation file must not boot");
    assert!(error.to_string().contains("en.json"), "{error}");
}

#[tokio::test]
async fn the_environment_sets_the_default_locale_and_the_offered_locales() {
    let app = Application::configure()
        .replace_env(Env::from_iter([("APP_LOCALE", "fr"), ("APP_LOCALES", "fr, en ,de"), ("LANG_PATH", LANG)]))
        .with_localization()
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/hello", hello);
            });
        })
        .create();

    // `fr` is the default now.
    assert_eq!(app.get("/hello").await.text(), "Bonjour, Ada !|fr");
    // `de` is offered through APP_LOCALES even though the application has no German files.
    assert_eq!(app.get("/hello").header("accept-language", "de").await.text(), "Hello, Ada!|de");
    // `es` has files but is not in APP_LOCALES, so it is not offered.
    assert_eq!(app.get("/hello").header("accept-language", "es").await.text(), "Bonjour, Ada !|fr");
}

#[tokio::test]
async fn services_are_available_to_the_application() {
    let app = application(|builder| {
        builder.with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get(
                    "/locales",
                    |translator: laravel::container::Inject<laravel_localization::Translator>| async move {
                        Json(translator.locales().iter().map(Locale::tag).collect::<Vec<_>>())
                    },
                );
            });
        })
    });

    let response = app.get("/locales").await;
    response.assert_ok();
    assert!(response.json().as_array().unwrap().contains(&json!("fr")));
}

// ---------------------------------------------------------------------------- review follow-ups

#[tokio::test]
async fn only_a_real_locale_prefix_selects_a_locale() {
    let app = app();

    // Other paths that merely start like a locale are not the French site.
    for path in ["/fr.json", "/fr_FR/x", "/fr@x", "/frx/a"] {
        let response = app.get(path).header("accept-language", "es").await;
        assert_eq!(response.header("content-language"), Some("es"), "{path}");
        assert!(response.header("set-cookie").is_none(), "{path} must not set a cookie");
    }
    // The letter case of a real prefix doesn't matter.
    let response = app.get("/FR/a-propos").await;
    assert_eq!(response.header("content-language"), Some("fr"));
}

#[tokio::test]
async fn a_page_that_failed_does_not_change_the_remembered_language() {
    let app = app();
    let missing = app.get("/fr/does-not-exist").await;

    missing.assert_not_found();
    assert!(missing.header("set-cookie").is_none(), "a 404 under /fr must not remember French");
}

#[tokio::test]
async fn responses_vary_by_everything_that_chose_the_locale() {
    let response = app().get("/hello").await;
    let vary: Vec<String> = response
        .headers()
        .get_all("vary")
        .iter()
        .flat_map(|value| value.to_str().unwrap().split(',').map(|part| part.trim().to_lowercase()).collect::<Vec<_>>())
        .collect();

    assert!(vary.contains(&"accept-language".to_owned()), "{vary:?}");
    assert!(vary.contains(&"cookie".to_owned()), "{vary:?}");
    assert_eq!(vary.iter().filter(|part| part.as_str() == "cookie").count(), 1, "no repeats: {vary:?}");
}

#[tokio::test]
async fn a_handlers_own_content_language_is_kept() {
    let app = application(|builder| {
        builder.with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/legal", || async {
                    laravel::http::Response::new("x").with_header("content-language", "de")
                });
            });
        })
    });

    assert_eq!(app.get("/legal").header("accept-language", "fr").await.header("content-language"), Some("de"));
}

#[tokio::test]
async fn validation_errors_use_the_locale_the_request_was_handled_in() {
    // The visitor chose French with the query, and the browser still says English. The page is
    // French, and so must its validation errors be.
    let app = app();
    let response = app
        .post("/users?lang=fr")
        .header("accept", "application/json")
        .header("accept-language", "en")
        .json(json!({}))
        .await;

    assert_eq!(errors_of(&response)["email"], json!(["Le champ adresse e-mail est obligatoire."]));
}

#[tokio::test]
async fn the_scope_knows_which_locales_are_offered_not_which_have_translations() {
    // The bundled validation messages cover es, fr, and de, but only these are offered.
    let app = application(|builder| {
        builder.with_localization_config(|localization| {
            localization.lang_path = LANG.into();
            localization.supported = tags(&["en", "fr"]);
        })
    });

    assert_eq!(app.get("/offered").await.text(), "en,fr");
}
