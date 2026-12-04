//! How the bindings write a 64-bit integer of the spec in JSON, so that every client reads it
//! exactly: JavaScript, and Dart on the web, read a JSON number exactly only up to 2^53 − 1.
//!
//! The rule takes the spec's type and nothing else:
//!
//! - A `share_type` (`int64` with `shareType`) is an amount. The chain keeps it within
//!   `chain.maxShareSupply`, so it stays a JSON number, and the schema says it lies within
//!   ±(2^53 − 1). Writing one beyond that range fails instead of rounding it. Generation refuses a
//!   spec whose amounts may exceed the range: one without `maxShareSupply`, or with a larger one.
//! - Every other `int64` and `uint64`, and fc's `unsigned_int` (a `uint64_t` written in binary as
//!   a varint), is written as a decimal string, e.g. `"18446744073709551615"`, and its schema is a
//!   string of the format `decimal_integer`.
//! - Reading takes either form for every one of them, as fc writes any integer beyond 2^31 or
//!   2^32 as a decimal string itself.
//!
//! A node reads a decimal string into an integer as it reads a number (`fc::variant::as_int64`
//! and `as_uint64`), so a transaction that carries one is the same transaction: its signature
//! covers the binary form, which does not change.
//!
//! In a field, the integer keeps its Rust type (`i64`, `u64`, or their `Option`) and gets the
//! field's serde and schema attributes. Inside a list, a map, a pair or a static variant, where
//! an attribute cannot reach, it is one of three generated newtypes: [`SHARE_AMOUNT`],
//! [`DECIMAL_INT64`] and [`DECIMAL_UINT64`]. An `unsigned_int` there has no newtype, because its
//! binary form is a varint: it would stay a bare integer, which Korea's contract generation
//! refuses loudly. No spec holds one there today.

use open_graphene_json_schema::{JsonShape, Protocol, TypeRef};

use crate::error::{GenBindingsRsError, Result};

/// The largest integer every JSON client reads exactly: 2^53 − 1.
const LARGEST_SAFE_INTEGER: i64 = (1 << 53) - 1;

/// The newtype of an amount inside a list, map, pair or static variant.
pub(crate) const SHARE_AMOUNT: &str = "ShareAmount";
/// The newtype of a signed 64-bit integer that is no amount, inside a list, map, pair or variant.
pub(crate) const DECIMAL_INT64: &str = "DecimalInt64";
/// The newtype of an unsigned 64-bit integer inside a list, map, pair or static variant.
pub(crate) const DECIMAL_UINT64: &str = "DecimalUint64";

/// How one 64-bit integer of the spec is written in JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WideInteger {
    /// A `share_type`: a JSON number within ±(2^53 − 1).
    Amount,
    /// Any other `int64`: a decimal string.
    SignedDecimal,
    /// A `uint64`: a decimal string.
    UnsignedDecimal,
}

impl WideInteger {
    /// The integer `ty` is, if it is a 64-bit one that the bindings hold as an integer; a 64-bit
    /// integer the spec already gives a string shape to is a Rust `String`, so it is none.
    pub(crate) fn of(ty: &TypeRef) -> Option<Self> {
        match ty {
            TypeRef::Int64 {
                json, share_type, ..
            } if !is_text(json) => {
                if *share_type {
                    Some(Self::Amount)
                } else {
                    Some(Self::SignedDecimal)
                }
            }
            TypeRef::Uint64 { json, .. } if !is_text(json) => Some(Self::UnsignedDecimal),
            // fc's `unsigned_int` holds a `uint64_t`, written in binary as a varint.
            TypeRef::UnsignedVarint => Some(Self::UnsignedDecimal),
            _ => None,
        }
    }

