use crate::extract::lexer::split_top_level_commas;
use open_graphene_json_schema::types::{OrderingRule, TypeRef};

pub fn resolve_cpp_type(type_expr: &str) -> TypeRef {
    let no_reflected_struct = |_: &str| false;

    resolve_cpp_type_with_reflected(type_expr, &no_reflected_struct)
}

/// Like [`resolve_cpp_type`], but a name the fixed mapping does not know resolves to the struct
/// of that name when `is_reflected_struct` says the C++ reflects one, instead of degrading to any
/// JSON. The wallet's types are resolved this way.
pub fn resolve_cpp_type_with_reflected(
    type_expr: &str,
    is_reflected_struct: &dyn Fn(&str) -> bool,
) -> TypeRef {
    let resolve_inner = |inner: &str| resolve_cpp_type_with_reflected(inner, is_reflected_struct);
    let normalized = normalize_cpp_type(type_expr);

    if let Some(inner) = unwrap_template(&normalized, "optional")
        .or_else(|| unwrap_template(&normalized, "fc::optional"))
    {
        return TypeRef::Optional {
            inner: Box::new(resolve_inner(inner)),
        };
    }

    if let Some(inner) = unwrap_template(&normalized, "vector")
        .or_else(|| unwrap_template(&normalized, "std::vector"))
    {
        if normalize_cpp_type(inner) == "char" {
            return TypeRef::Bytes;
        }
        return TypeRef::Vector {
            inner: Box::new(resolve_inner(inner)),
        };
    }

    if let Some(inner) = unwrap_template(&normalized, "flat_set")
        .or_else(|| unwrap_template(&normalized, "std::set"))
        .or_else(|| unwrap_template(&normalized, "set"))
    {
        return TypeRef::Set {
            inner: Box::new(resolve_inner(inner)),
            ordering: OrderingRule::Unresolved,
        };
    }

    if normalized == "fee_parameters::flat_set_type" {
        return TypeRef::Set {
            inner: Box::new(TypeRef::StaticVariantRef {
                name: "fee_parameters".to_string(),
            }),
            ordering: OrderingRule::StaticVariantTag,
        };
    }

    if normalized == "variant_assert_argument_type" {
        return TypeRef::Pair {
            first: Box::new(TypeRef::Int64 {
                json: None,
                fc: None,
                share_type: false,
            }),
            second: Box::new(TypeRef::Vector {
                inner: Box::new(TypeRef::Ref {
                    name: "restriction".to_string(),
                }),
            }),
        };
    }

    // Mirrornet's `using fee_grant_budget_limits_map = flat_map< asset_id_type,
    // fee_grant_budget_limits >;` (fee_grant.hpp): the budgets of a fee grant, one per asset.
    if normalized == "fee_grant_budget_limits_map" {
        return resolve_inner("flat_map<asset_id_type, fee_grant_budget_limits>");
    }

    if let Some((key, value)) = unwrap_two_arg_template(&normalized, "flat_map") {
        return TypeRef::FlatMap {
            key: Box::new(resolve_inner(&key)),
            value: Box::new(resolve_inner(&value)),
            ordering: OrderingRule::Unresolved,
        };
    }

    if let Some((key, value)) = unwrap_map_template(&normalized, "map")
        .or_else(|| unwrap_map_template(&normalized, "std::map"))
    {
        return TypeRef::Map {
            key: Box::new(resolve_inner(&key)),
            value: Box::new(resolve_inner(&value)),
            ordering: OrderingRule::Unresolved,
        };
    }

    if let Some((first, second)) = unwrap_two_arg_template(&normalized, "pair")
        .or_else(|| unwrap_two_arg_template(&normalized, "std::pair"))
    {
        return TypeRef::Pair {
            first: Box::new(resolve_inner(&first)),
            second: Box::new(resolve_inner(&second)),
        };
    }

    if let Some(inner) = unwrap_template(&normalized, "extension") {
        let inner_name = normalized_name(inner);
        if matches!(inner_name.as_str(), "ext" | "additional_options_type") {
            return TypeRef::AnyJson {
                reason: Some(format!(
                    "nested extension payload type requires qualified nested struct extraction: {inner_name}"
                )),
                source: None,
            };
        }
        return TypeRef::Ref { name: inner_name };
    }

    if let Some(inner) = unwrap_template(&normalized, "std::shared_ptr")
        .or_else(|| unwrap_template(&normalized, "shared_ptr"))
    {
        return TypeRef::Ref {
            name: normalized_name(inner),
        };
    }

    match normalized.as_str() {
        "void" => TypeRef::Void,
        "bool" => TypeRef::Bool,
        "char" => TypeRef::String,
        "uint8_t" => TypeRef::Uint8,
        "uint16_t" | "weight_type" => TypeRef::Uint16,
        "uint32_t" | "unsigned" | "unsigned int" => TypeRef::Uint32,
        // `unsigned_int` is fc's varint wrapper, not a fixed-width integer: it is a distinct C++
        // type whose pack/unpack writes a base-128 varint. Resolving it to `uint32` produced four
        // little-endian bytes where the chain reads one, so a transaction carrying one of these
        // fields hashed differently on either side and the node rejected the signature as coming
        // from the wrong key. The two spellings must not share an arm.
        "unsigned_int" => TypeRef::UnsignedVarint,
        "int32_t" | "int" => TypeRef::Int32 {
            fc: None,
            source: None,
        },
        "int64_t" => TypeRef::Int64 {
            json: None,
            fc: None,
            share_type: false,
        },
        "uint64_t" => TypeRef::Uint64 {
            json: None,
            fc: None,
        },
        "fc::uint128_t" => TypeRef::Uint128 {
            json: Some(open_graphene_json_schema::types::JsonShape::DecimalString),
        },
        "string" | "std::string" => TypeRef::String,
        "share_type" => TypeRef::Int64 {
            json: None,
            fc: None,
            share_type: true,
        },
        "public_key_type" => TypeRef::PublicKey {
            chain_prefix: None,
            prefix_ref: Some("chain.publicKeyPrefix".to_string()),
        },
        "address" => TypeRef::Address,
        "additional_asset_options_t" => TypeRef::Ref {
            name: "additional_asset_options".to_string(),
        },
        "range_proof_type" => TypeRef::Bytes,
        "blind_factor_type" | "fc::ecc::blind_factor_type" => TypeRef::FixedBytes { bytes: 32 },
        "fc::ecc::range_proof_info" => TypeRef::Ref {
            name: "range_proof_info".to_string(),
        },
        "block_id_type" | "checksum_type" => TypeRef::FixedBytes { bytes: 20 },
        "digest_type" => TypeRef::FixedBytes { bytes: 32 },
        "signature_type" | "fc::ecc::compact_signature" => TypeRef::Signature,
        // `transaction_id_type` is an fc::ripemd160 digest, not an object id.
        "transaction_id_type" => TypeRef::FixedBytes { bytes: 20 },
        // The custom_operations plugin's own id (space 7): the chain's GRAPHENE_DEFINE_IDS does
        // not list it, so it stays a plain object id.
        "account_storage_id_type" => TypeRef::ObjectId,
        // The command-line wallet's `using transaction_handle_type = uint32_t;`.
        "transaction_handle_type" => TypeRef::Uint32,
        "extensions_type" => TypeRef::Set {
            inner: Box::new(TypeRef::StaticVariantRef {
                name: "future_extensions".to_string(),
            }),
            ordering: OrderingRule::StaticVariantTag,
        },
        "full_account"
        | "verify_range_result"
        | "verify_range_proof_rewind_result"
        | "range_proof_info"
        | "market_ticker"
        | "limit_order_group"
        | "order_book" => TypeRef::Ref {
            name: normalized.clone(),
        },
        "asset"
        | "authority"
        | "account_options"
        | "asset_options"
        | "bitasset_options"
        | "buyback_account_options"
        | "blind_input"
        | "blind_output"
        | "block_header"
        | "chain_parameters"
        | "custom_authority_options_type"
        | "fee_grant_budget"
        | "fee_grant_budget_limits"
        | "fee_grant_options_type"
        | "grant_payer"
        | "generic_operation_result"
        | "generic_exchange_operation_result"
        | "htlc_options"
        | "immutable_chain_parameters"
        | "memo_data"
        | "maybe_signed_block_header"
        | "no_special_authority"
        | "op_wrapper"
        | "price"
        | "price_feed"
        | "processed_transaction"
        | "restriction"
        | "signed_transaction"
        | "signed_block"
        | "signed_block_header"
        | "stealth_confirmation"
        | "tab_cheque"
        | "tab_payout"
        | "top_holders_special_authority"
        | "transaction"
        | "void_result" => TypeRef::Ref {
            name: normalized.to_string(),
        },
        "extendable_operation_result" => TypeRef::Ref {
            name: "extendable_operation_result_dtl".to_string(),
        },
        "time_point_sec" | "fc::time_point_sec" => TypeRef::TimePointSec,
        "time_point" | "fc::time_point" => TypeRef::TimePoint,
        "operation" => TypeRef::StaticVariantRef {
            name: "operation".to_string(),
        },
        "operation_result" => TypeRef::StaticVariantRef {
            name: "operation_result".to_string(),
        },
        "predicate" => TypeRef::StaticVariantRef {
            name: "predicate".to_string(),
        },
        "htlc_hash" => TypeRef::StaticVariantRef {
            name: "htlc_hash".to_string(),
        },
        "future_extensions" => TypeRef::StaticVariantRef {
            name: "future_extensions".to_string(),
        },
        "argument_type" => TypeRef::StaticVariantRef {
            name: "argument_type".to_string(),
        },
        "vesting_policy_initializer" => TypeRef::StaticVariantRef {
            name: "vesting_policy_initializer".to_string(),
        },
        "worker_initializer" => TypeRef::StaticVariantRef {
            name: "worker_initializer".to_string(),
        },
        "limit_order_auto_action" => TypeRef::StaticVariantRef {
            name: "limit_order_auto_action".to_string(),
        },
        "data_room_member_ref" => TypeRef::StaticVariantRef {
            name: "data_room_member_ref".to_string(),
        },
        "fee_payer_ref" => TypeRef::StaticVariantRef {
            name: "fee_payer_ref".to_string(),
        },
        "special_authority" => TypeRef::StaticVariantRef {
            name: "special_authority".to_string(),
        },
        "void_t" => TypeRef::Void,
        "object_id_type" => TypeRef::ObjectId,
        "fc::ecc::commitment_type" => TypeRef::FixedBytes { bytes: 33 },
        "fc::sha1"
        | "fc::ripemd160"
        | "fc::hash160"
        | "htlc_algo_sha1"
        | "htlc_algo_ripemd160"
        | "htlc_algo_hash160" => TypeRef::FixedBytes { bytes: 20 },
        "fc::sha256" | "htlc_algo_sha256" => TypeRef::FixedBytes { bytes: 32 },
        "fc::variants" | "fc::variant" | "fc::variant_object" | "variants" | "variant"
        | "variant_object" => TypeRef::AnyJson {
            reason: Some(format!("unstructured Graphene variant type: {normalized}")),
            source: None,
        },
        // vote_id_type is a packed uint32 (type in the low byte, instance in
        // the high 24 bits), not an object id: the `_id_type` suffix rule
        // below must never claim it.
        "vote_id_type" => TypeRef::VoteId,
        // chain_id_type is a sha256 digest of the genesis state, not an
        // object id.
        "chain_id_type" => TypeRef::FixedHex { bytes: 32 },
        _ if normalized.ends_with("_id_type") => TypeRef::ProtocolObjectId {
            object_type: normalized.trim_end_matches("_id_type").to_string(),
        },
        _ if normalized.ends_with("_operation")
            || normalized.ends_with("_initializer")
            || normalized.ends_with("_action")
            || normalized.ends_with("_predicate") =>
        {
            TypeRef::Ref {
                name: normalized.to_string(),
            }
        }
        _ if normalized.ends_with("_object") => TypeRef::Ref {
            name: normalized.to_string(),
        },
        _ if is_reflected_struct(&normalized) => TypeRef::Ref {
            name: normalized.to_string(),
        },
        _ => TypeRef::AnyJson {
            reason: Some(format!("unsupported C++ type mapping: {normalized}")),
            source: None,
        },
    }
}

