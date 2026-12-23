use std::cmp::Ordering;

use num_bigint::{BigInt, Sign};

const LARGEST_EXPONENT: i32 = 1000;
const AVERAGE_DECIMALS: u32 = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Totals {
    pub count: usize,
    pub numbers: Option<Numbers>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numbers {
    pub sum: String,
    pub average: String,
    pub least: String,
    pub greatest: String,
}

#[derive(Clone)]
struct Decimal {
    units: BigInt,
    scale: u32,
}

impl Decimal {
    fn parse(text: &str) -> Option<Self> {
        let (number, exponent) = match text.split_once(['e', 'E']) {
            Some((number, exponent)) => (number, exponent.parse::<i32>().ok()?),
            None => (text, 0),
        };
        if exponent.abs() > LARGEST_EXPONENT {
            return None;
        }
        let unsigned = number.strip_prefix(['-', '+']).unwrap_or(number);
        let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
        let digits = format!("{whole}{fraction}");
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let mut units = BigInt::parse_bytes(digits.as_bytes(), 10)?;
        if number.starts_with('-') {
            units = -units;
        }
        let scale = i32::try_from(fraction.len()).ok()? - exponent;
        match u32::try_from(scale) {
            Ok(scale) => Some(Self { units, scale }),
            Err(_) => Some(Self {
                units: units * power_of_ten(scale.unsigned_abs()),
                scale: 0,
            }),
        }
    }

    fn at_scale(&self, scale: u32) -> BigInt {
        &self.units * power_of_ten(scale.saturating_sub(self.scale))
    }

    fn compare(&self, other: &Self) -> Ordering {
        let scale = self.scale.max(other.scale);
        self.at_scale(scale).cmp(&other.at_scale(scale))
    }

    fn add(&mut self, other: &Self) {
        let scale = self.scale.max(other.scale);
        self.units = self.at_scale(scale) + other.at_scale(scale);
        self.scale = scale;
    }

    fn divide(&self, count: usize) -> Self {
        let scale = self.scale + AVERAGE_DECIMALS;
        let count = BigInt::from(count);
        let half: BigInt = &count / 2;
        let units = self.at_scale(scale);
        let units = match units.sign() {
            Sign::Minus => (units - half) / count,
            _ => (units + half) / count,
        };
        Self { units, scale }.trimmed()
    }

    fn trimmed(mut self) -> Self {
        let ten = BigInt::from(10);
        while self.scale > 0 && (&self.units % &ten).sign() == Sign::NoSign {
            self.units /= &ten;
            self.scale -= 1;
        }
        self
    }

    fn text(&self) -> String {
        let scale = self.scale as usize;
        let digits = format!("{:0>width$}", self.units.magnitude(), width = scale + 1);
        let (whole, fraction) = digits.split_at(digits.len() - scale);
        let sign = if self.units.sign() == Sign::Minus {
            "-"
        } else {
            ""
        };
        if fraction.is_empty() {
            format!("{sign}{whole}")
        } else {
            format!("{sign}{whole}.{fraction}")
        }
    }
}

fn power_of_ten(exponent: u32) -> BigInt {
    BigInt::from(10).pow(exponent)
}

struct Running<'a> {
    sum: Decimal,
    least: (Decimal, &'a str),
    greatest: (Decimal, &'a str),
}

pub fn totals<'a>(values: impl IntoIterator<Item = (&'a str, bool)>) -> Totals {
    let mut count = 0;
    let mut running: Option<Running> = None;
    let mut only_numbers = true;
    for (text, numeric) in values {
        count += 1;
        if !only_numbers {
            continue;
        }
        let Some(value) = numeric.then(|| Decimal::parse(text)).flatten() else {
            only_numbers = false;
            continue;
        };
        match &mut running {
            None => {
                running = Some(Running {
                    sum: value.clone(),
                    least: (value.clone(), text),
                    greatest: (value, text),
                })
            }
            Some(running) => {
                running.sum.add(&value);
                if value.compare(&running.least.0).is_lt() {
                    running.least = (value.clone(), text);
                }
                if value.compare(&running.greatest.0).is_gt() {
                    running.greatest = (value, text);
                }
            }
        }
    }
    let numbers = running.filter(|_| only_numbers).map(|running| Numbers {
        sum: running.sum.text(),
        average: running.sum.divide(count).text(),
        least: running.least.1.to_string(),
        greatest: running.greatest.1.to_string(),
    });
    Totals { count, numbers }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(values: &[&str]) -> Numbers {
        totals(values.iter().map(|value| (*value, true)))
            .numbers
            .unwrap()
    }

    #[test]
    fn adds_decimals_without_binary_rounding() {
        let found = numbers(&["0.1", "0.2", "12345678901234567890.05"]);
        assert_eq!(found.sum, "12345678901234567890.35");
        assert_eq!(found.least, "0.1");
        assert_eq!(found.greatest, "12345678901234567890.05");
        assert_eq!(numbers(&["0.10", "0.20"]).sum, "0.30");
    }

    #[test]
    fn averages_and_orders_signed_values() {
        let found = numbers(&["-5", "2", "2"]);
        assert_eq!(found.sum, "-1");
        assert_eq!(found.average, "-0.333333");
        assert_eq!(found.least, "-5");
        assert_eq!(found.greatest, "2");
        assert_eq!(numbers(&["1", "2"]).average, "1.5");
        assert_eq!(numbers(&["2", "0"]).average, "1");
        assert_eq!(numbers(&["-0.5", "-0.25"]).sum, "-0.75");
        assert_eq!(numbers(&["1.5e3", "2e-2"]).sum, "1500.02");
    }

    #[test]
    fn only_counts_when_anything_is_not_a_number() {
        for other in [
            ("abc", true),
            ("NaN", true),
            ("7", false),
            ("1e99999", true),
        ] {
            let found = totals([("1", true), other, ("2", true)]);
            assert_eq!(found.count, 3);
            assert_eq!(found.numbers, None);
        }
        assert_eq!(totals([]).count, 0);
    }
}