    /// The Rust integer a field holds.
    pub(crate) fn rust_integer(self) -> &'static str {
        match self {
            Self::Amount | Self::SignedDecimal => "i64",
            Self::UnsignedDecimal => "u64",
        }
    }

    /// The generated newtype that holds it inside a list, map, pair or static variant.
    pub(crate) fn newtype(self) -> &'static str {
        match self {
            Self::Amount => SHARE_AMOUNT,
            Self::SignedDecimal => DECIMAL_INT64,
            Self::UnsignedDecimal => DECIMAL_UINT64,
        }
    }

    /// The serde and schema attributes of a field that holds it, as `i64` or `u64` (`optional`
    /// false) or as their `Option` (`optional` true).
    pub(crate) fn field_attributes(self, optional: bool) -> String {
        let integer = self.rust_integer();
        let (serializer, schema) = match self {
            Self::Amount => ("i64_as_safe_integer", "safe_integer_schema"),
            Self::SignedDecimal => ("i64_as_decimal_string", "decimal_integer_schema"),
            Self::UnsignedDecimal => ("u64_as_decimal_string", "unsigned_decimal_integer_schema"),
        };

        if optional {
            // With its own decoder serde no longer reads a missing field as None by itself,
            // hence `default`.
            format!(
                "    #[serde(default, deserialize_with = \"crate::generated::types::deserialize_optional_{integer}_from_number_or_decimal_string\", serialize_with = \"open_graphene_core::serialize_optional_{serializer}\")]\n    #[schema(schema_with = crate::generated::types::optional_{schema})]\n"
            )
        } else {
            format!(
                "    #[serde(deserialize_with = \"crate::generated::types::deserialize_{integer}_from_number_or_decimal_string\", serialize_with = \"open_graphene_core::serialize_{serializer}\")]\n    #[schema(schema_with = crate::generated::types::{schema})]\n"
            )
        }
    }
}

fn is_text(json: &Option<JsonShape>) -> bool {
    matches!(json, Some(JsonShape::DecimalString | JsonShape::String))
}

/// Refuses a spec that marks amounts but does not cap them within ±(2^53 − 1): their JSON
/// numbers would reach a JavaScript client rounded.
pub(crate) fn check_amount_cap(protocol: &Protocol) -> Result<()> {
    if !protocol_has_amounts(protocol) {
        return Ok(());
    }

    match protocol.chain.max_share_supply {
        Some(cap) if cap <= LARGEST_SAFE_INTEGER => Ok(()),
        Some(cap) => Err(GenBindingsRsError::Render {
            message: format!(
                "the chain's maxShareSupply {cap} is beyond 2^53 - 1: its amounts are no JSON \
                 numbers every client reads exactly"
            ),
        }),
        None => Err(GenBindingsRsError::Render {
            message: "the spec marks share_type amounts but has no chain.maxShareSupply: \
                      regenerate it with open-graphene-spec-gen"
                .to_string(),
        }),
    }
}

fn protocol_has_amounts(protocol: &Protocol) -> bool {
    let field_types = protocol
        .structs
        .iter()
        .flat_map(|item| &item.fields)
        .chain(protocol.operations.iter().flat_map(|item| &item.fields))
        .map(|field| &field.ty);
    let arm_types = protocol
        .static_variants
        .iter()
        .flat_map(|variant| &variant.variants)
        .map(|arm| &arm.ty);

    field_types
        .chain(arm_types)
        .any(|ty| holds(ty, WideInteger::Amount))
}

/// Whether `ty` holds an integer of the kind `wanted`, at any depth.
fn holds(ty: &TypeRef, wanted: WideInteger) -> bool {
    if WideInteger::of(ty) == Some(wanted) {
        return true;
    }

    match ty {
        TypeRef::Optional { inner } | TypeRef::Vector { inner } | TypeRef::Set { inner, .. } => {
            holds(inner, wanted)
        }
        TypeRef::Map { key, value, .. } | TypeRef::FlatMap { key, value, .. } => {
            holds(key, wanted) || holds(value, wanted)
        }
        TypeRef::Pair { first, second } => holds(first, wanted) || holds(second, wanted),
        _ => false,
    }
}

