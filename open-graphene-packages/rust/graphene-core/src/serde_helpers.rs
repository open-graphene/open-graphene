//! Shared serde helpers for decoding Graphene wire values that are typed the same
//! way across every chain.

use serde::Deserialize;

/// Deserialize an `i64` that may arrive as a JSON number or a decimal string.
///
/// Graphene's `share_type` (signed 64-bit) is serialized as a JSON number for small
/// magnitudes and as a decimal string for large ones; accept both. "Large" starts just
/// above `u32::MAX` - see the note on the unsigned helper below. This is shared
/// typing common to every chain, so it lives in core rather than being re-implemented
/// per API module.
pub fn deserialize_i64_from_number_or_decimal_string<'de, D>(
    deserializer: D,
) -> Result<i64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumberOrString {
        Number(i64),
        Text(String),
    }

    match NumberOrString::deserialize(deserializer)? {
        NumberOrString::Number(value) => Ok(value),
        NumberOrString::Text(text) => text.trim().parse().map_err(serde::de::Error::custom),
    }
}

/// Deserialize a `u64` that arrives either as a JSON number or as a decimal string.
///
/// fc renders large unsigned integers as strings, so that a consumer reading JSON with doubles
/// cannot silently round them. The switch happens **above `u32::MAX`, not at 2^53**: measured
/// against a live node, `2^32 + 1` already comes back quoted. Which side of that line a value
/// falls on depends on the value, not the field, so any u64 can arrive either way - `symbol3`
/// in the asset creation fee is a string on one chain and a number on another purely because of
/// what it was set to.
///
/// Assuming the higher threshold is a trap worth naming: it makes anything between 2^32 and 2^53
/// look safe to read as a plain number, and it is not.
pub fn deserialize_u64_from_number_or_decimal_string<'de, D>(
    deserializer: D,
) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumberOrString {
        Number(u64),
        Text(String),
    }

    match NumberOrString::deserialize(deserializer)? {
        NumberOrString::Number(value) => Ok(value),
        NumberOrString::Text(text) => text.trim().parse().map_err(serde::de::Error::custom),
    }
}

/// Deserialize an optional `i64` that may arrive as a JSON number or a decimal string, as
/// [`deserialize_i64_from_number_or_decimal_string`] does for a required one. fc omits an absent
/// optional, so the field also needs `#[serde(default)]`; `null` reads as absent too.
pub fn deserialize_optional_i64_from_number_or_decimal_string<'de, D>(
    deserializer: D,
) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    struct Present(
        #[serde(deserialize_with = "deserialize_i64_from_number_or_decimal_string")] i64,
    );

    let present: Option<Present> = Option::deserialize(deserializer)?;
    Ok(present.map(|Present(value)| value))
}

/// Deserialize an optional `u64` that may arrive as a JSON number or a decimal string, as
/// [`deserialize_u64_from_number_or_decimal_string`] does for a required one. fc omits an absent
/// optional, so the field also needs `#[serde(default)]`; `null` reads as absent too.
pub fn deserialize_optional_u64_from_number_or_decimal_string<'de, D>(
    deserializer: D,
) -> Result<Option<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    struct Present(
        #[serde(deserialize_with = "deserialize_u64_from_number_or_decimal_string")] u64,
    );

    let present: Option<Present> = Option::deserialize(deserializer)?;
    Ok(present.map(|Present(value)| value))
}

/// The largest integer every JSON client reads exactly, JavaScript's and Dart's on the web
/// among them: 2^53 − 1.
pub const LARGEST_SAFE_INTEGER: i64 = (1 << 53) - 1;

/// Serialize a `share_type` amount as a JSON number, refusing one beyond ±(2^53 − 1).
///
/// The chain keeps every amount within `GRAPHENE_MAX_SHARE_SUPPLY`, below 2^53, so the refusal
/// guards a value the chain never holds. It keeps the bindings' schema of an amount, a number
/// within ±(2^53 − 1), true: a larger number would reach a JavaScript client rounded.
pub fn serialize_i64_as_safe_integer<S>(value: &i64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    if value.unsigned_abs() > LARGEST_SAFE_INTEGER as u64 {
        return Err(serde::ser::Error::custom(format!(
            "the amount {value} is beyond 2^53 - 1, which every JSON client reads exactly"
        )));
    }

    serializer.serialize_i64(*value)
}

/// [`serialize_i64_as_safe_integer`] of an optional amount; `None` writes `null`, though a field
/// that skips `None` never calls it then.
pub fn serialize_optional_i64_as_safe_integer<S>(
    value: &Option<i64>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    match value {
        Some(value) => serialize_i64_as_safe_integer(value, serializer),
        None => serializer.serialize_none(),
    }
}

