//! The chain's command-line wallet (`graphene::wallet::wallet_api`), read from its own header.
//!
//! The wallet is not an API of the node: the spec keeps it apart from the RPC APIs, as
//! `walletApi` of kind `local_wallet`. Every method of the class's `FC_API` list is described,
//! in the list's order, with its parameters, their defaults, its return type and its doc comment.

use open_graphene_json_schema::defs::{
    WalletApiDef, WalletApiKind, WalletMethodDef, WalletParamDef, WalletParamRole,
};
use open_graphene_json_schema::support::SourceMeta;
use open_graphene_json_schema::types::TypeRef;

use crate::config::GeneratorConfig;
use crate::extract::{RawClass, RawMethod, RawParam, SourceFacts, SourceLoc};
use crate::generate::resolve_field_type;
use crate::resolve::rpc::ResolveDiagnostic;
use crate::resolve::signature::{json_default_value, method_doc, param_doc};
use crate::resolve::types::resolve_cpp_type_with_reflected;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WalletResolution {
    pub wallet_api: Option<WalletApiDef>,
    pub diagnostics: Vec<ResolveDiagnostic>,
}

pub fn resolve_wallet_api(config: &GeneratorConfig, facts: &SourceFacts) -> WalletResolution {
    let mut resolution = WalletResolution::default();
    let Some(wallet_config) = &config.wallet_api else {
        return resolution;
    };

    let configured_class = last_path_segment(&wallet_config.api_class);
    let fc_api = facts
        .fc_apis
        .iter()
        .find(|fc_api| last_path_segment(&fc_api.api_class) == configured_class);
    let class = facts
        .classes
        .iter()
        .find(|class| class.name == configured_class && class.qualified_name.is_none());

    let (Some(fc_api), Some(class)) = (fc_api, class) else {
        resolution.diagnostics.push(ResolveDiagnostic {
            code: "wallet_api_not_found".to_string(),
            message: format!(
                "the configured wallet class `{}` has no FC_API list or no class declaration",
                wallet_config.api_class
            ),
            source: None,
        });
        return resolution;
    };

    let mut methods = Vec::new();
    for method_name in &fc_api.method_names {
        let Some(raw_method) = class
            .methods
            .iter()
            .find(|method| &method.name == method_name)
        else {
            resolution.diagnostics.push(ResolveDiagnostic {
                code: "wallet_method_signature_not_found".to_string(),
                message: format!(
                    "wallet method `{method_name}` is in FC_API but its declaration in `{}` was not found",
                    class.name
                ),
                source: Some(fc_api.source.clone()),
            });
            continue;
        };

        methods.push(wallet_method(raw_method, facts));
    }

    resolution.wallet_api = Some(WalletApiDef {
        kind: WalletApiKind::LocalWallet,
        api_class: fc_api.api_class.clone(),
        source: Some(source_meta(&class.name, &class.source)),
        methods,
    });
    resolution
}

fn wallet_method(raw_method: &RawMethod, facts: &SourceFacts) -> WalletMethodDef {
    let params = raw_method
        .params
        .iter()
        .enumerate()
        .map(|(index, param)| wallet_param(index, param, raw_method, facts))
        .collect();
    let returns = resolve_wallet_type(&raw_method.return_type, facts);

    WalletMethodDef {
        name: raw_method.name.clone(),
        is_const: raw_method.is_const,
        params,
        returns,
        doc: method_doc(raw_method.doc.as_ref()),
        source: Some(source_meta(&raw_method.name, &raw_method.source)),
    }
}

fn wallet_param(
    index: usize,
    param: &RawParam,
    raw_method: &RawMethod,
    facts: &SourceFacts,
) -> WalletParamDef {
    let ty = resolve_wallet_type(&param.type_expr, facts);

    // cli_wallet's convention: `bool broadcast` only says whether to send what the method built.
    let is_broadcast_switch = param.name == "broadcast" && ty == TypeRef::Bool;
    let role = if is_broadcast_switch {
        WalletParamRole::Broadcast
    } else {
        WalletParamRole::Value
    };

    WalletParamDef {
        index: index as u32,
        name: param.name.clone(),
        required: param.default_value.is_none(),
        cpp_default: param.default_value.clone(),
        default_value: json_default_value(param, &ty, &facts.object_types),
        role,
        doc: param_doc(raw_method.doc.as_ref(), &param.name),
        ty,
    }
}

