//! Per-language formatting without ICU, matching the prototype (`docs/design/v1/app.js`).

use crate::i18n::Lang;

const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

/// Decimal units with at most one fraction digit: `13,9 GB` (pt-BR, es), `13.9 GB` (en).
pub fn bytes(n: u64, lang: Lang) -> String {
    // Precision loss only above 2^53 bytes (8 PiB), far beyond any Drive quota.
    #[allow(clippy::cast_precision_loss)]
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    let mut rounded = (value * 10.0).round() / 10.0;
    if rounded >= 1000.0 && unit < UNITS.len() - 1 {
        rounded = ((rounded / 1000.0) * 10.0).round() / 10.0;
        unit += 1;
    }
    format!("{} {}", decimal1(rounded, lang), UNITS[unit])
}

/// Number with at most one fraction digit and the language's decimal separator.
pub fn decimal1(value: f64, lang: Lang) -> String {
    let text = if value.fract().abs() < f64::EPSILON {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    };
    match lang {
        Lang::En => text,
        Lang::PtBr | Lang::Es => text.replace('.', ","),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_per_language() {
        assert_eq!(bytes(0, Lang::PtBr), "0 B");
        assert_eq!(bytes(999, Lang::En), "999 B");
        assert_eq!(bytes(1_500, Lang::PtBr), "1,5 KB");
        assert_eq!(bytes(1_500, Lang::En), "1.5 KB");
        assert_eq!(bytes(13_900_000_000, Lang::Es), "13,9 GB");
        assert_eq!(bytes(15_000_000_000, Lang::PtBr), "15 GB");
        assert_eq!(bytes(38_200_000_000, Lang::En), "38.2 GB");
        assert_eq!(bytes(2_000_000_000_000, Lang::En), "2 TB");
    }

    #[test]
    fn rounding_carries_to_next_unit() {
        assert_eq!(bytes(999_960, Lang::En), "1 MB");
        assert_eq!(bytes(999_940, Lang::En), "999.9 KB");
    }
}
