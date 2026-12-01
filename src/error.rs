use std::fmt;
use std::path::PathBuf;

/// What can go wrong when loading translations or reading a locale.
///
/// Translating itself never fails: a missing key returns the key. These errors come from the
/// edges, such as a tag that isn't a locale or a translation file that can't be read.
///
/// The enum is `#[non_exhaustive]`: match it with a wildcard arm. It implements
/// [`std::error::Error`], so `?` converts it into `laravel::Error`.
#[derive(Debug)]
#[non_exhaustive]
pub enum LocalizationError {
    /// The text isn't a locale, such as `en`, `fr-CA`, or `zh-Hant-TW`.
    InvalidLocale {
        /// The text that was given.
        tag: String,
    },
    /// The text isn't a number that a plural rule can use, such as `3` or `1.5`.
    InvalidCount {
        /// The text that was given.
        count: String,
    },
    /// A translation file couldn't be read.
    Io {
        /// The file or directory.
        path: PathBuf,
        /// Why.
        source: std::io::Error,
    },
    /// A translation file isn't valid.
    InvalidFile {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        message: String,
    },
}

impl fmt::Display for LocalizationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLocale { tag } => write!(f, "`{tag}` is not a valid locale, such as `en` or `fr-CA`"),
            Self::InvalidCount { count } => write!(f, "`{count}` is not a number a plural rule can use"),
            Self::Io { path, source } => write!(f, "cannot read translations at {}: {source}", path.display()),
            Self::InvalidFile { path, message } => {
                write!(f, "invalid translation file {}: {message}", path.display())
            }
        }
    }
}

impl std::error::Error for LocalizationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// A `Result` whose error is [`LocalizationError`].
pub type Result<T, E = LocalizationError> = std::result::Result<T, E>;