/// A wallet type: a name the fixed mapping does not know is the struct of that name when the
/// C++ reflects a top-level class of it (the wallet's own `signed_block_with_info`,
/// `brain_key_info`, …), and any JSON only where the C++ type is truly dynamic or unknown.
fn resolve_wallet_type(type_expr: &str, facts: &SourceFacts) -> TypeRef {
    let is_reflected_struct = |name: &str| is_reflected_top_level_class(name, facts);

    let resolved = resolve_cpp_type_with_reflected(type_expr, &is_reflected_struct);
    if !matches!(resolved, TypeRef::AnyJson { .. }) {
        return resolved;
    }

    resolve_class_member_type(type_expr, facts).unwrap_or(resolved)
}

/// `Outer::member`, a type declared inside the class `Outer`: an enum the C++ reflects
/// (`account_whitelist_operation::account_listing`) or the class's extension alias
/// (`call_order_update_operation::extensions_type`), resolved as the class's own field would be.
fn resolve_class_member_type(type_expr: &str, facts: &SourceFacts) -> Option<TypeRef> {
    let normalized = type_expr
        .trim()
        .trim_start_matches("const ")
        .trim_end_matches('&')
        .trim();
    let (outer_path, member) = normalized.rsplit_once("::")?;
    let outer = last_path_segment(outer_path);

    let qualified_member = format!("{outer}::{member}");
    let is_reflected_enum = facts.enums.iter().any(|reflected_enum| {
        reflected_enum.name == qualified_member
            || reflected_enum
                .name
                .ends_with(&format!("::{qualified_member}"))
    });
    if is_reflected_enum {
        return Some(TypeRef::Ref {
            name: member.to_string(),
        });
    }

    let class = facts
        .classes
        .iter()
        .find(|class| class.name == outer && class.qualified_name.is_none())?;
    let alias_target = class.extension_aliases.get(member)?;

    Some(resolve_field_type(alias_target, class, facts))
}

fn is_reflected_top_level_class(name: &str, facts: &SourceFacts) -> bool {
    let is_top_level_class = facts
        .classes
        .iter()
        .any(|class: &RawClass| class.name == name && class.qualified_name.is_none());
    let is_reflected = facts
        .reflects
        .iter()
        .any(|reflect| last_path_segment(&reflect.type_name) == name);

    is_top_level_class && is_reflected
}

fn last_path_segment(value: &str) -> &str {
    value.rsplit("::").next().unwrap_or(value)
}

