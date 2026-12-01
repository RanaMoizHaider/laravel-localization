//! Translations compiled into the binary with `laravel::embed!`, as a package ships them.

use laravel_localization::{Catalog, Locale, Translator};

fn locale(tag: &str) -> Locale {
    Locale::parse(tag).unwrap()
}

fn embedded() -> laravel::embed::Embedded {
    laravel::embed!("tests/fixtures/lang")
}

#[test]
fn loads_a_locales_file_and_its_groups_from_embedded_files() {
    let mut catalog = Catalog::new();
    catalog.add_embedded(embedded(), &["en", "fr"], &["messages", "routes"]).unwrap();
    let translator = Translator::builder().catalog(catalog).build();

    // lang/en.json
    assert_eq!(translator.translate(&locale("en"), "nav.home", ()), "Home");
    assert_eq!(translator.translate(&locale("fr"), "nav.home", ()), "Accueil");
    // lang/en/messages.json and lang/fr/messages.json: the `messages` group.
    assert_eq!(translator.translate(&locale("en"), "messages.greeting", [("name", "Ada")]), "Hello, Ada!");
    assert_eq!(translator.translate(&locale("fr"), "messages.greeting", [("name", "Ada")]), "Bonjour, Ada !");
    // lang/fr/routes.json
    assert_eq!(translator.translate(&locale("fr"), "routes.about", ()), "a-propos");
    // Plural messages survive the trip.
    assert_eq!(translator.choice(&locale("en"), "messages.items", 1, ()), "1 item");
}

#[test]
fn only_the_named_locales_and_groups_are_read() {
    let mut catalog = Catalog::new();
    catalog.add_embedded(embedded(), &["en"], &["messages"]).unwrap();
    let translator = Translator::builder().catalog(catalog).build();

    assert_eq!(translator.locales().iter().map(Locale::tag).collect::<Vec<_>>(), ["en"]);
    assert!(translator.has(&locale("en"), "messages.greeting"));
    assert!(!translator.has(&locale("en"), "routes.about"), "the `routes` group was not named");
    // `fr` was not named, so it was not read: it gets English through the fallback, not "Accueil".
    assert_eq!(translator.translate(&locale("fr"), "nav.home", ()), "Home");
}

#[test]
fn a_locale_or_group_that_is_not_embedded_is_skipped_quietly() {
    let mut catalog = Catalog::new();
    catalog.add_embedded(embedded(), &["en", "xx"], &["messages", "nothing"]).unwrap();
    let translator = Translator::builder().catalog(catalog).build();

    assert_eq!(translator.translate(&locale("en"), "messages.greeting", [("name", "Bo")]), "Hello, Bo!");
}

#[test]
fn a_bad_locale_tag_is_an_error() {
    let mut catalog = Catalog::new();

    assert!(catalog.add_embedded(embedded(), &["not a locale!"], &[]).is_err());
}

#[test]
fn an_embedded_layer_sits_under_the_one_added_after_it() {
    let mut package = Catalog::new();
    package.add_embedded(embedded(), &["en"], &["messages"]).unwrap();
    let mut application = Catalog::new();
    application.add_json(&locale("en"), Some("messages"), r#"{"greeting": "Howdy, :name!"}"#).unwrap();
    package.append(application);
    let translator = Translator::builder().catalog(package).build();

    assert_eq!(translator.translate(&locale("en"), "messages.greeting", [("name", "Ada")]), "Howdy, Ada!");
    assert_eq!(
        translator.translate(&locale("en"), "messages.farewell", [("name", "ada")]),
        "Goodbye, Ada.",
        "the package's other keys stay"
    );
}