/// Serialize a signed 64-bit integer as a decimal string, e.g. `"-12"`, which every JSON client
/// reads exactly whatever its size. fc reads a decimal string into an integer as it reads a
/// number (`fc::variant::as_int64`), and writes any value beyond 2^31 so itself.
pub fn serialize_i64_as_decimal_string<S>(value: &i64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serializer.serialize_str(&value.to_string())
}

/// [`serialize_i64_as_decimal_string`] of an optional integer; `None` writes `null`.
pub fn serialize_optional_i64_as_decimal_string<S>(
    value: &Option<i64>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    match value {
        Some(value) => serialize_i64_as_decimal_string(value, serializer),
        None => serializer.serialize_none(),
    }
}

/// Serialize an unsigned 64-bit integer as a decimal string, e.g. `"18446744073709551615"`.
/// fc reads it as it reads a number (`fc::variant::as_uint64`), and writes any value beyond
/// 2^32 so itself.
pub fn serialize_u64_as_decimal_string<S>(value: &u64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serializer.serialize_str(&value.to_string())
}

/// [`serialize_u64_as_decimal_string`] of an optional integer; `None` writes `null`.
pub fn serialize_optional_u64_as_decimal_string<S>(
    value: &Option<u64>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    match value {
        Some(value) => serialize_u64_as_decimal_string(value, serializer),
        None => serializer.serialize_none(),
    }
}

/// Deserialize fixed-length bytes that arrive either as a hex string or a JSON byte array.
///
/// Graphene serializes fixed-byte fields (object ids, keys, hashes) as lowercase hex on the
/// wire but as a `[u8]` array in some contexts; accept both and enforce `expected_len`. Shared
/// typing common to every chain — the generated bindings re-export this rather than re-emitting
/// it per chain.
pub fn deserialize_fixed_bytes_from_hex_string_or_byte_array<'de, D>(
    deserializer: D,
    expected_len: usize,
) -> Result<Vec<u8>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    let bytes = match value {
        serde_json::Value::String(value) => {
            decode_hex_bytes(&value).map_err(serde::de::Error::custom)?
        }
        serde_json::Value::Array(values) => values
            .into_iter()
            .map(|value| match value {
                serde_json::Value::Number(number) => number
                    .as_u64()
                    .and_then(|value| u8::try_from(value).ok())
                    .ok_or_else(|| {
                        serde::de::Error::custom(format!(
                            "expected byte value 0..255, got {number}"
                        ))
                    }),
                other => Err(serde::de::Error::custom(format!(
                    "expected byte value, got {other}"
                ))),
            })
            .collect::<Result<Vec<u8>, D::Error>>()?,
        other => {
            return Err(serde::de::Error::custom(format!(
                "expected fixed bytes as hex string or byte array, got {other}"
            )));
        }
    };
    if bytes.len() != expected_len {
        return Err(serde::de::Error::custom(format!(
            "expected {expected_len} fixed bytes, got {}",
            bytes.len()
        )));
    }
    Ok(bytes)
}

/// Deserialize variable-length bytes that arrive either as a hex string or a JSON byte array.
///
/// Like [`deserialize_fixed_bytes_from_hex_string_or_byte_array`] but without a length check, for
/// `bytes`/`vector<char>` fields (HTLC preimages, memo messages, custom data).
pub fn deserialize_bytes_from_hex_string_or_byte_array<'de, D>(
    deserializer: D,
) -> Result<Vec<u8>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::String(value) => {
            decode_hex_bytes(&value).map_err(serde::de::Error::custom)
        }
        serde_json::Value::Array(values) => values
            .into_iter()
            .map(|value| match value {
                serde_json::Value::Number(number) => number
                    .as_u64()
                    .and_then(|value| u8::try_from(value).ok())
                    .ok_or_else(|| {
                        serde::de::Error::custom(format!(
                            "expected byte value 0..255, got {number}"
                        ))
                    }),
                other => Err(serde::de::Error::custom(format!(
                    "expected byte value, got {other}"
                ))),
            })
            .collect::<Result<Vec<u8>, D::Error>>(),
        other => Err(serde::de::Error::custom(format!(
            "expected bytes as hex string or byte array, got {other}"
        ))),
    }
}

/// Serialize bytes as the lowercase hex string Graphene expects on the wire.
///
/// The serialize counterpart to the hex byte decoders; the generated bindings use it for
/// `bytes`/`fixed_bytes` fields and hash payloads so broadcasts match the node's JSON.
pub fn serialize_bytes_as_hex<S>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serializer.serialize_str(&bytes_to_hex(bytes))
}

