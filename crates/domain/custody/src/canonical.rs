//! JSON canónico (RFC 8785).

use std::fmt;

use serde_json::{Number, Value};

/// Maior inteiro que um número JSON representa sem perda (RFC 8785, secção 3.2.2.3).
const MAX_INTEGER: u64 = (1 << 53) - 1;

/// O valor tem um número fracionário ou grande de mais. Esses vão como texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotCanonical;

impl fmt::Display for NotCanonical {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("number has no canonical form")
    }
}

impl std::error::Error for NotCanonical {}

/// Forma canónica de `value`.
///
/// # Errors
/// Se houver um número que não seja um inteiro até 2^53 - 1: a cadeia não precisa de outros.
pub fn canonical(value: &Value) -> Result<String, NotCanonical> {
    let mut out = Vec::new();
    write(value, &mut out)?;
    String::from_utf8(out).map_err(|_| NotCanonical)
}

fn write(value: &Value, out: &mut Vec<u8>) -> Result<(), NotCanonical> {
    match value {
        // O serde_json escapa o texto como o RFC 8785 exige; um teste confirma-o.
        Value::Null | Value::Bool(_) | Value::String(_) => scalar(value, out)?,
        Value::Number(number) if is_safe_integer(number) => scalar(value, out)?,
        Value::Number(_) => return Err(NotCanonical),
        Value::Array(items) => {
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write(item, out)?;
            }
            out.push(b']');
        }
        Value::Object(fields) => {
            // A ordem é a das unidades UTF-16, diferente da ordem dos bytes UTF-8.
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
            out.push(b'{');
            for (index, (name, item)) in fields.into_iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                scalar(name, out)?;
                out.push(b':');
                write(item, out)?;
            }
            out.push(b'}');
        }
    }
    Ok(())
}

fn scalar(value: &impl serde::Serialize, out: &mut Vec<u8>) -> Result<(), NotCanonical> {
    serde_json::to_writer(out, value).map_err(|_| NotCanonical)
}

fn is_safe_integer(number: &Number) -> bool {
    number
        .as_u64()
        .or_else(|| number.as_i64().map(i64::unsigned_abs))
        .is_some_and(|magnitude| magnitude <= MAX_INTEGER)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn strings_are_escaped_as_in_rfc_8785() {
        // Secção 3.2.2.2 do RFC, mais os restantes escapes curtos e o DEL, que não se escapa.
        let value = json!("\u{20ac}$\u{f}\nA'B\"\\\\\"/\u{8}\t\u{c}\r\u{7f}\u{2028}");
        assert_eq!(
            canonical(&value).unwrap(),
            "\"\u{20ac}$\\u000f\\nA'B\\\"\\\\\\\\\\\"/\\b\\t\\f\\r\u{7f}\u{2028}\""
        );
    }

    #[test]
    fn keys_are_sorted_by_utf16_code_units() {
        // Exemplo da secção 3.2.3 do RFC.
        let value = json!({
            "\u{20ac}": "Euro Sign", "\r": "Carriage Return",
            "\u{fb33}": "Hebrew Letter Dalet With Dagesh", "1": "One",
            "\u{1f600}": "Emoji: Grinning Face", "\u{80}": "Control",
            "\u{f6}": "Latin Small Letter O With Diaeresis",
        });
        let text = canonical(&value).unwrap();
        let order = [
            "Carriage", "One", "Control", "Latin", "Euro", "Emoji", "Hebrew",
        ];
        let positions: Vec<_> = order.iter().map(|name| text.find(name).unwrap()).collect();
        assert!(positions.is_sorted(), "{text}");
    }

    #[test]
    fn nested_values_have_no_spaces() {
        let value = json!({"b": [1, -2, true, null], "a": {"d": 0, "c": []}});
        assert_eq!(
            canonical(&value).unwrap(),
            r#"{"a":{"c":[],"d":0},"b":[1,-2,true,null]}"#
        );
    }

    #[test]
    fn numbers_without_an_exact_form_are_refused() {
        assert!(canonical(&json!(MAX_INTEGER)).is_ok());
        assert!(canonical(&json!(-9_007_199_254_740_991_i64)).is_ok());
        for value in [json!(MAX_INTEGER + 1), json!(i64::MIN), json!([1.5])] {
            assert_eq!(canonical(&value), Err(NotCanonical), "{value}");
        }
    }
}