fn source_meta(name: &str, source: &SourceLoc) -> SourceMeta {
    SourceMeta {
        name: Some(name.to_string()),
        legacy_name: None,
        file: Some(source.file.display().to_string()),
        line: Some(source.line as u32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::{FcApi, RawDoc, RawParamDoc, RawReflect};
    use std::path::PathBuf;

    fn config() -> GeneratorConfig {
        toml::from_str(
            r#"
            [chain]
            id = "mirrornet"
            public_key_prefix = "MBT"

            [source]
            chain_repo = "../mirrornet-core"

            [output]
            dist = "./dist/mirrornet.open-graphene.json"

            [wallet_api]
            class = "wallet_api"
            "#,
        )
        .expect("parse config")
    }

    fn location(line: usize) -> SourceLoc {
        SourceLoc {
            file: PathBuf::from("libraries/wallet/include/graphene/wallet/wallet.hpp"),
            line,
        }
    }

    fn param(name: &str, type_expr: &str, default_value: Option<&str>) -> RawParam {
        RawParam {
            name: name.to_string(),
            type_expr: type_expr.to_string(),
            default_value: default_value.map(str::to_string),
        }
    }

    fn method(name: &str, return_type: &str, params: Vec<RawParam>, is_const: bool) -> RawMethod {
        RawMethod {
            name: name.to_string(),
            return_type: return_type.to_string(),
            params,
            is_const,
            doc: None,
            source: location(100),
        }
    }

    fn facts_with(methods: Vec<RawMethod>) -> SourceFacts {
        let method_names = methods.iter().map(|method| method.name.clone()).collect();

        SourceFacts {
            fc_apis: vec![FcApi {
                api_class: "graphene::wallet::wallet_api".to_string(),
                method_names,
                source: location(2064),
            }],
            classes: vec![
                RawClass {
                    extension_aliases: Default::default(),
                    name: "wallet_api".to_string(),
                    qualified_name: None,
                    methods,
                    fields: vec![],
                    source: location(46),
                },
                RawClass {
                    extension_aliases: Default::default(),
                    name: "signed_block_with_info".to_string(),
                    qualified_name: None,
                    methods: vec![],
                    fields: vec![],
                    source: location(10),
                },
            ],
            reflects: vec![RawReflect {
                type_name: "graphene::wallet::signed_block_with_info".to_string(),
                bases: vec!["graphene::chain::signed_block".to_string()],
                fields: vec![],
                source: location(20),
                derived: true,
            }],
            ..SourceFacts::default()
        }
    }

    #[test]
    fn discovers_every_method_of_the_fc_api_list_as_a_local_wallet() {
        let facts = facts_with(vec![
            method(
                "get_block",
                "optional<signed_block_with_info>",
                vec![param("num", "uint32_t", None)],
                true,
            ),
            method("lock", "void", vec![], false),
        ]);

        let resolution = resolve_wallet_api(&config(), &facts);

        assert!(resolution.diagnostics.is_empty());
        let wallet = resolution.wallet_api.expect("wallet api");
        assert_eq!(wallet.kind, WalletApiKind::LocalWallet);
        assert_eq!(wallet.api_class, "graphene::wallet::wallet_api");
        let names: Vec<&str> = wallet.methods.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["get_block", "lock"]);
        assert!(wallet.methods[0].is_const);
        assert!(!wallet.methods[1].is_const);
        assert_eq!(
            wallet.methods[0].returns,
            TypeRef::Optional {
                inner: Box::new(TypeRef::Ref {
                    name: "signed_block_with_info".to_string()
                })
            }
        );
        assert_eq!(wallet.methods[1].returns, TypeRef::Void);
    }

    #[test]
    fn keeps_defaults_and_marks_the_broadcast_switch() {
        let facts = facts_with(vec![method(
            "get_account_limit_orders",
            "vector<limit_order_object>",
            vec![
                param("name_or_id", "const string&", None),
                param("limit", "uint32_t", Some("101")),
                param(
                    "ostart_id",
                    "const optional<limit_order_id_type>&",
                    Some("{}"),
                ),
                param("fee_asset", "const string&", Some("GRAPHENE_SYMBOL")),
                param("broadcast", "bool", Some("false")),
            ],
            true,
        )]);

        let wallet = resolve_wallet_api(&config(), &facts)
            .wallet_api
            .expect("wallet api");
        let params = &wallet.methods[0].params;

        assert!(params[0].required);
        assert_eq!(params[0].cpp_default, None);
        assert!(!params[1].required);
        assert_eq!(params[1].cpp_default.as_deref(), Some("101"));
        assert_eq!(params[1].default_value.as_deref(), Some("101"));
        assert_eq!(params[2].default_value.as_deref(), Some("null"));
        assert_eq!(params[3].cpp_default.as_deref(), Some("GRAPHENE_SYMBOL"));
        assert_eq!(params[3].default_value, None);
        assert_eq!(params[3].role, WalletParamRole::Value);
        assert_eq!(params[4].role, WalletParamRole::Broadcast);
        assert_eq!(params[4].default_value.as_deref(), Some("false"));
    }

    #[test]
    fn a_truly_dynamic_type_degrades_to_any_json() {
        let facts = facts_with(vec![method(
            "propose_parameter_change",
            "signed_transaction",
            vec![param("changed_values", "const variant_object&", None)],
            true,
        )]);

        let wallet = resolve_wallet_api(&config(), &facts)
            .wallet_api
            .expect("wallet api");
        let method = &wallet.methods[0];

        assert!(matches!(method.params[0].ty, TypeRef::AnyJson { .. }));
        assert_eq!(
            method.returns,
            TypeRef::Ref {
                name: "signed_transaction".to_string()
            }
        );
    }

    #[test]
    fn a_type_declared_inside_a_class_resolves_to_its_enum_or_its_extension_struct() {
        let mut facts = facts_with(vec![
            method(
                "whitelist_account",
                "signed_transaction",
                vec![param(
                    "new_listing_status",
                    "account_whitelist_operation::account_listing",
                    None,
                )],
                true,
            ),
            method(
                "borrow_asset_ext",
                "signed_transaction",
                vec![param(
                    "extensions",
                    "const call_order_update_operation::extensions_type&",
                    None,
                )],
                true,
            ),
        ]);
        facts.enums.push(crate::extract::RawEnum {
            name: "graphene::protocol::account_whitelist_operation::account_listing".to_string(),
            values: vec![],
            source: location(283),
        });
        facts.classes.push(RawClass {
            extension_aliases: [(
                "extensions_type".to_string(),
                "extension<options_type>".to_string(),
            )]
            .into_iter()
            .collect(),
            name: "call_order_update_operation".to_string(),
            qualified_name: None,
            methods: vec![],
            fields: vec![],
            source: location(171),
        });
        facts.reflects.push(RawReflect {
            type_name: "graphene::protocol::call_order_update_operation::options_type".to_string(),
            bases: vec![],
            fields: vec![],
            source: location(270),
            derived: false,
        });

        let wallet = resolve_wallet_api(&config(), &facts)
            .wallet_api
            .expect("wallet api");

        assert_eq!(
            wallet.methods[0].params[0].ty,
            TypeRef::Ref {
                name: "account_listing".to_string()
            }
        );
        assert_eq!(
            wallet.methods[1].params[0].ty,
            TypeRef::Ref {
                name: "call_order_update_operation_options_type".to_string()
            }
        );
    }

    #[test]
    fn carries_the_doc_comment_of_each_method() {
        let mut get_account = method(
            "get_account",
            "account_object",
            vec![param("account_name_or_id", "const string&", None)],
            true,
        );
        get_account.doc = Some(RawDoc {
            summary: Some("Returns information about the given account.".to_string()),
            details: None,
            returns: Some("the public account data stored in the blockchain".to_string()),
            params: vec![RawParamDoc {
                name: "account_name_or_id".to_string(),
                text: "the name or ID of the account to provide information about".to_string(),
            }],
        });
        let facts = facts_with(vec![get_account, method("quit", "void", vec![], true)]);

        let wallet = resolve_wallet_api(&config(), &facts)
            .wallet_api
            .expect("wallet api");

        let doc = wallet.methods[0].doc.as_ref().expect("doc");
        assert_eq!(
            doc.summary.as_deref(),
            Some("Returns information about the given account.")
        );
        assert_eq!(
            wallet.methods[0].params[0].doc.as_deref(),
            Some("the name or ID of the account to provide information about")
        );
        assert_eq!(wallet.methods[1].doc, None);
    }

    #[test]
    fn a_method_of_the_list_without_a_declaration_is_a_diagnostic() {
        let mut facts = facts_with(vec![method("info", "variant", vec![], true)]);
        facts.fc_apis[0].method_names.push("missing".to_string());

        let resolution = resolve_wallet_api(&config(), &facts);

        assert_eq!(resolution.diagnostics.len(), 1);
        assert_eq!(
            resolution.diagnostics[0].code,
            "wallet_method_signature_not_found"
        );
        assert_eq!(resolution.wallet_api.expect("wallet api").methods.len(), 1);
    }
}