/// The schema functions of the three JSON forms and the three newtypes, for `types.rs`.
pub(crate) fn render_wide_integer_types(protocol: &Protocol) -> String {
    let largest = LARGEST_SAFE_INTEGER;
    let share_amount_schema = super::openapi_schema_name(protocol, SHARE_AMOUNT);
    let decimal_int64_schema = super::openapi_schema_name(protocol, DECIMAL_INT64);
    let decimal_uint64_schema = super::openapi_schema_name(protocol, DECIMAL_UINT64);

    format!(
        r#"/// An amount: a whole number within ±(2^53 − 1), which every JSON client reads exactly.
#[allow(dead_code)]
pub(crate) fn safe_integer_schema() -> utoipa::openapi::schema::Object {{
    utoipa::openapi::schema::ObjectBuilder::new()
        .schema_type(utoipa::openapi::schema::SchemaType::Type(
            utoipa::openapi::schema::Type::Integer,
        ))
        .minimum(Some(-{largest}i64))
        .maximum(Some({largest}i64))
        .build()
}}

/// [`safe_integer_schema`] of an optional amount.
#[allow(dead_code)]
pub(crate) fn optional_safe_integer_schema() -> utoipa::openapi::schema::Object {{
    utoipa::openapi::schema::ObjectBuilder::new()
        .schema_type(utoipa::openapi::schema::SchemaType::from_iter([
            utoipa::openapi::schema::Type::Integer,
            utoipa::openapi::schema::Type::Null,
        ]))
        .minimum(Some(-{largest}i64))
        .maximum(Some({largest}i64))
        .build()
}}

fn decimal_integer_schema_with(
    types: utoipa::openapi::schema::SchemaType,
    pattern: &str,
) -> utoipa::openapi::schema::Object {{
    utoipa::openapi::schema::ObjectBuilder::new()
        .schema_type(types)
        .format(Some(utoipa::openapi::schema::SchemaFormat::Custom(
            "decimal_integer".to_owned(),
        )))
        .pattern(Some(pattern))
        .build()
}}

/// A signed 64-bit integer written in decimal digits as text, e.g. `"-12"`.
#[allow(dead_code)]
pub(crate) fn decimal_integer_schema() -> utoipa::openapi::schema::Object {{
    decimal_integer_schema_with(
        utoipa::openapi::schema::SchemaType::Type(utoipa::openapi::schema::Type::String),
        "^(0|-?[1-9][0-9]*)$",
    )
}}

/// [`decimal_integer_schema`] of an optional integer.
#[allow(dead_code)]
pub(crate) fn optional_decimal_integer_schema() -> utoipa::openapi::schema::Object {{
    decimal_integer_schema_with(
        utoipa::openapi::schema::SchemaType::from_iter([
            utoipa::openapi::schema::Type::String,
            utoipa::openapi::schema::Type::Null,
        ]),
        "^(0|-?[1-9][0-9]*)$",
    )
}}

/// An unsigned 64-bit integer written in decimal digits as text, e.g. `"18446744073709551615"`.
#[allow(dead_code)]
pub(crate) fn unsigned_decimal_integer_schema() -> utoipa::openapi::schema::Object {{
    decimal_integer_schema_with(
        utoipa::openapi::schema::SchemaType::Type(utoipa::openapi::schema::Type::String),
        "^(0|[1-9][0-9]*)$",
    )
}}

/// [`unsigned_decimal_integer_schema`] of an optional integer.
#[allow(dead_code)]
pub(crate) fn optional_unsigned_decimal_integer_schema() -> utoipa::openapi::schema::Object {{
    decimal_integer_schema_with(
        utoipa::openapi::schema::SchemaType::from_iter([
            utoipa::openapi::schema::Type::String,
            utoipa::openapi::schema::Type::Null,
        ]),
        "^(0|[1-9][0-9]*)$",
    )
}}

/// An amount (`share_type`) inside a list, map, pair or static variant, where a field's
/// attributes cannot reach: a JSON number within ±(2^53 − 1), read from a number or a decimal
/// string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct {SHARE_AMOUNT}(pub i64);

/// A signed 64-bit integer that is no amount, inside a list, map, pair or static variant: a
/// decimal string, read from a number or a decimal string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct {DECIMAL_INT64}(pub i64);

/// An unsigned 64-bit integer inside a list, map, pair or static variant: a decimal string, read
/// from a number or a decimal string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct {DECIMAL_UINT64}(pub u64);

{newtype_impls}"#,
        newtype_impls = [
            render_newtype_impls(
                SHARE_AMOUNT,
                &share_amount_schema,
                "i64",
                "i64_as_safe_integer",
                "safe_integer_schema",
            ),
            render_newtype_impls(
                DECIMAL_INT64,
                &decimal_int64_schema,
                "i64",
                "i64_as_decimal_string",
                "decimal_integer_schema",
            ),
            render_newtype_impls(
                DECIMAL_UINT64,
                &decimal_uint64_schema,
                "u64",
                "u64_as_decimal_string",
                "unsigned_decimal_integer_schema",
            ),
        ]
        .concat(),
    )
}

/// The serde and schema impls of one newtype. utoipa composes the schema of a list or a tuple
/// from its items' `ComposeSchema`, which its derive implements for every other generated type;
/// a derive cannot give an unnamed field its own schema, so the newtypes implement it by hand.
fn render_newtype_impls(
    name: &str,
    schema_name: &str,
    integer: &str,
    serializer: &str,
    schema: &str,
) -> String {
    format!(
        r#"impl serde::Serialize for {name} {{
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {{
        open_graphene_core::serialize_{serializer}(&self.0, serializer)
    }}
}}

