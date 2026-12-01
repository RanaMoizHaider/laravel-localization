//! Translating: the fallback chain, plurals, numbers, and loading files.

use icu_plurals::PluralCategory;
use laravel_localization::{Catalog, Count, Locale, Params, Translator};
use serde_json::json;

fn locale(tag: &str) -> Locale {
    Locale::parse(tag).unwrap()
}

fn fixtures() -> Translator {
    Translator::builder().directory(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/lang")).unwrap().build()
}

#[test]
fn loads_files_and_groups_from_a_directory() {
    let translator = fixtures();
    let en = locale("en");

    // lang/en.json: keys as they are, with nested groups dotted.
    assert_eq!(translator.translate(&en, "Welcome to our site", ()), "Welcome to our site");
    assert_eq!(translator.translate(&en, "nav.home", ()), "Home");
    // lang/en/messages.json: the `messages` group.
    assert_eq!(translator.translate(&en, "messages.greeting", [("name", "Ada")]), "Hello, Ada!");
    assert_eq!(
        translator.locales().iter().map(Locale::tag).collect::<Vec<_>>(),
        ["en", "es", "fr", "pt", "pt-BR", "ru"]
    );
}

#[test]
fn placeholders_support_capitalised_and_uppercase_forms() {
    let translator = fixtures();
    let en = locale("en");

    assert_eq!(translator.translate(&en, "messages.farewell", [("name", "ada")]), "Goodbye, Ada.");
    assert_eq!(translator.translate(&en, "messages.shout", [("name", "ada")]), "ADA");
    // Without the value, the placeholder is left as written.
    assert_eq!(translator.translate(&en, "messages.shout", ()), ":NAME");
}

#[test]
fn a_regional_locale_falls_back_to_its_language_then_to_english() {
    let translator = fixtures();

    // pt-BR has its own greeting.
    assert_eq!(translator.translate(&locale("pt-BR"), "messages.greeting", [("name", "Ana")]), "Olá, Ana! (Brasil)");
    // It has no `pt_only`, so it falls back to pt.
    assert_eq!(translator.translate(&locale("pt-BR"), "messages.pt_only", ()), "Só em português");
    // And a key only English has comes from English.
    assert_eq!(translator.translate(&locale("pt-BR"), "messages.only_english", ()), "Only in English");
    // fr-CA is not in the catalog at all, so it uses fr.
    assert_eq!(translator.translate(&locale("fr-CA"), "nav.home", ()), "Accueil");
    // fr has no nav.about: English.
    assert_eq!(translator.translate(&locale("fr"), "nav.about", ()), "About us");
}

#[test]
fn chains_in_order_without_repeats() {
    let chain =
        |translator: &Translator, tag: &str| translator.chain(&locale(tag)).iter().map(Locale::tag).collect::<Vec<_>>();
    let translator = Translator::builder().build();

    assert_eq!(chain(&translator, "en"), ["en"]);
    assert_eq!(chain(&translator, "en-US"), ["en-US", "en"]);
    assert_eq!(chain(&translator, "fr-CA"), ["fr-CA", "fr", "en"]);
    assert_eq!(chain(&translator, "zh-Hant-TW"), ["zh-Hant-TW", "zh-Hant", "zh", "en"]);

    let custom = Translator::builder().fallback(locale("pt-BR"), locale("pt-PT")).build();
    assert_eq!(chain(&custom, "pt-BR"), ["pt-BR", "pt", "pt-PT", "en"]);

    let german = Translator::builder().fallback_locale(locale("de")).build();
    assert_eq!(chain(&german, "fr"), ["fr", "de"], "English is not special; the fallback locale is");
}

#[test]
fn a_chain_of_custom_fallbacks_ends_even_when_it_loops() {
    let looping =
        Translator::builder().fallback(locale("aa"), locale("bb")).fallback(locale("bb"), locale("aa")).build();

    let chain = looping.chain(&locale("aa")).iter().map(Locale::tag).collect::<Vec<_>>();
    assert_eq!(chain, ["aa", "bb", "en"]);
}

#[test]
fn a_custom_fallback_is_consulted_before_the_fallback_locale() {
    let mut catalog = Catalog::new();
    catalog.add_json(&locale("pt-PT"), None, r#"{"hi": "Olá (Portugal)"}"#).unwrap();
    catalog.add_json(&locale("en"), None, r#"{"hi": "Hello", "only_en": "English"}"#).unwrap();
    let translator = Translator::builder().catalog(catalog).fallback(locale("pt-BR"), locale("pt-PT")).build();

    assert_eq!(translator.translate(&locale("pt-BR"), "hi", ()), "Olá (Portugal)");
    assert_eq!(translator.translate(&locale("pt-BR"), "only_en", ()), "English");
}

#[test]
fn a_missing_key_is_returned_or_handled() {
    let plain = fixtures();
    assert_eq!(plain.translate(&locale("fr"), "does.not.exist", ()), "does.not.exist");
    assert_eq!(plain.choice(&locale("fr"), "also.missing", 3, ()), "also.missing");
    assert!(!plain.has(&locale("fr"), "does.not.exist"));
    assert!(plain.has(&locale("fr"), "nav.about"), "found through the fallback");

    let marked = Translator::builder().on_missing(|locale, key| Some(format!("[{}] {key}", locale.tag()))).build();
    assert_eq!(marked.translate(&locale("fr"), "x.y", ()), "[fr] x.y");

    let declined = Translator::builder().on_missing(|_, _| None).build();
    assert_eq!(declined.translate(&locale("fr"), "x.y", ()), "x.y");
}

#[test]
fn a_missing_key_handler_is_not_called_for_found_keys() {
    let translator = fixtures();
    let counted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = std::sync::Arc::clone(&counted);
    let tracking = Translator::builder()
        .directory(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/lang"))
        .unwrap()
        .on_missing(move |_, _| {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            None
        })
        .build();

    let _ = (translator, tracking.translate(&locale("en"), "nav.home", ()));
    assert_eq!(counted.load(std::sync::atomic::Ordering::SeqCst), 0);
    let _ = tracking.translate(&locale("en"), "nope", ());
    assert_eq!(counted.load(std::sync::atomic::Ordering::SeqCst), 1);
}

// ------------------------------------------------------------------ plurals

#[test]
fn english_plurals_with_an_exact_count() {
    let translator = fixtures();
    let en = locale("en");
    let apples = |count| translator.choice(&en, "apples", count, ());

    assert_eq!(apples(0), "No apples", "=0 beats the category");
    assert_eq!(apples(1), "1 apple");
    assert_eq!(apples(2), "2 apples");
    assert_eq!(apples(1000), "1,000 apples", ":count follows the locale's number format");
    assert_eq!(translator.choice(&en, "apples", "1.5".parse::<Count>().unwrap(), ()), "1.5 apples");
    assert_eq!(translator.choice(&en, "apples", "1.0".parse::<Count>().unwrap(), ()), "1.0 apples", "1.0 is not 1");
    assert_eq!(translator.choice(&en, "apples", "0.0".parse::<Count>().unwrap(), ()), "0.0 apples", "0.0 is not =0");
}

#[test]
fn french_treats_zero_and_one_as_singular() {
    let translator = fixtures();
    let fr = locale("fr");

    assert_eq!(translator.choice(&fr, "apples", 0, ()), "0 pomme");
    assert_eq!(translator.choice(&fr, "apples", 1, ()), "1 pomme");
    assert_eq!(translator.choice(&fr, "apples", 2, ()), "2 pommes");
    // French uses `many` for large round numbers.
    assert_eq!(translator.choice(&fr, "apples", 1_000_000, ()), "1\u{202f}000\u{202f}000 de pommes");
}

#[test]
fn russian_has_four_forms() {
    let translator = fixtures();
    let ru = locale("ru");
    let apples = |count| translator.choice(&ru, "apples", count, ());

    assert_eq!(apples(1), "1 яблоко");
    assert_eq!(apples(21), "21 яблоко");
    assert_eq!(apples(2), "2 яблока");
    assert_eq!(apples(23), "23 яблока");
    assert_eq!(apples(5), "5 яблок");
    assert_eq!(apples(11), "11 яблок");
    assert_eq!(apples(12), "12 яблок");
    assert_eq!(apples(100), "100 яблок");
    assert_eq!(apples(101), "101 яблоко");
}

#[test]
fn plural_categories_for_many_languages() {
    use PluralCategory::{Few, Many, One, Other, Two, Zero};
    let translator = Translator::builder().build();
    let category = |tag: &str, count: i64| translator.plural_category(&locale(tag), &Count::from(count));

    for (tag, count, expected) in [
        ("en", 1, One),
        ("en", 0, Other),
        ("en", 2, Other),
        ("fr", 0, One),
        ("fr", 1, One),
        ("fr", 2, Other),
        ("ja", 1, Other),
        ("zh", 1, Other),
        ("de", 1, One),
        ("de", 2, Other),
        ("pl", 1, One),
        ("pl", 2, Few),
        ("pl", 5, Many),
        ("pl", 22, Few),
        ("pl", 25, Many),
        ("ar", 0, Zero),
        ("ar", 1, One),
        ("ar", 2, Two),
        ("ar", 3, Few),
        ("ar", 11, Many),
        ("ar", 100, Other),
        ("cy", 0, Zero),
        ("cy", 1, One),
        ("cy", 2, Two),
        ("cy", 3, Few),
        ("cy", 6, Many),
        ("cy", 4, Other),
        ("he", 1, One),
        ("he", 2, Two),
        ("he", 3, Other),
    ] {
        assert_eq!(category(tag, count), expected, "{tag} {count}");
    }
}

#[test]
fn a_regional_locale_uses_its_languages_plural_rules() {
    let translator = Translator::builder().build();
    assert_eq!(translator.plural_category(&locale("ru-RU"), &Count::from(2)), PluralCategory::Few);
    assert_eq!(translator.plural_category(&locale("en-GB"), &Count::from(1)), PluralCategory::One);
}

#[test]
fn a_language_without_plural_data_uses_other_instead_of_failing() {
    let translator = Translator::builder().build();
    assert_eq!(translator.plural_category(&locale("xx"), &Count::from(1)), PluralCategory::Other);
}

#[test]
fn a_plural_message_uses_the_language_it_was_found_in() {
    // Only English has `apples` here. Russian asks for it, so the English text is used, with
    // English rules and English number formatting, not Russian's.
    let mut catalog = Catalog::new();
    catalog.add_json(&locale("en"), None, r#"{"apples": {"one": ":count apple", "other": ":count apples"}}"#).unwrap();
    let translator = Translator::builder().catalog(catalog).build();

    assert_eq!(translator.choice(&locale("ru"), "apples", 2, ()), "2 apples");
    assert_eq!(translator.choice(&locale("ru"), "apples", 1_000, ()), "1,000 apples");
}

#[test]
fn a_caller_supplied_count_replaces_the_formatted_one() {
    let translator = fixtures();
    let params = Params::new().with("count", "three");
    assert_eq!(translator.choice(&locale("en"), "apples", 3, params), "three apples");
}

#[test]
fn choice_on_a_plain_message_still_fills_count() {
    let mut catalog = Catalog::new();
    catalog.add_json(&locale("en"), None, r#"{"total": "Total: :count"}"#).unwrap();
    let translator = Translator::builder().catalog(catalog).build();

    assert_eq!(translator.choice(&locale("en"), "total", 12_345, ()), "Total: 12,345");
}

#[test]
fn translate_on_a_plural_message_uses_other() {
    let translator = fixtures();
    assert_eq!(translator.translate(&locale("en"), "messages.items", [("count", 9)]), "9 items");
}

#[test]
fn more_params_beside_count() {
    let mut catalog = Catalog::new();
    catalog
        .add_json(
            &locale("en"),
            None,
            r#"{"carts": {"one": ":name has :count item", "other": ":name has :count items"}}"#,
        )
        .unwrap();
    let translator = Translator::builder().catalog(catalog).build();

    assert_eq!(translator.choice(&locale("en"), "carts", 1, [("name", "Ada")]), "Ada has 1 item");
    assert_eq!(translator.choice(&locale("en"), "carts", 4, [("name", "Ada")]), "Ada has 4 items");
}

// ------------------------------------------------------------------ numbers

#[test]
fn numbers_follow_each_locales_conventions() {
    let translator = Translator::builder().build();
    let number: Count = "1234567.891".parse().unwrap();
    let format = |tag: &str| translator.number(&locale(tag), &number);

    assert_eq!(format("en"), "1,234,567.891");
    assert_eq!(format("de"), "1.234.567,891");
    assert_eq!(format("fr"), "1\u{202f}234\u{202f}567,891");
    assert_eq!(format("en-IN"), "12,34,567.891", "lakh grouping");
    assert_eq!(format("de-CH"), "1'234'567.891");
    assert_eq!(format("ar-EG"), "١٬٢٣٤٬٥٦٧٫٨٩١", "Arabic-Indic digits");
    assert_eq!(translator.number(&locale("en"), &"-1234.5".parse().unwrap()), "-1,234.5");
    assert_eq!(translator.number(&locale("en"), &Count::from(0)), "0");
}

// ------------------------------------------------------------------ export

#[test]
fn exports_a_nested_object_with_fallbacks_applied() {
    let translator = fixtures();

    let fr = translator.export(&locale("fr"), &["nav"]);
    // fr overrides `home`; `about` comes from English.
    assert_eq!(fr, json!({"nav": {"home": "Accueil", "about": "About us"}}));

    let messages = translator.export(&locale("pt-BR"), &["messages"]);
    assert_eq!(messages["messages"]["greeting"], "Olá, :name! (Brasil)");
    assert_eq!(messages["messages"]["pt_only"], "Só em português", "from pt");
    assert_eq!(messages["messages"]["only_english"], "Only in English", "from en");
    assert_eq!(
        messages["messages"]["items"],
        json!({"one": ":count item", "other": ":count items"}),
        "a plural message stays an object of its forms"
    );
}

#[test]
fn export_filters_by_group_prefix_exactly() {
    let mut catalog = Catalog::new();
    catalog
        .add_json(&locale("en"), None, r#"{"nav": {"home": "H"}, "navigation": {"home": "N"}, "nav.top": "T"}"#)
        .unwrap();
    let translator = Translator::builder().catalog(catalog).build();

    // `nav` must not also pull in `navigation`.
    let nav = translator.export(&locale("en"), &["nav"]);
    assert!(nav.get("navigation").is_none(), "{nav}");
    assert_eq!(nav["nav"]["home"], "H");
    assert_eq!(translator.export(&locale("en"), &["navigation"]), json!({"navigation": {"home": "N"}}));
    assert_eq!(translator.export(&locale("en"), &["missing"]), json!({}));
}

#[test]
fn export_of_everything_includes_every_group() {
    let translator = fixtures();
    let all = translator.export(&locale("en"), &[]);

    assert!(all["messages"].is_object() && all["nav"].is_object());
    assert_eq!(all["Welcome to our site"], "Welcome to our site");
}

// ------------------------------------------------------------------ the bundled validation messages

#[test]
fn the_bundled_validation_messages_translate() {
    let translator = Translator::builder().bundled().build();
    let params = [("attribute", "email")];

    assert_eq!(translator.translate(&locale("en"), "validation.required", params), "The email field is required.");
    assert_eq!(translator.translate(&locale("es"), "validation.required", params), "El campo email es obligatorio.");
    assert_eq!(translator.translate(&locale("fr"), "validation.required", params), "Le champ email est obligatoire.");
    assert_eq!(translator.translate(&locale("de"), "validation.required", params), "Das Feld email ist erforderlich.");
    // A region uses its language's file.
    assert_eq!(translator.translate(&locale("es-MX"), "validation.required", params), "El campo email es obligatorio.");
}

#[test]
fn an_applications_files_override_the_bundled_ones() {
    let mut app = Catalog::new();
    app.add_json(&locale("es"), Some("validation"), r#"{"required": "¡Falta :attribute!"}"#).unwrap();
    let mut catalog = Catalog::bundled();
    catalog.append(app);
    let translator = Translator::builder().catalog(catalog).build();

    assert_eq!(translator.translate(&locale("es"), "validation.required", [("attribute", "x")]), "¡Falta x!");
    // Other keys are still the bundled ones.
    assert!(translator.translate(&locale("es"), "validation.email", [("attribute", "x")]).contains("correo"));
}

#[test]
fn bundled_then_the_application_via_the_builder() {
    let translator = Translator::builder()
        .bundled()
        .directory(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/lang"))
        .unwrap()
        .build();

    // The builder keeps bundled underneath whatever came after.
    assert!(translator.has(&locale("fr"), "validation.required"));
    assert!(translator.has(&locale("fr"), "messages.greeting"));
}

#[test]
fn a_regional_locale_writes_its_count_with_its_own_conventions() {
    // Only `de` and `en` have the message, but the visitor is Swiss or Indian: their numbers are theirs.
    let mut catalog = Catalog::new();
    catalog
        .add_json(&locale("de"), None, r#"{"items": {"one": ":count Artikel", "other": ":count Artikel"}}"#)
        .unwrap();
    catalog.add_json(&locale("en"), None, r#"{"items": {"one": ":count item", "other": ":count items"}}"#).unwrap();
    let translator = Translator::builder().catalog(catalog).build();

    assert_eq!(translator.choice(&locale("de-CH"), "items", 1_234_567, ()), "1\'234\'567 Artikel");
    assert_eq!(translator.choice(&locale("de"), "items", 1_234_567, ()), "1.234.567 Artikel");
    assert_eq!(translator.choice(&locale("en-IN"), "items", 1_234_567, ()), "12,34,567 items");
    // A different language's text keeps that language's conventions: Swiss German asking for English text.
    let mut english_only = Catalog::new();
    english_only.add_json(&locale("en"), None, r#"{"items": {"other": ":count items"}}"#).unwrap();
    let fallback = Translator::builder().catalog(english_only).build();
    assert_eq!(fallback.choice(&locale("de-CH"), "items", 1_234_567, ()), "1,234,567 items");
}
