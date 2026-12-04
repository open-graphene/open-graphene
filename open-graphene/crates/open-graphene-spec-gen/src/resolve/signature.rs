//! What the node's RPC methods and the wallet's methods share: their doc comments and the JSON
//! value of a parameter's C++ default.

use open_graphene_json_schema::defs::DocDef;
use open_graphene_json_schema::types::TypeRef;

use crate::extract::{RawDoc, RawObjectType, RawParam};

/// The method's doc comment, without its `@param` sentences (those belong to the parameters).
pub(crate) fn method_doc(raw: Option<&RawDoc>) -> Option<DocDef> {
    let raw = raw?;
    let says_something = raw.summary.is_some() || raw.details.is_some() || raw.returns.is_some();
    if !says_something {
        return None;
    }

    Some(DocDef {
        summary: raw.summary.clone(),
        details: raw.details.clone(),
        returns: raw.returns.clone(),
    })
}

/// The `@param` sentence of the parameter `name`, if the method's doc comment has one.
pub(crate) fn param_doc(raw: Option<&RawDoc>, name: &str) -> Option<String> {
    raw?.params
        .iter()
        .find(|param| param.name == name)
        .map(|param| param.text.clone())
}

/// The JSON a parameter's C++ default stands for, when it can be known without the node or the
/// wallet running: a literal, or a value-initialized parameter type (`{}`, `optional<bool>()`,
/// `operation_history_id_type()`, `vector<public_key_type>()`).
///
/// `None` when the default is decided at run time (`application_options::get_default()…`,
/// `time_point::now() + …`) or is a macro (`GRAPHENE_SYMBOL`).
pub(crate) fn json_default_value(
    param: &RawParam,
    ty: &TypeRef,
    object_types: &[RawObjectType],
) -> Option<String> {
    let cpp_default = param.default_value.as_deref()?.trim();

    if let Some(literal) = json_literal(cpp_default) {
        return Some(literal);
    }

    let constructor_call = format!("{}()", plain_type(&param.type_expr));
    let is_value_initialized =
        cpp_default == "{}" || without_whitespace(cpp_default) == constructor_call;
    if !is_value_initialized {
        return None;
    }

    value_initialized_json(ty, object_types)
}

fn json_literal(cpp_default: &str) -> Option<String> {
    let is_keyword = matches!(cpp_default, "true" | "false" | "null");
    let is_string =
        cpp_default.len() >= 2 && cpp_default.starts_with('"') && cpp_default.ends_with('"');
    let is_number = cpp_default.parse::<i64>().is_ok() || cpp_default.parse::<f64>().is_ok();

    if is_keyword || is_string || is_number {
        Some(cpp_default.to_string())
    } else {
        None
    }
}

/// The JSON of a default-constructed value of `ty`.
fn value_initialized_json(ty: &TypeRef, object_types: &[RawObjectType]) -> Option<String> {
    match ty {
        TypeRef::Optional { .. } => Some("null".to_string()),
        TypeRef::Vector { .. }
        | TypeRef::Set { .. }
        | TypeRef::Map { .. }
        | TypeRef::FlatMap { .. } => Some("[]".to_string()),
        TypeRef::String => Some("\"\"".to_string()),
        TypeRef::ProtocolObjectId { object_type } => {
            let known = object_types
                .iter()
                .find(|known| &known.object_type == object_type)?;
            let space = known.object_space?;
            let type_id = known.type_id?;

            Some(format!("\"{space}.{type_id}.0\""))
        }
        _ => None,
    }
}

/// The parameter's type as a constructor names it: without `const`, `&` and spaces.
fn plain_type(type_expr: &str) -> String {
    let without_const = type_expr.trim().trim_start_matches("const ");
    let without_reference = without_const.trim_end_matches('&');

    without_whitespace(without_reference)
}

fn without_whitespace(value: &str) -> String {
    value.chars().filter(|ch| !ch.is_whitespace()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::SourceLoc;
    use std::path::PathBuf;

    fn param(type_expr: &str, default_value: &str) -> RawParam {
        RawParam {
            name: "value".to_string(),
            type_expr: type_expr.to_string(),
            default_value: Some(default_value.to_string()),
        }
    }

    fn operation_history_object_type() -> RawObjectType {
        RawObjectType {
            object_type: "operation_history".to_string(),
            cpp_alias: "operation_history_id_type".to_string(),
            object_space_name: "protocol_ids".to_string(),
            object_space: Some(1),
            object_type_name: "operation_history_object_type".to_string(),
            type_id: Some(11),
            struct_ref: None,
            source: SourceLoc {
                file: PathBuf::from("types.hpp"),
                line: 1,
            },
            id_namespace: "protocol".to_string(),
        }
    }

    #[test]
    fn a_default_constructed_object_id_is_instance_zero_of_its_type() {
        let ty = TypeRef::ProtocolObjectId {
            object_type: "operation_history".to_string(),
        };

        let value = json_default_value(
            &param("operation_history_id_type", "operation_history_id_type()"),
            &ty,
            &[operation_history_object_type()],
        );

        assert_eq!(value.as_deref(), Some("\"1.11.0\""));
    }

    #[test]
    fn an_empty_optional_is_null_and_an_empty_list_is_an_empty_array() {
        let optional = TypeRef::Optional {
            inner: Box::new(TypeRef::Uint32),
        };
        let list = TypeRef::Vector {
            inner: Box::new(TypeRef::String),
        };

        assert_eq!(
            json_default_value(&param("const optional<uint32_t>&", "{}"), &optional, &[])
                .as_deref(),
            Some("null")
        );
        assert_eq!(
            json_default_value(
                &param("const optional< uint32_t >&", "optional<uint32_t>()"),
                &optional,
                &[]
            )
            .as_deref(),
            Some("null")
        );
        assert_eq!(
            json_default_value(
                &param("const vector<string>&", "vector<string>()"),
                &list,
                &[]
            )
            .as_deref(),
            Some("[]")
        );
    }

    #[test]
    fn literals_are_kept_and_defaults_decided_at_run_time_are_unknown() {
        assert_eq!(
            json_default_value(&param("uint32_t", "101"), &TypeRef::Uint32, &[]).as_deref(),
            Some("101")
        );
        assert_eq!(
            json_default_value(&param("bool", "false"), &TypeRef::Bool, &[]).as_deref(),
            Some("false")
        );
        assert_eq!(
            json_default_value(
                &param(
                    "uint32_t",
                    "application_options::get_default().api_limit_get_account_history"
                ),
                &TypeRef::Uint32,
                &[]
            ),
            None
        );
        assert_eq!(
            json_default_value(
                &param(
                    "const time_point_sec&",
                    "time_point::now() + fc::minutes(1)"
                ),
                &TypeRef::TimePointSec,
                &[]
            ),
            None
        );
        assert_eq!(
            json_default_value(
                &param("const string&", "GRAPHENE_SYMBOL"),
                &TypeRef::String,
                &[]
            ),
            None
        );
    }
}
