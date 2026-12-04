//! The node methods the old wallet's reads call, each bound with its API, its positional
//! parameters and its answer; and the rule for a parameter left out before a given one.

use graphene_chain_mirrornet_bindings::generated::rpc::{custom_operations, database, history};
use graphene_chain_mirrornet_bindings::generated::{
    CommitteeMemberId, LimitOrderId, OperationHistoryId, SignedTransaction, WitnessId,
};
use serde_json::{Value, json};

fn empty_signed_transaction() -> SignedTransaction {
    serde_json::from_value(json!({
        "ref_block_num": 0,
        "ref_block_prefix": 0,
        "expiration": "2026-12-04T12:00:00",
        "operations": [],
        "extensions": [],
        "signatures": []
    }))
    .expect("an empty signed transaction")
}

#[test]
fn each_database_method_is_bound_with_its_positional_parameters() {
    let calls: Vec<(&str, &str, Value)> = vec![
        (
            database::get_potential_signatures::API,
            database::get_potential_signatures::METHOD,
            database::get_potential_signatures::Params {
                trx: empty_signed_transaction(),
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::get_required_signatures::API,
            database::get_required_signatures::METHOD,
            database::get_required_signatures::Params {
                trx: empty_signed_transaction(),
                available_keys: vec![
                    "MBT6MRyAjQq8ud7hVNYcfnVPJqcVpscN5So8BhtHuGYqET5GDW5CV".to_string(),
                ],
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::get_order_book::API,
            database::get_order_book::METHOD,
            database::get_order_book::Params {
                base: "MBT".to_string(),
                quote: "USD".to_string(),
                limit: None,
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::get_account_limit_orders::API,
            database::get_account_limit_orders::METHOD,
            database::get_account_limit_orders::Params {
                account_name_or_id: "ai-payer".to_string(),
                base: "MBT".to_string(),
                quote: "USD".to_string(),
                limit: Some(10),
                ostart_id: Some(LimitOrderId("1.7.5".to_string())),
                ostart_price: None,
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::get_call_orders::API,
            database::get_call_orders::METHOD,
            database::get_call_orders::Params {
                a: "USD".to_string(),
                limit: 5,
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::get_settle_orders::API,
            database::get_settle_orders::METHOD,
            database::get_settle_orders::Params {
                a: "USD".to_string(),
                limit: 5,
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::get_collateral_bids::API,
            database::get_collateral_bids::METHOD,
            database::get_collateral_bids::Params {
                a: "USD".to_string(),
                limit: 5,
                start: 0,
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::get_account_count::API,
            database::get_account_count::METHOD,
            database::get_account_count::Params {}
                .to_params_value()
                .unwrap(),
        ),
        (
            database::get_asset_count::API,
            database::get_asset_count::METHOD,
            database::get_asset_count::Params {}
                .to_params_value()
                .unwrap(),
        ),
        (
            database::get_witness_by_account::API,
            database::get_witness_by_account::METHOD,
            database::get_witness_by_account::Params {
                account_name_or_id: "init0".to_string(),
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::get_witnesses::API,
            database::get_witnesses::METHOD,
            database::get_witnesses::Params {
                witness_ids: vec![WitnessId("1.6.1".to_string())],
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::lookup_witness_accounts::API,
            database::lookup_witness_accounts::METHOD,
            database::lookup_witness_accounts::Params {
                lower_bound_name: String::new(),
                limit: 100,
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::get_committee_members::API,
            database::get_committee_members::METHOD,
            database::get_committee_members::Params {
                committee_member_ids: vec![CommitteeMemberId("1.5.0".to_string())],
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::get_committee_member_by_account::API,
            database::get_committee_member_by_account::METHOD,
            database::get_committee_member_by_account::Params {
                account_name_or_id: "init0".to_string(),
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::lookup_committee_member_accounts::API,
            database::lookup_committee_member_accounts::METHOD,
            database::lookup_committee_member_accounts::Params {
                lower_bound_name: String::new(),
                limit: 100,
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::get_vesting_balances::API,
            database::get_vesting_balances::METHOD,
            database::get_vesting_balances::Params {
                account_name_or_id: "ai-payer".to_string(),
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::is_public_key_registered::API,
            database::is_public_key_registered::METHOD,
            database::is_public_key_registered::Params {
                public_key: "MBT6MRyAjQq8ud7hVNYcfnVPJqcVpscN5So8BhtHuGYqET5GDW5CV".to_string(),
            }
            .to_params_value()
            .unwrap(),
        ),
        (
            database::get_balance_objects::API,
            database::get_balance_objects::METHOD,
            database::get_balance_objects::Params {
                addrs: vec!["MBTFAbAx7yuxt725qSZvfwWqkdCwp9ZnUama".to_string()],
            }
            .to_params_value()
            .unwrap(),
        ),
    ];

    let transaction = serde_json::to_value(empty_signed_transaction()).unwrap();
    let expected = vec![
        ("database", "get_potential_signatures", json!([transaction])),
        (
            "database",
            "get_required_signatures",
            json!([
                transaction,
                ["MBT6MRyAjQq8ud7hVNYcfnVPJqcVpscN5So8BhtHuGYqET5GDW5CV"]
            ]),
        ),
        ("database", "get_order_book", json!(["MBT", "USD"])),
        (
            "database",
            "get_account_limit_orders",
            json!(["ai-payer", "MBT", "USD", 10, "1.7.5"]),
        ),
        ("database", "get_call_orders", json!(["USD", 5])),
        ("database", "get_settle_orders", json!(["USD", 5])),
        ("database", "get_collateral_bids", json!(["USD", 5, 0])),
        ("database", "get_account_count", json!([])),
        ("database", "get_asset_count", json!([])),
        ("database", "get_witness_by_account", json!(["init0"])),
        ("database", "get_witnesses", json!([["1.6.1"]])),
        ("database", "lookup_witness_accounts", json!(["", 100])),
        ("database", "get_committee_members", json!([["1.5.0"]])),
        (
            "database",
            "get_committee_member_by_account",
            json!(["init0"]),
        ),
        (
            "database",
            "lookup_committee_member_accounts",
            json!(["", 100]),
        ),
        ("database", "get_vesting_balances", json!(["ai-payer"])),
        (
            "database",
            "is_public_key_registered",
            json!(["MBT6MRyAjQq8ud7hVNYcfnVPJqcVpscN5So8BhtHuGYqET5GDW5CV"]),
        ),
        (
            "database",
            "get_balance_objects",
            json!([["MBTFAbAx7yuxt725qSZvfwWqkdCwp9ZnUama"]]),
        ),
    ];

    assert_eq!(calls, expected);
}

#[test]
fn the_history_and_custom_operations_methods_are_bound_on_their_own_apis() {
    let relative = history::get_relative_account_history::Params {
        account_name_or_id: "ai-payer".to_string(),
        stop: None,
        limit: Some(20),
        start: None,
    };
    let by_operations = history::get_account_history_by_operations::Params {
        account_name_or_id: "ai-payer".to_string(),
        operation_types: vec![0],
        start: 0,
        limit: 100,
    };
    let storage = custom_operations::get_storage_info::Params {
        account_name_or_id: Some("ai-payer".to_string()),
        catalog: None,
        key: None,
        limit: Some(10),
        start_id: None,
    };

    assert_eq!(history::get_relative_account_history::API, "history");
    assert_eq!(
        relative.to_params_value().unwrap(),
        json!(["ai-payer", 0, 20])
    );
    assert_eq!(history::get_account_history_by_operations::API, "history");
    assert_eq!(
        by_operations.to_params_value().unwrap(),
        json!(["ai-payer", [0], 0, 100])
    );
    assert_eq!(
        custom_operations::get_storage_info::API,
        "custom_operations"
    );
    assert_eq!(
        storage.to_params_value().unwrap(),
        json!(["ai-payer", null, null, 10])
    );
}

#[test]
fn the_answers_decode_into_the_bound_types() {
    let count: database::get_account_count::Returns =
        database::get_account_count::parse_returns(json!(57)).unwrap();
    let names: database::lookup_witness_accounts::Returns =
        database::lookup_witness_accounts::parse_returns(json!([["init0", "1.6.1"]])).unwrap();
    let detail: history::get_account_history_by_operations::Returns =
        history::get_account_history_by_operations::parse_returns(json!({
            "total_count": 0,
            "operation_history_objs": []
        }))
        .unwrap();
    let storage: custom_operations::get_storage_info::Returns =
        custom_operations::get_storage_info::parse_returns(json!([{
            "id": "7.0.1",
            "account": "1.2.12",
            "catalog": "settings",
            "key": "theme",
            "value": {"dark": true}
        }]))
        .unwrap();

    assert_eq!(count, 57);
    assert_eq!(
        names,
        vec![("init0".to_string(), WitnessId("1.6.1".to_string()))]
    );
    assert_eq!(detail.total_count, 0);
    assert_eq!(storage[0].catalog, "settings");
}

#[test]
fn a_parameter_left_out_before_a_given_one_is_sent_as_its_cpp_default() {
    let params = history::get_account_history::Params {
        account_name_or_id: "ai-payer".to_string(),
        stop: None,
        limit: Some(10),
        start: None,
    };

    assert_eq!(
        params.to_params_value().unwrap(),
        json!(["ai-payer", "1.11.0", 10])
    );
}

#[test]
fn a_parameter_whose_default_the_node_decides_is_refused_when_a_later_one_is_given() {
    let params = history::get_account_history::Params {
        account_name_or_id: "ai-payer".to_string(),
        stop: Some(OperationHistoryId("1.11.0".to_string())),
        limit: None,
        start: Some(OperationHistoryId("1.11.90".to_string())),
    };

    let error = params.to_params_value().unwrap_err();

    assert!(
        error.to_string().contains("`limit` must be given"),
        "{error}"
    );
}

#[test]
fn an_optional_parameter_left_out_in_the_middle_is_sent_as_null() {
    let params = custom_operations::get_storage_info::Params {
        account_name_or_id: None,
        catalog: Some("settings".to_string()),
        key: None,
        limit: None,
        start_id: None,
    };

    assert_eq!(params.to_params_value().unwrap(), json!([null, "settings"]));
}
