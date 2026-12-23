pub fn grouped(number: u64, separator: char) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(separator);
        }
        text.push(digit);
    }
    text
}

pub fn compact(number: u64, decimal: char) -> String {
    let scaled = |unit: u64, suffix: &str| {
        let tenths = (number as f64 / unit as f64 * 10.).round() / 10.;
        format!("{tenths}{suffix}").replace('.', &decimal.to_string())
    };
    match number {
        0..1_000 => number.to_string(),
        1_000..999_950 => scaled(1_000, "k"),
        _ => scaled(1_000_000, "M"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_thousands_with_the_given_separator() {
        assert_eq!(grouped(5, '.'), "5");
        assert_eq!(grouped(1_000, ','), "1,000");
        assert_eq!(grouped(100_000, '.'), "100.000");
        assert_eq!(grouped(1_234_567, ','), "1,234,567");
    }

    #[test]
    fn compacts_without_a_trailing_zero() {
        assert_eq!(compact(320, '.'), "320");
        assert_eq!(compact(4_200, '.'), "4.2k");
        assert_eq!(compact(100_000, ','), "100k");
        assert_eq!(compact(999_999, '.'), "1M");
    }
}