fn normalize_cpp_type(type_expr: &str) -> String {
    let mut normalized = type_expr.trim().replace(":: ", "::");
    loop {
        let next = normalized
            .trim()
            .trim_start_matches("const ")
            .trim_end_matches('&')
            .trim_end_matches('*')
            .trim()
            .to_string();
        if next == normalized {
            break;
        }
        normalized = next;
    }
    collapse_whitespace(&normalized)
}

fn normalized_name(type_expr: &str) -> String {
    normalize_cpp_type(type_expr).replace(' ', "")
}

fn collapse_whitespace(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn unwrap_template<'a>(value: &'a str, template_name: &str) -> Option<&'a str> {
    let prefix = format!("{template_name}<");
    let rest = value.strip_prefix(&prefix)?;
    if !rest.ends_with('>') {
        return None;
    }
    Some(rest[..rest.len() - 1].trim())
}

fn unwrap_two_arg_template(value: &str, template_name: &str) -> Option<(String, String)> {
    let inner = unwrap_template(value, template_name)?;
    let args = split_top_level_commas(inner);
    if args.len() == 2 {
        Some((args[0].clone(), args[1].clone()))
    } else {
        None
    }
}

fn unwrap_map_template(value: &str, template_name: &str) -> Option<(String, String)> {
    let inner = unwrap_template(value, template_name)?;
    let args = split_top_level_commas(inner);
    if args.len() >= 2 {
        Some((args[0].clone(), args[1].clone()))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_the_mapping_does_not_know_resolves_to_a_reflected_struct_only_when_asked() {
        let reflected = |name: &str| name == "signed_block_with_info";

        assert_eq!(
            resolve_cpp_type_with_reflected("optional<signed_block_with_info>", &reflected),
            TypeRef::Optional {
                inner: Box::new(TypeRef::Ref {
                    name: "signed_block_with_info".to_string()
                })
            }
        );
        assert!(matches!(
            resolve_cpp_type("signed_block_with_info"),
            TypeRef::AnyJson { .. }
        ));
        assert!(matches!(
            resolve_cpp_type_with_reflected("variant_object", &reflected),
            TypeRef::AnyJson { .. }
        ));
    }

    #[test]
    fn maps_const_string_reference_to_string() {
        assert_eq!(resolve_cpp_type("const std::string&"), TypeRef::String);
    }

    #[test]
    fn maps_optional_bool() {
        assert_eq!(
            resolve_cpp_type("optional<bool>"),
            TypeRef::Optional {
                inner: Box::new(TypeRef::Bool)
            }
        );
    }

    #[test]
    fn maps_vector_object_id_reference() {
        assert_eq!(
            resolve_cpp_type("const vector<object_id_type>&"),
            TypeRef::Vector {
                inner: Box::new(TypeRef::ObjectId)
            }
        );
    }

    #[test]
    fn maps_two_arg_templates() {
        assert_eq!(
            resolve_cpp_type("flat_map<asset_id_type, price>"),
            TypeRef::FlatMap {
                key: Box::new(TypeRef::ProtocolObjectId {
                    object_type: "asset".to_string()
                }),
                value: Box::new(TypeRef::Ref {
                    name: "price".to_string()
                }),
                ordering: OrderingRule::Unresolved,
            }
        );
        assert_eq!(
            resolve_cpp_type("pair<account_id_type, share_type>"),
            TypeRef::Pair {
                first: Box::new(TypeRef::ProtocolObjectId {
                    object_type: "account".to_string()
                }),
                second: Box::new(TypeRef::Int64 {
                    json: None,
                    fc: None,
                    share_type: true,
                }),
            }
        );
    }

    #[test]
    fn maps_fee_grant_budget_limits_map_alias_to_its_flat_map() {
        assert_eq!(
            resolve_cpp_type("optional<fee_grant_budget_limits_map>"),
            TypeRef::Optional {
                inner: Box::new(TypeRef::FlatMap {
                    key: Box::new(TypeRef::ProtocolObjectId {
                        object_type: "asset".to_string()
                    }),
                    value: Box::new(TypeRef::Ref {
                        name: "fee_grant_budget_limits".to_string()
                    }),
                    ordering: OrderingRule::Unresolved,
                })
            }
        );
    }

    #[test]
    fn maps_map_with_comparator_policy() {
        assert_eq!(
            resolve_cpp_type("map<string, account_id_type, std::less<>>"),
            TypeRef::Map {
                key: Box::new(TypeRef::String),
                value: Box::new(TypeRef::ProtocolObjectId {
                    object_type: "account".to_string()
                }),
                ordering: OrderingRule::Unresolved,
            }
        );
    }

    #[test]
    fn maps_qualified_crypto_wire_types() {
        assert_eq!(
            resolve_cpp_type("fc::ecc::blind_factor_type"),
            TypeRef::FixedBytes { bytes: 32 }
        );
        assert_eq!(
            resolve_cpp_type("fc::ecc::range_proof_info"),
            TypeRef::Ref {
                name: "range_proof_info".to_string()
            }
        );
    }

    #[test]
    fn maps_app_rpc_dto_names_to_refs() {
        assert_eq!(
            resolve_cpp_type("full_account"),
            TypeRef::Ref {
                name: "full_account".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("verify_range_result"),
            TypeRef::Ref {
                name: "verify_range_result".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("verify_range_proof_rewind_result"),
            TypeRef::Ref {
                name: "verify_range_proof_rewind_result".to_string()
            }
        );
    }

    #[test]
    fn maps_authority_field_types() {
        assert_eq!(resolve_cpp_type("weight_type"), TypeRef::Uint16);
        assert_eq!(resolve_cpp_type("address"), TypeRef::Address);
        assert_eq!(
            resolve_cpp_type("flat_map<account_id_type,weight_type>"),
            TypeRef::FlatMap {
                key: Box::new(TypeRef::ProtocolObjectId {
                    object_type: "account".to_string()
                }),
                value: Box::new(TypeRef::Uint16),
                ordering: OrderingRule::Unresolved,
            }
        );
        assert_eq!(
            resolve_cpp_type("flat_map<public_key_type,weight_type>"),
            TypeRef::FlatMap {
                key: Box::new(TypeRef::PublicKey {
                    chain_prefix: None,
                    prefix_ref: Some("chain.publicKeyPrefix".to_string())
                }),
                value: Box::new(TypeRef::Uint16),
                ordering: OrderingRule::Unresolved,
            }
        );
        assert_eq!(
            resolve_cpp_type("flat_map<address,weight_type>"),
            TypeRef::FlatMap {
                key: Box::new(TypeRef::Address),
                value: Box::new(TypeRef::Uint16),
                ordering: OrderingRule::Unresolved,
            }
        );
    }

    #[test]
    fn maps_protocol_object_id_aliases() {
        assert_eq!(
            resolve_cpp_type("operation_history_id_type"),
            TypeRef::ProtocolObjectId {
                object_type: "operation_history".to_string()
            }
        );
    }

    #[test]
    fn maps_graphene_static_variant_and_time_types() {
        assert_eq!(
            resolve_cpp_type("operation"),
            TypeRef::StaticVariantRef {
                name: "operation".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("operation_result"),
            TypeRef::StaticVariantRef {
                name: "operation_result".to_string()
            }
        );
        assert_eq!(resolve_cpp_type("time_point_sec"), TypeRef::TimePointSec);
        assert_eq!(
            resolve_cpp_type("extensions_type"),
            TypeRef::Set {
                inner: Box::new(TypeRef::StaticVariantRef {
                    name: "future_extensions".to_string()
                }),
                ordering: OrderingRule::StaticVariantTag,
            }
        );
        assert_eq!(resolve_cpp_type("void_t"), TypeRef::Void);
        assert_eq!(
            resolve_cpp_type("worker_initializer"),
            TypeRef::StaticVariantRef {
                name: "worker_initializer".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("fee_payer_ref"),
            TypeRef::StaticVariantRef {
                name: "fee_payer_ref".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("data_room_member_ref"),
            TypeRef::StaticVariantRef {
                name: "data_room_member_ref".to_string()
            }
        );
    }

    #[test]
    fn maps_operation_result_arm_types() {
        assert_eq!(
            resolve_cpp_type("void_result"),
            TypeRef::Ref {
                name: "void_result".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("asset"),
            TypeRef::Ref {
                name: "asset".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("generic_operation_result"),
            TypeRef::Ref {
                name: "generic_operation_result".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("extendable_operation_result"),
            TypeRef::Ref {
                name: "extendable_operation_result_dtl".to_string()
            }
        );
    }

    #[test]
    fn maps_common_named_protocol_types() {
        assert_eq!(
            resolve_cpp_type("authority"),
            TypeRef::Ref {
                name: "authority".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("public_key_type"),
            TypeRef::PublicKey {
                chain_prefix: None,
                prefix_ref: Some("chain.publicKeyPrefix".to_string())
            }
        );
        assert_eq!(
            resolve_cpp_type("std::shared_ptr<const fee_schedule>"),
            TypeRef::Ref {
                name: "fee_schedule".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("variant_assert_argument_type"),
            TypeRef::Pair {
                first: Box::new(TypeRef::Int64 {
                    json: None,
                    fc: None,
                    share_type: false,
                }),
                second: Box::new(TypeRef::Vector {
                    inner: Box::new(TypeRef::Ref {
                        name: "restriction".to_string()
                    })
                })
            }
        );
        assert_eq!(
            resolve_cpp_type("fee_parameters::flat_set_type"),
            TypeRef::Set {
                inner: Box::new(TypeRef::StaticVariantRef {
                    name: "fee_parameters".to_string()
                }),
                ordering: OrderingRule::StaticVariantTag
            }
        );
        assert_eq!(
            resolve_cpp_type("fc::ecc::commitment_type"),
            TypeRef::FixedBytes { bytes: 33 }
        );
        assert_eq!(
            resolve_cpp_type("fc::sha256"),
            TypeRef::FixedBytes { bytes: 32 }
        );
        assert_eq!(
            resolve_cpp_type("fc::sha1"),
            TypeRef::FixedBytes { bytes: 20 }
        );
        assert_eq!(
            resolve_cpp_type("htlc_algo_sha256"),
            TypeRef::FixedBytes { bytes: 32 }
        );
        assert_eq!(
            resolve_cpp_type("account_name_eq_lit_predicate"),
            TypeRef::Ref {
                name: "account_name_eq_lit_predicate".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("predicate"),
            TypeRef::StaticVariantRef {
                name: "predicate".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("htlc_hash"),
            TypeRef::StaticVariantRef {
                name: "htlc_hash".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("special_authority"),
            TypeRef::StaticVariantRef {
                name: "special_authority".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("top_holders_special_authority"),
            TypeRef::Ref {
                name: "top_holders_special_authority".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("htlc_options"),
            TypeRef::Ref {
                name: "htlc_options".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("immutable_chain_parameters"),
            TypeRef::Ref {
                name: "immutable_chain_parameters".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("custom_authority_options_type"),
            TypeRef::Ref {
                name: "custom_authority_options_type".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("linear_vesting_policy_initializer"),
            TypeRef::Ref {
                name: "linear_vesting_policy_initializer".to_string()
            }
        );
        // fc's varint wrapper, deliberately not the same as uint32_t below.
        assert_eq!(resolve_cpp_type("unsigned_int"), TypeRef::UnsignedVarint);
        assert_eq!(
            resolve_cpp_type("fc::uint128_t"),
            TypeRef::Uint128 {
                json: Some(open_graphene_json_schema::types::JsonShape::DecimalString)
            }
        );
        assert_eq!(resolve_cpp_type("char"), TypeRef::String);
        assert_eq!(resolve_cpp_type("vector<char>"), TypeRef::Bytes);
        assert_eq!(resolve_cpp_type("std::vector<char>"), TypeRef::Bytes);
        assert_eq!(
            resolve_cpp_type("extension< ext >"),
            TypeRef::AnyJson {
                reason: Some(
                    "nested extension payload type requires qualified nested struct extraction: ext"
                        .to_string()
                ),
                source: None
            }
        );
        assert_eq!(
            resolve_cpp_type("additional_asset_options_t"),
            TypeRef::Ref {
                name: "additional_asset_options".to_string()
            }
        );
        assert_eq!(resolve_cpp_type("range_proof_type"), TypeRef::Bytes);
        assert_eq!(
            resolve_cpp_type("blind_factor_type"),
            TypeRef::FixedBytes { bytes: 32 }
        );
        assert_eq!(
            resolve_cpp_type("block_id_type"),
            TypeRef::FixedBytes { bytes: 20 }
        );
        assert_eq!(
            resolve_cpp_type("digest_type"),
            TypeRef::FixedBytes { bytes: 32 }
        );
        assert_eq!(resolve_cpp_type("signature_type"), TypeRef::Signature);
        assert_eq!(
            resolve_cpp_type("signed_block"),
            TypeRef::Ref {
                name: "signed_block".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("processed_transaction"),
            TypeRef::Ref {
                name: "processed_transaction".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("transaction"),
            TypeRef::Ref {
                name: "transaction".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("tab_cheque"),
            TypeRef::Ref {
                name: "tab_cheque".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("optional<tab_payout>"),
            TypeRef::Optional {
                inner: Box::new(TypeRef::Ref {
                    name: "tab_payout".to_string()
                })
            }
        );
        assert_eq!(
            resolve_cpp_type("flat_map<asset_id_type, fee_grant_budget>"),
            TypeRef::FlatMap {
                key: Box::new(TypeRef::ProtocolObjectId {
                    object_type: "asset".to_string()
                }),
                value: Box::new(TypeRef::Ref {
                    name: "fee_grant_budget".to_string()
                }),
                ordering: OrderingRule::Unresolved,
            }
        );
    }

    #[test]
    fn maps_operation_struct_aliases_to_refs() {
        assert_eq!(
            resolve_cpp_type("transfer_operation"),
            TypeRef::Ref {
                name: "transfer_operation".to_string()
            }
        );
    }

    #[test]
    fn maps_object_struct_aliases_to_refs() {
        assert_eq!(
            resolve_cpp_type("operation_history_object"),
            TypeRef::Ref {
                name: "operation_history_object".to_string()
            }
        );
        assert_eq!(
            resolve_cpp_type("vector<operation_history_object>"),
            TypeRef::Vector {
                inner: Box::new(TypeRef::Ref {
                    name: "operation_history_object".to_string()
                })
            }
        );
    }

    #[test]
    fn maps_uint32() {
        assert_eq!(resolve_cpp_type("uint32_t"), TypeRef::Uint32);
    }
}
