//! The locale of the request being handled, and `trans` functions that use it.

use std::future::Future;
use std::sync::Arc;

use crate::count::Count;
use crate::locale::Locale;
use crate::params::Params;
use crate::translator::Translator;

/// The translator and locale of the request being handled.
///
/// The [`DetectLocale`](crate::DetectLocale) middleware sets it around the rest of the request, so
/// [`trans`], [`trans_choice`], and [`locale`] work anywhere inside a handler or a view without
/// being passed anything.
///
/// A scope follows the request's task. Work that you [spawn](laravel::task::spawn) runs in a
/// task of its own and does not inherit it: capture the scope first with [`Scope::current`], then
/// run the work inside it with [`Scope::run`].
///
/// ```ignore
/// let scope = Scope::current();
/// laravel::task::spawn(async move {
///     let work = async { send_receipt().await };
///     match scope {
///         Some(scope) => scope.run(work).await,
///         None => work.await,
///     }
/// });
/// ```
#[derive(Clone, Debug)]
pub struct Scope {
    translator: Translator,
    locale: Locale,
    supported: Option<Arc<Vec<Locale>>>,
}

tokio::task_local! {
    static SCOPE: Scope;
}

impl Scope {
    /// A scope for a translator and a locale.
    #[must_use]
    pub const fn new(translator: Translator, locale: Locale) -> Self {
        Self { translator, locale, supported: None }
    }

    /// The same scope, knowing which locales the application offers. The middleware sets this, so
    /// [`inertia::shared`](crate::inertia::shared) can list them.
    #[must_use]
    pub fn with_supported(mut self, supported: Vec<Locale>) -> Self {
        self.supported = Some(Arc::new(supported));
        self
    }

    /// The locales the application offers, when the scope knows them.
    #[must_use]
    pub fn supported(&self) -> Option<&[Locale]> {
        self.supported.as_deref().map(Vec::as_slice)
    }

    /// The scope of the current task, if it is inside one.
    #[must_use]
    pub fn current() -> Option<Self> {
        SCOPE.try_with(Self::clone).ok()
    }

    /// The translator.
    #[must_use]
    pub const fn translator(&self) -> &Translator {
        &self.translator
    }

    /// The locale.
    #[must_use]
    pub const fn locale(&self) -> &Locale {
        &self.locale
    }

    /// Runs a future inside this scope.
    pub async fn run<F: Future>(self, future: F) -> F::Output {
        SCOPE.scope(self, future).await
    }
}

/// The locale of the current request, or `None` outside one.
#[must_use]
pub fn current_locale() -> Option<Locale> {
    SCOPE.try_with(|scope| scope.locale.clone()).ok()
}

/// The locale of the current request, or English outside one.
#[must_use]
pub fn locale() -> Locale {
    current_locale().unwrap_or_else(Locale::english)
}

/// Translates a key into the current request's locale. Outside a request, and for a key with no
/// translation, it returns the key.
///
/// ```
/// use laravel_localization::{Catalog, Locale, Scope, Translator, trans};
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), laravel_localization::LocalizationError> {
/// let mut catalog = Catalog::new();
/// catalog.add_json(&Locale::parse("fr")?, None, r#"{"hello": "Bonjour"}"#)?;
/// let translator = Translator::builder().catalog(catalog).build();
///
/// assert_eq!(trans("hello"), "hello"); // not inside a request
///
/// let scope = Scope::new(translator, Locale::parse("fr")?);
/// scope.run(async { assert_eq!(trans("hello"), "Bonjour") }).await;
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn trans(key: &str) -> String {
    trans_with(key, ())
}

/// Translates a key with placeholder values. See [`trans`].
#[must_use]
pub fn trans_with(key: &str, params: impl Into<Params>) -> String {
    let params = params.into();

    SCOPE.try_with(|scope| scope.translator.translate(&scope.locale, key, params)).unwrap_or_else(|_| key.to_owned())
}

/// Translates a plural message for a count. See [`Translator::choice`].
#[must_use]
pub fn trans_choice(key: &str, count: impl Into<Count>, params: impl Into<Params>) -> String {
    let (count, params) = (count.into(), params.into());

    SCOPE
        .try_with(|scope| scope.translator.choice(&scope.locale, key, count, params))
        .unwrap_or_else(|_| key.to_owned())
}

/// Translates a key into the current locale, with optional `name = value` placeholders.
///
/// ```ignore
/// use laravel_localization::t;
///
/// let title = t!("messages.welcome");
/// let greeting = t!("messages.greeting", name = user.name, count = 3);
/// ```
#[macro_export]
macro_rules! t {
    ($key:expr $(,)?) => {
        $crate::trans($key)
    };
    ($key:expr, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::trans_with($key, $crate::Params::new()$(.with(stringify!($name), $value))+)
    };
}

/// Translates a plural message for a count, with optional `name = value` placeholders.
///
/// ```ignore
/// use laravel_localization::tc;
///
/// let line = tc!("messages.apples", cart.len());
/// let line = tc!("messages.carts", cart.len(), owner = user.name);
/// ```
#[macro_export]
macro_rules! tc {
    ($key:expr, $count:expr $(,)?) => {
        $crate::trans_choice($key, $count, ())
    };
    ($key:expr, $count:expr, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::trans_choice($key, $count, $crate::Params::new()$(.with(stringify!($name), $value))+)
    };
}
