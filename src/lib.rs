#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]

mod catalog;
mod config;
mod count;
mod detect;
mod error;
#[cfg(feature = "inertia")]
pub mod inertia;
mod locale;
mod message;
mod negotiate;
mod params;
mod provider;
mod routes;
mod scope;
mod translator;
mod validation;
#[cfg(feature = "minijinja")]
mod view;

pub use catalog::Catalog;
pub use config::{LocalizationConfig, Source};
pub use count::Count;
pub use detect::{DetectLocale, Detected, Detector};
pub use error::{LocalizationError, Result};
pub use locale::Locale;
pub use negotiate::negotiate;
pub use params::Params;
pub use provider::{LocalizationExt, LocalizationServiceProvider};
pub use routes::{LocalizedRoutes, redirect_to_locale};
pub use scope::{Scope, current_locale, locale, trans, trans_choice, trans_with};
pub use translator::{Translator, TranslatorBuilder};
pub use validation::ValidationTranslator;
