//! Shared input limits. UI adapters and model validation use these Garde rules.

use garde::Error;

pub const MAX_BILL_AMOUNT_CENTS: i64 = unbill_model_verified::ledger::check::MAX_AMOUNT_CENTS;
pub const MAX_BILL_DESCRIPTION_BYTES: usize = 1000;
pub const MAX_NAME_BYTES: usize = 100;
pub const MAX_DEVICE_NAME_CHARS: usize = 100;
pub const BILL_AMOUNT_ERROR: &str = "Amount must be between -20,000,000.00 and 20,000,000.00.";
pub const BILL_DESCRIPTION_ERROR: &str = "Description must contain 1 to 1000 UTF-8 bytes.";
pub const SHARE_WEIGHT_ERROR: &str = "Shares must be whole numbers from 1 to 4294967295.";
pub const LEDGER_NAME_ERROR: &str = "Ledger name must contain 1 to 100 UTF-8 bytes.";
pub const USER_NAME_ERROR: &str = "User name must contain 1 to 100 UTF-8 bytes.";
pub const DEVICE_NAME_ERROR: &str = "Device name must contain 1 to 100 characters.";

const AMOUNT_OVERFLOW: &str = "Amount is too large.";

// sirno:witness:unbill-model:begin
/// Evaluate a sum or difference, allowing a sign on the first term. The
/// caller chooses the unit for each term and validates the final result.
fn evaluate_expression(
    input: &str,
    overflow: &'static str,
    parse_term: impl Fn(&str) -> Result<i64, &'static str>,
) -> Result<i64, &'static str> {
    let mut input = input.trim();
    let mut total = 0_i64;
    loop {
        let subtract = input.starts_with('-');
        let terms = input.strip_prefix(['+', '-']).unwrap_or(input);
        let (term, rest) = terms.split_at(terms.find(['+', '-']).unwrap_or(terms.len()));
        let value = parse_term(term.trim())?;
        total = if subtract {
            total.checked_sub(value)
        } else {
            total.checked_add(value)
        }
        .ok_or(overflow)?;
        if rest.is_empty() {
            return Ok(total);
        }
        input = rest;
    }
}

/// Evaluate decimal terms in cents, without rounding through floating point.
pub fn parse_bill_amount_text(input: &str) -> Result<i64, String> {
    let cents = evaluate_expression(input, AMOUNT_OVERFLOW, parse_amount_term)?;
    bill_amount(cents)?;
    Ok(cents)
}

pub fn parse_share_weight_text(input: &str) -> Result<u32, String> {
    let result = evaluate_expression(input, SHARE_WEIGHT_ERROR, |term| {
        term.parse().map_err(|_| SHARE_WEIGHT_ERROR)
    })?;
    let weight = u32::try_from(result).map_err(|_| SHARE_WEIGHT_ERROR)?;
    share_weight(weight)?;
    Ok(weight)
}
// sirno:witness:unbill-model:end

fn parse_amount_term(term: &str) -> Result<i64, &'static str> {
    let (units, fraction) = term.split_once(['.', ',']).unwrap_or((term, ""));
    if units.is_empty()
        || !units
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return Err("Enter a valid amount, such as 12.50.");
    }
    let fractional_cents = match fraction.len() {
        0 => 0,
        1 | 2 => fraction
            .parse::<i64>()
            .ok()
            .and_then(|value| value.checked_mul(if fraction.len() == 1 { 10 } else { 1 }))
            .ok_or(AMOUNT_OVERFLOW)?,
        _ => return Err("Use at most two decimal places."),
    };
    units
        .parse::<i64>()
        .ok()
        .and_then(|whole| whole.checked_mul(100))
        .and_then(|whole_cents| whole_cents.checked_add(fractional_cents))
        .ok_or(AMOUNT_OVERFLOW)
}

pub fn bill_amount(value: i64) -> Result<(), String> {
    bill_amount_rule(&value, &()).map_err(|_| BILL_AMOUNT_ERROR.to_owned())
}

pub fn bill_description(value: &str) -> Result<(), String> {
    bill_description_rule(value, &()).map_err(|_| BILL_DESCRIPTION_ERROR.to_owned())
}

pub fn share_weight(value: u32) -> Result<(), String> {
    share_weight_rule(&value, &()).map_err(|_| SHARE_WEIGHT_ERROR.to_owned())
}

pub fn ledger_name(value: &str) -> Result<(), String> {
    ledger_name_rule(value, &()).map_err(|_| LEDGER_NAME_ERROR.to_owned())
}

pub fn user_name(value: &str) -> Result<(), String> {
    user_name_rule(value, &()).map_err(|_| USER_NAME_ERROR.to_owned())
}

