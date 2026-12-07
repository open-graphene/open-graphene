//! The chain's command-line wallet as the bindings describe it: every method of its `FC_API`
//! list, typed, with its doc sentences, and nothing a session could send.

use std::collections::BTreeSet;

use graphene_chain_mirrornet_bindings::generated::types::{AccountObject, SignedTransaction};
use graphene_chain_mirrornet_bindings::generated::wallet::{
    self, METHODS, WalletMethod, WalletParamRole,
};

fn method(name: &str) -> &'static WalletMethod {
    METHODS
        .iter()
        .find(|method| method.name == name)
        .unwrap_or_else(|| panic!("wallet method `{name}` is described"))
}

#[test]
fn every_method_of_the_wallets_fc_api_list_is_described_once_in_its_order() {
    let names: Vec<&str> = METHODS.iter().map(|method| method.name).collect();
    let distinct: BTreeSet<&str> = names.iter().copied().collect();

    assert_eq!(names.len(), 188);
    assert_eq!(distinct.len(), 188);
    assert_eq!(names.first(), Some(&"help"));
    assert_eq!(names.last(), Some(&"quit"));
}

#[test]
fn a_read_has_the_types_of_the_bindings_and_its_doc_sentences() {
    let get_account = method("get_account");
    let params = wallet::get_account::Params {
        account_name_or_id: "ai-payer".to_string(),
    };
    // Compiles only while `Returns` is the bindings' account object.
    let _returns: Option<wallet::get_account::Returns> = None::<AccountObject>;

    assert_eq!(get_account.module, "get_account");
    assert!(get_account.is_const);
    assert_eq!(
        get_account.returns_type,
        "crate::generated::types::AccountObject"
    );
    assert_eq!(
        get_account.doc.summary,
        Some("Returns information about the given account.")
    );
    assert_eq!(
        get_account.doc.returns,
        Some("the public account data stored in the blockchain")
    );
    assert_eq!(
        get_account.params[0].doc,
        Some("the name or ID of the account to provide information about")
    );
    assert_eq!(params.account_name_or_id, "ai-payer");
}

#[test]
fn the_broadcast_switch_is_described_but_no_field_of_params() {
    let transfer = method("transfer");
    let broadcast = transfer
        .params
        .iter()
        .find(|param| param.name == "broadcast")
        .expect("transfer has a broadcast switch");
    let params = wallet::transfer::Params {
        from: "ai-payer".to_string(),
        to: "ai-payee".to_string(),
        amount: "1.5".to_string(),
        asset_symbol_or_id: "MBT".to_string(),
        memo: String::new(),
    };
    // Compiles only while `Returns` is the bindings' signed transaction.
    let _returns: Option<wallet::transfer::Returns> = None::<SignedTransaction>;

    assert_eq!(broadcast.role, WalletParamRole::Broadcast);
    assert_eq!(broadcast.cpp_default, Some("false"));
    assert_eq!(broadcast.default_json, Some("false"));
    assert_eq!(
        serde_json::to_value(&params).unwrap()["asset_symbol_or_id"],
        "MBT"
    );
}

#[test]
fn defaults_are_kept_as_the_cpp_declares_them_and_as_json_where_known() {
    let set_fees = method("set_fees_on_builder_transaction");
    let get_account_limit_orders = method("get_account_limit_orders");

    assert_eq!(set_fees.params[1].cpp_default, Some("GRAPHENE_SYMBOL"));
    assert_eq!(set_fees.params[1].default_json, None);
    assert_eq!(get_account_limit_orders.params[3].default_json, Some("101"));
    assert_eq!(get_account_limit_orders.params[4].cpp_default, Some("{}"));
    assert_eq!(
        get_account_limit_orders.params[4].default_json,
        Some("null")
    );
}

#[test]
fn only_methods_with_a_truly_dynamic_cpp_type_degrade_to_any_json() {
    let degraded: Vec<(&str, &[&str])> = METHODS
        .iter()
        .filter(|method| !method.degraded.is_empty())
        .map(|method| (method.name, method.degraded))
        .collect();

    let names: Vec<&str> = degraded.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        vec![
            "info",
            "about",
            "get_htlc",
            "create_worker",
            "get_object",
            "propose_parameter_change",
            "propose_fee_change",
            "dbg_update_object",
            "network_get_connected_peers",
        ]
    );
    for (name, reasons) in degraded {
        for reason in reasons {
            assert!(
                reason.contains("unstructured Graphene variant type"),
                "{name}: {reason}"
            );
        }
    }
}
