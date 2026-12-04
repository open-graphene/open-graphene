//! The chain's command-line wallet (`walletApi` of the spec), rendered for a generator to walk.
//!
//! The wallet is not an API of the node, so nothing rendered here can be sent: no module has an
//! API or method name to call with, and no parameter list for the wire. Each method gets a module
//! with its `Params` and `Returns` types, and [`METHODS`] describes every method as data:
//! names, parameters, defaults, the `broadcast` switch, doc sentences and what degrades to any
//! JSON. A tool builds its own requests from that description; nothing assumes it takes the
//! parameters unchanged.

use open_graphene_json_schema::{
    DocDef, TypeRef, WalletApiDef, WalletMethodDef, WalletParamDef, WalletParamRole,
};

use super::rpc::render_rpc_type_ref;
use super::*;

pub(crate) fn render_wallet(protocol: &Protocol, wallet_api: &WalletApiDef) -> Result<String> {
    let mut out = generated_header(protocol, "the chain's command-line wallet");
    out.push_str(&format!(
        "//! The chain's own command-line wallet (`{}`, cli_wallet), described for a tool that\n\
         //! offers the same commands.\n\
         //!\n\
         //! It is NOT an API of the node: the wallet program serves it, no node does. Nothing here\n\
         //! can be sent: no module has an API or method name to call with, and no parameter list\n\
         //! for the wire.\n\
         //!\n\
         //! [`METHODS`] describes every method in the order of the wallet's `FC_API` list. The\n\
         //! module named in [`WalletMethod::module`] holds the method's types: `Params`, its\n\
         //! parameters as the C++ declares them except the `broadcast` switch, and `Returns`.\n\n",
        wallet_api.api_class
    ));
    render_description_types(&mut out);

    let mut emitted_modules = BTreeSet::new();
    for method in &wallet_api.methods {
        render_method_module(&mut out, protocol, method, &mut emitted_modules)?;
    }

    out.push_str("/// Every method of the wallet, in the order of its `FC_API` list.\n");
    out.push_str("pub static METHODS: &[WalletMethod] = &[\n");
    for method in &wallet_api.methods {
        render_method_entry(&mut out, protocol, method)?;
    }
    out.push_str("];\n");

    Ok(out)
}

fn render_description_types(out: &mut String) {
    out.push_str(
        "/// One method of the wallet.\n\
         #[derive(Debug, Clone, Copy, PartialEq, Eq)]\n\
         pub struct WalletMethod {\n\
         \x20   /// The method's cli_wallet name, e.g. `get_account`.\n\
         \x20   pub name: &'static str,\n\
         \x20   /// The module of `generated::wallet` that holds the method's `Params` and `Returns`.\n\
         \x20   pub module: &'static str,\n\
         \x20   /// Whether the C++ declares the method `const`.\n\
         \x20   pub is_const: bool,\n\
         \x20   /// Every parameter as the C++ declares it, in order, `broadcast` among them.\n\
         \x20   pub params: &'static [WalletParam],\n\
         \x20   /// `Returns` as Rust, with paths from the bindings crate's root (`crate::…`).\n\
         \x20   pub returns_type: &'static str,\n\
         \x20   pub doc: WalletDoc,\n\
         \x20   /// Why a parameter or the return is any JSON (`serde_json::Value`); empty when the\n\
         \x20   /// method is fully typed.\n\
         \x20   pub degraded: &'static [&'static str],\n\
         \x20   pub source: WalletSource,\n\
         }\n\n\
         /// One parameter of a wallet method.\n\
         #[derive(Debug, Clone, Copy, PartialEq, Eq)]\n\
         pub struct WalletParam {\n\
         \x20   /// The C++ name, e.g. `account_name_or_id`.\n\
         \x20   pub name: &'static str,\n\
         \x20   /// The type as Rust, with paths from the bindings crate's root (`crate::…`).\n\
         \x20   pub rust_type: &'static str,\n\
         \x20   /// Whether the C++ declaration gives the parameter no default.\n\
         \x20   pub required: bool,\n\
         \x20   /// The C++ default expression exactly as declared, e.g. `GRAPHENE_SYMBOL`.\n\
         \x20   pub cpp_default: Option<&'static str>,\n\
         \x20   /// The default as JSON, when it can be known without running the wallet.\n\
         \x20   pub default_json: Option<&'static str>,\n\
         \x20   pub role: WalletParamRole,\n\
         \x20   /// The parameter's `@param` sentence.\n\
         \x20   pub doc: Option<&'static str>,\n\
         }\n\n\
         /// What a wallet parameter means to the wallet itself.\n\
         #[derive(Debug, Clone, Copy, PartialEq, Eq)]\n\
         pub enum WalletParamRole {\n\
         \x20   /// A value the method works with; a field of the method's `Params`.\n\
         \x20   Value,\n\
         \x20   /// `bool broadcast`: only tells the old wallet whether to send what it built. It is\n\
         \x20   /// no field of `Params`: a tool decides by its own rules whether to send.\n\
         \x20   Broadcast,\n\
         }\n\n\
         /// The doc comment of a wallet method, plain sentences as the C++ has them.\n\
         #[derive(Debug, Clone, Copy, PartialEq, Eq)]\n\
         pub struct WalletDoc {\n\
         \x20   /// The first paragraph.\n\
         \x20   pub summary: Option<&'static str>,\n\
         \x20   /// The paragraphs after the first, separated by a blank line.\n\
         \x20   pub details: Option<&'static str>,\n\
         \x20   /// The `@return` sentence.\n\
         \x20   pub returns: Option<&'static str>,\n\
         }\n\n\
         /// Where the C++ declares a wallet method, relative to the chain's repository.\n\
         #[derive(Debug, Clone, Copy, PartialEq, Eq)]\n\
         pub struct WalletSource {\n\
         \x20   pub file: &'static str,\n\
         \x20   pub line: u32,\n\
         }\n\n",
    );
}