pub fn device_name(value: &str) -> Result<(), String> {
    device_name_rule(value, &()).map_err(|_| DEVICE_NAME_ERROR.to_owned())
}

pub(crate) fn bill_amount_rule(value: &i64, _: &()) -> Result<(), Error> {
    garde::rules::range::apply(
        value,
        (Some(-MAX_BILL_AMOUNT_CENTS), Some(MAX_BILL_AMOUNT_CENTS)),
    )
}

pub(crate) fn bill_description_rule(value: &str, _: &()) -> Result<(), Error> {
    garde::rules::length::simple::apply(&value, (1, MAX_BILL_DESCRIPTION_BYTES))
}

pub(crate) fn share_weight_rule(value: &u32, _: &()) -> Result<(), Error> {
    garde::rules::range::apply(value, (Some(1), None))
}

pub(crate) fn ledger_name_rule(value: &str, _: &()) -> Result<(), Error> {
    garde::rules::length::simple::apply(&value, (1, MAX_NAME_BYTES))
}

pub(crate) fn user_name_rule(value: &str, _: &()) -> Result<(), Error> {
    garde::rules::length::simple::apply(&value, (1, MAX_NAME_BYTES))
}

pub(crate) fn device_name_rule(value: &str, _: &()) -> Result<(), Error> {
    garde::rules::length::chars::apply(&value, (1, MAX_DEVICE_NAME_CHARS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_boundaries_match_the_verified_model() {
        assert!(bill_amount(0).is_ok());
        assert!(bill_amount(MAX_BILL_AMOUNT_CENTS).is_ok());
        assert!(bill_amount(-MAX_BILL_AMOUNT_CENTS).is_ok());
        assert!(bill_amount(-MAX_BILL_AMOUNT_CENTS - 1).is_err());
        assert!(bill_amount(i64::MIN).is_err());
        assert!(bill_amount(MAX_BILL_AMOUNT_CENTS + 1).is_err());
        assert!(ledger_name(&"é".repeat(50)).is_ok());
        assert_eq!(
            ledger_name(&"é".repeat(51)),
            Err(LEDGER_NAME_ERROR.to_owned())
        );
        assert_eq!(user_name(""), Err(USER_NAME_ERROR.to_owned()));
        assert!(device_name(&"é".repeat(100)).is_ok());
        assert_eq!(
            device_name(&"é".repeat(101)),
            Err(DEVICE_NAME_ERROR.to_owned())
        );
        assert_eq!(bill_description(""), Err(BILL_DESCRIPTION_ERROR.to_owned()));
        assert_eq!(share_weight(0), Err(SHARE_WEIGHT_ERROR.to_owned()));
        assert_eq!(parse_bill_amount_text("12,5"), Ok(1250));
        assert_eq!(parse_bill_amount_text("0.00"), Ok(0));
        assert_eq!(
            parse_bill_amount_text("20000000.00"),
            Ok(MAX_BILL_AMOUNT_CENTS)
        );
        assert_eq!(
            parse_bill_amount_text("20000000.01"),
            Err(BILL_AMOUNT_ERROR.to_owned())
        );
        assert_eq!(parse_bill_amount_text("-0.01"), Ok(-1));
        assert_eq!(
            parse_bill_amount_text("12.345"),
            Err("Use at most two decimal places.".to_owned())
        );
    }

    #[test]
    fn share_expressions_require_a_positive_whole_result() {
        assert_eq!(parse_share_weight_text("-2 + 3"), Ok(1));
        assert_eq!(parse_share_weight_text("4294967296-1"), Ok(u32::MAX));
        for text in [
            "0",
            "3-3",
            "2-5",
            "1.5+2",
            "1+",
            "3--1",
            "4294967296",
            "9223372036854775807+1",
        ] {
            assert_eq!(
                parse_share_weight_text(text),
                Err(SHARE_WEIGHT_ERROR.to_owned()),
                "{text}"
            );
        }
    }

    #[test]
    fn signed_amount_expressions_use_exact_cents_and_validate_the_result() {
        for (text, cents) in [
            (" 12.50 + 2,5 - 15.01 ", -1),
            ("-1.20 + 1.1 + 0.10", 0),
            ("+0.1 + 0.2", 30),
            ("1-3+4", 200),
            ("-20000001+1", -MAX_BILL_AMOUNT_CENTS),
        ] {
            assert_eq!(parse_bill_amount_text(text), Ok(cents), "{text}");
        }
        for text in [
            "",
            "-",
            "1 +",
            "3--1",
            "1+-2",
            "0.001-0.001",
            "1 2",
            "1*2",
            "-20000000-0.01",
            "92233720368547758.07+0.01-0.01",
            "1+💰",
        ] {
            assert!(parse_bill_amount_text(text).is_err(), "{text}");
        }
    }
}
