use std::str::FromStr;

use fixed_decimal::Decimal;

use crate::error::LocalizationError;

/// The number a plural message counts, such as `1`, `5`, or `1.5`.
///
/// It is exact: `1.0` and `1` are different counts, because several languages use a different
/// plural form for `1.0 items` than for `1 item`. There is no `From<f64>`; parse text instead.
///
/// ```
/// use laravel_localization::Count;
///
/// assert_eq!(Count::from(3).to_string(), "3");
/// let count: Count = "1.5".parse()?;
/// assert_eq!(count.to_string(), "1.5");
/// # Ok::<_, laravel_localization::LocalizationError>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Count(pub(crate) Decimal);

impl Count {
    /// The count as a whole number, when it is one and has no fraction digits. `1.0` is not.
    pub(crate) fn integer(&self) -> Option<i64> {
        let text = self.0.to_string();
        if text.contains('.') { None } else { text.parse().ok() }
    }
}

macro_rules! integer_counts {
    ($($integer:ty),* $(,)?) => {
        $(
            impl From<$integer> for Count {
                fn from(count: $integer) -> Self {
                    Self(Decimal::from(count))
                }
            }
        )*
    };
}

integer_counts!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize);

impl FromStr for Count {
    type Err = LocalizationError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Decimal::try_from_str(text.trim())
            .map(Self)
            .map_err(|_| LocalizationError::InvalidCount { count: text.to_owned() })
    }
}

impl std::fmt::Display for Count {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_come_from_integers_and_text() {
        assert_eq!(Count::from(0).to_string(), "0");
        assert_eq!(Count::from(-5_i64).to_string(), "-5");
        assert_eq!(Count::from(7_usize).to_string(), "7");
        assert_eq!("1.5".parse::<Count>().unwrap().to_string(), "1.5");
        assert_eq!("  12 ".parse::<Count>().unwrap().to_string(), "12");
    }

    #[test]
    fn rejects_text_that_is_not_a_number() {
        for bad in ["", "abc", "1,5", "1e", "--1", "NaN", "1.2.3"] {
            assert!(matches!(bad.parse::<Count>(), Err(LocalizationError::InvalidCount { .. })), "{bad:?}");
        }
    }

    #[test]
    fn only_a_whole_count_without_fraction_digits_is_an_integer() {
        assert_eq!(Count::from(3).integer(), Some(3));
        assert_eq!(Count::from(0).integer(), Some(0));
        assert_eq!("1.0".parse::<Count>().unwrap().integer(), None);
        assert_eq!("1.5".parse::<Count>().unwrap().integer(), None);
    }
}