fn render_method_module(
    out: &mut String,
    protocol: &Protocol,
    method: &WalletMethodDef,
    emitted_modules: &mut BTreeSet<String>,
) -> Result<()> {
    let module_name = rust_field_name(&method.name);
    ensure_unique(emitted_modules, &module_name, "wallet method module")?;

    out.push_str(&format!(
        "/// Types of the wallet method `{}`.\npub mod {module_name} {{\n",
        method.name
    ));
    out.push_str(&format!(
        "    pub const NAME: &str = {};\n\n",
        rust_string_literal(&method.name)
    ));

    out.push_str(&format!(
        "    /// The parameters of `{}` as the C++ declares them, without the `broadcast` switch.\n",
        method.name
    ));
    out.push_str("    #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]\n");
    out.push_str("    pub struct Params {\n");
    let mut seen_fields = BTreeSet::new();
    for param in value_params(method) {
        let field_name = rust_field_name(&param.name);
        ensure_unique(&mut seen_fields, &field_name, "wallet parameter")?;
        let field_type = render_rpc_type_ref(protocol, &param.ty)?;
        out.push_str(&format!("        pub {field_name}: {field_type},\n"));
    }
    out.push_str("    }\n\n");

    let returns = render_returns_type(protocol, &method.returns)?;
    out.push_str(&format!("    pub type Returns = {returns};\n"));
    out.push_str("}\n\n");
    Ok(())
}

fn render_method_entry(
    out: &mut String,
    protocol: &Protocol,
    method: &WalletMethodDef,
) -> Result<()> {
    let source_file = method
        .source
        .as_ref()
        .and_then(|source| source.file.clone())
        .unwrap_or_default();
    let source_line = method
        .source
        .as_ref()
        .and_then(|source| source.line)
        .unwrap_or_default();

    out.push_str("    WalletMethod {\n");
    out.push_str(&format!(
        "        name: {},\n",
        rust_string_literal(&method.name)
    ));
    out.push_str(&format!(
        "        module: {},\n",
        rust_string_literal(&rust_field_name(&method.name))
    ));
    out.push_str(&format!("        is_const: {},\n", method.is_const));

    out.push_str("        params: &[\n");
    for param in &method.params {
        render_param_entry(out, protocol, param)?;
    }
    out.push_str("        ],\n");

    out.push_str(&format!(
        "        returns_type: {},\n",
        rust_string_literal(&render_returns_type(protocol, &method.returns)?)
    ));
    render_doc_entry(out, method.doc.as_ref());

    let degraded = degraded_reasons(method);
    out.push_str("        degraded: &[");
    let reasons: Vec<String> = degraded
        .iter()
        .map(|reason| rust_string_literal(reason))
        .collect();
    out.push_str(&reasons.join(", "));
    out.push_str("],\n");

    out.push_str(&format!(
        "        source: WalletSource {{\n            file: {},\n            line: {source_line},\n        }},\n",
        rust_string_literal(&source_file)
    ));
    out.push_str("    },\n");
    Ok(())
}