/// Lowercase hex encoding of `bytes`.
pub fn bytes_to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn decode_hex_bytes(value: &str) -> Result<Vec<u8>, String> {
    if !value.len().is_multiple_of(2) {
        return Err("hex string has odd length".to_string());
    }
    (0..value.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&value[index..index + 2], 16).map_err(|error| error.to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Wrapper {
        #[serde(deserialize_with = "deserialize_i64_from_number_or_decimal_string")]
        value: i64,
    }

    #[test]
    fn decodes_from_json_number() {
        let wrapper: Wrapper = serde_json::from_str(r#"{"value": 5000}"#).unwrap();
        assert_eq!(wrapper.value, 5000);
    }

    #[test]
    fn decodes_from_decimal_string() {
        let wrapper: Wrapper = serde_json::from_str(r#"{"value": "9223372036854775807"}"#).unwrap();
        assert_eq!(wrapper.value, i64::MAX);
    }

    #[test]
    fn rejects_non_numeric_string() {
        let result: Result<Wrapper, _> = serde_json::from_str(r#"{"value": "nope"}"#);
        assert!(result.is_err());
    }

    #[derive(Deserialize)]
    struct OptionalWrapper {
        #[serde(
            default,
            deserialize_with = "deserialize_optional_i64_from_number_or_decimal_string"
        )]
        signed: Option<i64>,
        #[serde(
            default,
            deserialize_with = "deserialize_optional_u64_from_number_or_decimal_string"
        )]
        unsigned: Option<u64>,
    }

    #[test]
    fn decodes_optionals_from_number_string_or_absence() {
        let from_numbers: OptionalWrapper =
            serde_json::from_str(r#"{"signed": 5000, "unsigned": 7}"#).unwrap();
        let from_strings: OptionalWrapper =
            serde_json::from_str(r#"{"signed": "4294967297", "unsigned": "18446744073709551615"}"#)
                .unwrap();
        let absent: OptionalWrapper = serde_json::from_str(r#"{}"#).unwrap();
        let null: OptionalWrapper =
            serde_json::from_str(r#"{"signed": null, "unsigned": null}"#).unwrap();
        let not_a_number: Result<OptionalWrapper, _> =
            serde_json::from_str(r#"{"signed": "nope"}"#);

        assert_eq!(
            (from_numbers.signed, from_numbers.unsigned),
            (Some(5000), Some(7))
        );
        assert_eq!(
            (from_strings.signed, from_strings.unsigned),
            (Some(4_294_967_297), Some(u64::MAX))
        );
        assert_eq!((absent.signed, absent.unsigned), (None, None));
        assert_eq!((null.signed, null.unsigned), (None, None));
        assert!(not_a_number.is_err());
    }

    #[derive(serde::Serialize)]
    struct Written {
        #[serde(serialize_with = "serialize_i64_as_safe_integer")]
        amount: i64,
        #[serde(serialize_with = "serialize_i64_as_decimal_string")]
        signed: i64,
        #[serde(serialize_with = "serialize_u64_as_decimal_string")]
        unsigned: u64,
    }

    #[test]
    fn an_amount_is_a_number_and_other_64_bit_integers_are_decimal_strings() {
        let written = Written {
            amount: LARGEST_SAFE_INTEGER,
            signed: i64::MIN,
            unsigned: u64::MAX,
        };

        let json = serde_json::to_value(&written).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "amount": 9_007_199_254_740_991_i64,
                "signed": "-9223372036854775808",
                "unsigned": "18446744073709551615",
            })
        );
    }

    #[test]
    fn an_amount_beyond_the_safe_range_is_refused() {
        let beyond = Written {
            amount: -(LARGEST_SAFE_INTEGER + 1),
            signed: 0,
            unsigned: 0,
        };

        let refused = serde_json::to_value(&beyond).unwrap_err();

        assert!(refused.to_string().contains("2^53"), "{refused}");
    }

    #[test]
    fn what_is_written_is_read_back() {
        let written = Written {
            amount: 1_000_000_000_000_000,
            signed: -4_294_967_297,
            unsigned: u64::MAX,
        };

        let json = serde_json::to_value(&written).unwrap();
        let amount = deserialize_i64_from_number_or_decimal_string(&json["amount"]).unwrap();
        let signed = deserialize_i64_from_number_or_decimal_string(&json["signed"]).unwrap();
        let unsigned = deserialize_u64_from_number_or_decimal_string(&json["unsigned"]).unwrap();

        assert_eq!(
            (amount, signed, unsigned),
            (1_000_000_000_000_000, -4_294_967_297, u64::MAX)
        );
    }

    #[test]
    fn encodes_bytes_as_lowercase_hex() {
        assert_eq!(bytes_to_hex(&[0x00, 0x0a, 0xff]), "000aff");
        assert_eq!(bytes_to_hex(&[]), "");
    }

    #[test]
    fn decodes_variable_bytes_from_hex_or_array() {
        let from_hex: Vec<u8> =
            deserialize_bytes_from_hex_string_or_byte_array(serde_json::json!("000aff")).unwrap();
        assert_eq!(from_hex, vec![0x00, 0x0a, 0xff]);
        let from_array: Vec<u8> =
            deserialize_bytes_from_hex_string_or_byte_array(serde_json::json!([0, 10, 255]))
                .unwrap();
        assert_eq!(from_array, vec![0x00, 0x0a, 0xff]);
    }
}