impl<'de> serde::Deserialize<'de> for {name} {{
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {{
        deserialize_{integer}_from_number_or_decimal_string(deserializer).map(Self)
    }}
}}

impl From<{integer}> for {name} {{
    fn from(value: {integer}) -> Self {{
        Self(value)
    }}
}}

impl From<{name}> for {integer} {{
    fn from(value: {name}) -> Self {{
        value.0
    }}
}}

impl utoipa::__dev::ComposeSchema for {name} {{
    fn compose(
        _: Vec<utoipa::openapi::RefOr<utoipa::openapi::schema::Schema>>,
    ) -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {{
        utoipa::openapi::RefOr::T(utoipa::openapi::schema::Schema::Object({schema}()))
    }}
}}

impl utoipa::ToSchema for {name} {{
    fn name() -> std::borrow::Cow<'static, str> {{
        std::borrow::Cow::Borrowed("{schema_name}")
    }}
}}

"#
    )
}

/// The binary form of the three newtypes, their integer's, for `fc.rs`.
pub(crate) fn render_wide_integer_fc_impls() -> String {
    [SHARE_AMOUNT, DECIMAL_INT64, DECIMAL_UINT64]
        .iter()
        .map(|name| {
            format!(
                "impl FcSerialize for crate::generated::types::{name} {{\n    fn fc_serialize(&self, out: &mut Vec<u8>) -> Result<()> {{\n        self.0.fc_serialize(out)\n    }}\n}}\n\n"
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::test_support::minimal_protocol;
    use open_graphene_json_schema::{FieldDef, StructDef, StructKind};

    fn int64(share_type: bool) -> TypeRef {
        TypeRef::Int64 {
            json: None,
            fc: None,
            share_type,
        }
    }

    fn uint64() -> TypeRef {
        TypeRef::Uint64 {
            json: None,
            fc: None,
        }
    }

    fn protocol_with_field(ty: TypeRef, max_share_supply: Option<i64>) -> Protocol {
        let mut protocol = minimal_protocol();
        protocol.chain.max_share_supply = max_share_supply;
        protocol.structs.push(StructDef {
            name: "holder".to_string(),
            source_name: None,
            kind: StructKind::Struct,
            wire_tag: None,
            fields: vec![FieldDef {
                index: 0,
                name: "value".to_string(),
                ty,
                source: None,
                support: None,
            }],
            support: None,
        });

        protocol
    }

    #[test]
    fn an_amount_is_a_safe_integer_and_every_other_64_bit_integer_a_decimal_string() {
        assert_eq!(WideInteger::of(&int64(true)), Some(WideInteger::Amount));
        assert_eq!(
            WideInteger::of(&int64(false)),
            Some(WideInteger::SignedDecimal)
        );
        assert_eq!(
            WideInteger::of(&uint64()),
            Some(WideInteger::UnsignedDecimal)
        );
        assert_eq!(
            WideInteger::of(&TypeRef::UnsignedVarint),
            Some(WideInteger::UnsignedDecimal)
        );
        assert_eq!(WideInteger::of(&TypeRef::Uint32), None);
    }

    #[test]
    fn a_64_bit_integer_the_spec_writes_as_text_is_left_to_its_string() {
        let text = TypeRef::Uint64 {
            json: Some(JsonShape::DecimalString),
            fc: None,
        };

        assert_eq!(WideInteger::of(&text), None);
    }

    #[test]
    fn amounts_without_a_cap_within_the_safe_range_are_refused() {
        let capped = protocol_with_field(int64(true), Some(1_000_000_000_000_000));
        let uncapped = protocol_with_field(int64(true), None);
        let capped_too_high = protocol_with_field(int64(true), Some(LARGEST_SAFE_INTEGER + 1));
        let without_amounts = protocol_with_field(uint64(), None);

        assert!(check_amount_cap(&capped).is_ok());
        assert!(check_amount_cap(&uncapped).is_err());
        assert!(check_amount_cap(&capped_too_high).is_err());
        assert!(check_amount_cap(&without_amounts).is_ok());
    }

    #[test]
    fn an_amount_in_a_map_counts_as_an_amount() {
        let map = TypeRef::Map {
            key: Box::new(TypeRef::String),
            value: Box::new(int64(true)),
            ordering: open_graphene_json_schema::OrderingRule::Numeric,
        };

        assert!(check_amount_cap(&protocol_with_field(map, None)).is_err());
    }
}