fn render_param_entry(out: &mut String, protocol: &Protocol, param: &WalletParamDef) -> Result<()> {
    let role = match param.role {
        WalletParamRole::Value => "WalletParamRole::Value",
        WalletParamRole::Broadcast => "WalletParamRole::Broadcast",
    };

    out.push_str("            WalletParam {\n");
    out.push_str(&format!(
        "                name: {},\n",
        rust_string_literal(&param.name)
    ));
    out.push_str(&format!(
        "                rust_type: {},\n",
        rust_string_literal(&render_rpc_type_ref(protocol, &param.ty)?)
    ));
    out.push_str(&format!("                required: {},\n", param.required));
    out.push_str(&format!(
        "                cpp_default: {},\n",
        optional_str_literal(param.cpp_default.as_deref())
    ));
    out.push_str(&format!(
        "                default_json: {},\n",
        optional_str_literal(param.default_value.as_deref())
    ));
    out.push_str(&format!("                role: {role},\n"));
    out.push_str(&format!(
        "                doc: {},\n",
        optional_str_literal(param.doc.as_deref())
    ));
    out.push_str("            },\n");
    Ok(())
}

fn render_doc_entry(out: &mut String, doc: Option<&DocDef>) {
    let summary = doc.and_then(|doc| doc.summary.as_deref());
    let details = doc.and_then(|doc| doc.details.as_deref());
    let returns = doc.and_then(|doc| doc.returns.as_deref());

    out.push_str("        doc: WalletDoc {\n");
    out.push_str(&format!(
        "            summary: {},\n",
        optional_str_literal(summary)
    ));
    out.push_str(&format!(
        "            details: {},\n",
        optional_str_literal(details)
    ));
    out.push_str(&format!(
        "            returns: {},\n",
        optional_str_literal(returns)
    ));
    out.push_str("        },\n");
}

/// The parameters that are fields of `Params`: all but the `broadcast` switch.
fn value_params(method: &WalletMethodDef) -> impl Iterator<Item = &WalletParamDef> {
    method
        .params
        .iter()
        .filter(|param| param.role == WalletParamRole::Value)
}

fn render_returns_type(protocol: &Protocol, returns: &TypeRef) -> Result<String> {
    if matches!(returns, TypeRef::Void) {
        return Ok("()".to_string());
    }

    render_rpc_type_ref(protocol, returns)
}

/// `parameter name: reason` or `returns: reason` for each any-JSON type of the method.
fn degraded_reasons(method: &WalletMethodDef) -> Vec<String> {
    let mut reasons = Vec::new();

    for param in &method.params {
        for reason in any_json_reasons(&param.ty) {
            reasons.push(format!("{}: {reason}", param.name));
        }
    }
    for reason in any_json_reasons(&method.returns) {
        reasons.push(format!("returns: {reason}"));
    }

    reasons
}

fn any_json_reasons(ty: &TypeRef) -> Vec<String> {
    match ty {
        TypeRef::AnyJson { reason, .. } => {
            vec![reason.clone().unwrap_or_else(|| "any JSON".to_string())]
        }
        TypeRef::Unsupported { reason, .. } => vec![reason.clone()],
        TypeRef::Optional { inner } | TypeRef::Vector { inner } | TypeRef::Set { inner, .. } => {
            any_json_reasons(inner)
        }
        TypeRef::Map { key, value, .. } | TypeRef::FlatMap { key, value, .. } => {
            let mut reasons = any_json_reasons(key);
            reasons.extend(any_json_reasons(value));
            reasons
        }
        TypeRef::Pair { first, second } => {
            let mut reasons = any_json_reasons(first);
            reasons.extend(any_json_reasons(second));
            reasons
        }
        _ => Vec::new(),
    }
}

fn optional_str_literal(value: Option<&str>) -> String {
    match value {
        Some(value) => format!("Some({})", rust_string_literal(value)),
        None => "None".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::test_support::minimal_protocol;
    use open_graphene_json_schema::{SourceMeta, WalletApiKind};

    fn wallet_param(index: u32, name: &str, ty: TypeRef, role: WalletParamRole) -> WalletParamDef {
        WalletParamDef {
            index,
            name: name.to_string(),
            ty,
            required: true,
            cpp_default: None,
            default_value: None,
            role,
            doc: None,
        }
    }

    fn wallet_with(methods: Vec<WalletMethodDef>) -> WalletApiDef {
        WalletApiDef {
            kind: WalletApiKind::LocalWallet,
            api_class: "graphene::wallet::wallet_api".to_string(),
            source: None,
            methods,
        }
    }

    fn transfer() -> WalletMethodDef {
        let mut memo = wallet_param(2, "memo", TypeRef::String, WalletParamRole::Value);
        memo.doc = Some("a memo".to_string());
        let mut broadcast = wallet_param(3, "broadcast", TypeRef::Bool, WalletParamRole::Broadcast);
        broadcast.required = false;
        broadcast.cpp_default = Some("false".to_string());
        broadcast.default_value = Some("false".to_string());

        WalletMethodDef {
            name: "transfer".to_string(),
            is_const: true,
            params: vec![
                wallet_param(0, "from", TypeRef::String, WalletParamRole::Value),
                wallet_param(1, "to", TypeRef::String, WalletParamRole::Value),
                memo,
                broadcast,
            ],
            returns: TypeRef::Ref {
                name: "signed_transaction".to_string(),
            },
            doc: Some(DocDef {
                summary: Some("Transfer an amount from one account to another.".to_string()),
                details: None,
                returns: Some("the signed transaction transferring funds".to_string()),
            }),
            source: Some(SourceMeta {
                name: Some("transfer".to_string()),
                legacy_name: None,
                file: Some("libraries/wallet/include/graphene/wallet/wallet.hpp".to_string()),
                line: Some(757),
            }),
        }
    }

    #[test]
    fn a_method_module_holds_types_only_and_leaves_broadcast_out_of_params() {
        let mut protocol = minimal_protocol();
        protocol.structs.push(open_graphene_json_schema::StructDef {
            name: "signed_transaction".to_string(),
            source_name: None,
            kind: StructKind::Struct,
            wire_tag: None,
            fields: vec![],
            support: None,
        });
        let wallet = wallet_with(vec![transfer()]);

        let rendered = render_wallet(&protocol, &wallet).expect("render wallet");

        assert!(rendered.contains("pub mod transfer {"));
        assert!(rendered.contains("pub const NAME: &str = \"transfer\";"));
        assert!(rendered.contains(
            "    pub struct Params {\n        pub from: String,\n        pub to: String,\n        pub memo: String,\n    }"
        ));
        assert!(
            rendered.contains("pub type Returns = crate::generated::types::SignedTransaction;")
        );
        assert!(!rendered.contains("pub const API"));
        assert!(!rendered.contains("pub const METHOD"));
        assert!(!rendered.contains("to_params_value"));
        assert!(!rendered.contains("parse_returns"));
    }

    #[test]
    fn the_static_list_describes_every_parameter_with_its_role_default_and_doc() {
        let protocol = minimal_protocol();
        let wallet = wallet_with(vec![transfer()]);

        let rendered = render_wallet(&protocol, &wallet).expect("render wallet");

        assert!(rendered.contains("pub static METHODS: &[WalletMethod] = &[\n    WalletMethod {\n        name: \"transfer\",\n        module: \"transfer\",\n        is_const: true,"));
        assert!(rendered.contains("                name: \"broadcast\",\n                rust_type: \"bool\",\n                required: false,\n                cpp_default: Some(\"false\"),\n                default_json: Some(\"false\"),\n                role: WalletParamRole::Broadcast,"));
        assert!(rendered.contains(
            "                role: WalletParamRole::Value,\n                doc: Some(\"a memo\"),"
        ));
        assert!(rendered.contains(
            "            summary: Some(\"Transfer an amount from one account to another.\"),"
        ));
        assert!(
            rendered.contains(
                "            returns: Some(\"the signed transaction transferring funds\"),"
            )
        );
        assert!(rendered.contains("        degraded: &[],"));
        assert!(rendered.contains(
            "file: \"libraries/wallet/include/graphene/wallet/wallet.hpp\",\n            line: 757,"
        ));
    }

    #[test]
    fn a_degraded_type_is_any_json_with_its_reason_listed() {
        let protocol = minimal_protocol();
        let info = WalletMethodDef {
            name: "info".to_string(),
            is_const: true,
            params: vec![],
            returns: TypeRef::AnyJson {
                reason: Some("unstructured Graphene variant type: variant".to_string()),
                source: None,
            },
            doc: None,
            source: None,
        };
        let wallet = wallet_with(vec![info]);

        let rendered = render_wallet(&protocol, &wallet).expect("render wallet");

        assert!(rendered.contains("pub type Returns = serde_json::Value;"));
        assert!(
            rendered
                .contains("degraded: &[\"returns: unstructured Graphene variant type: variant\"],")
        );
        assert!(rendered.contains(
            "doc: WalletDoc {\n            summary: None,\n            details: None,\n            returns: None,\n        },"
        ));
    }
}
