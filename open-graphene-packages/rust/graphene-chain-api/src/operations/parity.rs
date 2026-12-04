//! Proof that every builder's pure step gives exactly the operations its session path built
//! before the split.
//!
//! A node played here over a local websocket answers the reads the builders make and keeps the
//! operations each `prepare()` sends to `get_required_fees`: the operations a builder built,
//! before the fees are written into them. The goldens in `graphene-chain-api/goldens/` were
//! recorded by this test from the code BEFORE the builders were split (commit message of the
//! split names it); a case's golden is the list of operation lists sent to `get_required_fees`,
//! then the operations of the prepared transaction.
//!
//! Record again only on purpose, when a builder's output is meant to change:
//! `RECORD_BUILDER_GOLDENS=1 cargo test parity`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Map, Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

use crate::{ChainApi, ChainApiError, PUBLIC_KEY_PREFIX};

pub(crate) const ALICE: &str = "1.2.100";
pub(crate) const BOB: &str = "1.2.101";
pub(crate) const CORE: &str = "1.3.0";
pub(crate) const USD: &str = "1.3.1";
pub(crate) const HEAD_TIME: &str = "2026-05-25T12:00:00";
/// What the node played here asks for each operation, in the asked asset.
pub(crate) const NODE_FEE: i64 = 7;

pub(crate) fn public_key() -> String {
    format!("{PUBLIC_KEY_PREFIX}7jDPoMwyjVH5obFmqzFNp4Ffp7G2nvC7FKFkrMBpo7Sy4uq5Mj")
}

pub(crate) fn other_public_key() -> String {
    format!("{PUBLIC_KEY_PREFIX}6MRyAjQq8ud7hVNYcfnVPJqcVpscN5So8BhtHuGYqET5GDW5CV")
}

pub(crate) fn golden_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../graphene-chain-api/goldens")
        .join(format!("builders-{}.json", crate::CHAIN_NAME))
}

pub(crate) fn account_json(id: &str, name: &str) -> Value {
    let authority = json!({
        "weight_threshold": 1,
        "account_auths": [],
        "key_auths": [[public_key(), 1]],
        "address_auths": [],
    });
    json!({
        "id": id,
        "name": name,
        "membership_expiration_date": "1970-01-01T00:00:00",
        "registrar": "1.2.0",
        "referrer": "1.2.0",
        "lifetime_referrer": "1.2.0",
        "network_fee_percentage": 0,
        "lifetime_referrer_fee_percentage": 0,
        "referrer_rewards_percentage": 0,
        "owner": authority,
        "active": authority,
        "options": {
            "memo_key": public_key(),
            "voting_account": "1.2.5",
            "num_witness": 3,
            "num_committee": 2,
            "votes": ["1:26", "0:11"],
            "extensions": [],
        },
        "num_committee_voted": 0,
        "statistics": "2.6.100",
        "whitelisting_accounts": [],
        "blacklisting_accounts": [],
        "whitelisted_accounts": [],
        "blacklisted_accounts": [],
        "owner_special_authority": [0, {}],
        "active_special_authority": [0, {}],
        "top_n_control_flags": 0,
        "creation_block_num": 1,
        "creation_time": "2026-01-01T00:00:00",
    })
}

pub(crate) fn asset_json(id: &str, symbol: &str, precision: u8) -> Value {
    json!({
        "id": id,
        "symbol": symbol,
        "precision": precision,
        "issuer": ALICE,
        "options": {
            "max_supply": 1_000_000_000_000i64,
            "market_fee_percent": 10,
            "max_market_fee": 5_000,
            "issuer_permissions": 79,
            "flags": 0,
            "core_exchange_rate": {
                "base": {"amount": 1, "asset_id": id},
                "quote": {"amount": 1, "asset_id": CORE},
            },
            "whitelist_authorities": [],
            "blacklist_authorities": [],
            "whitelist_markets": [],
            "blacklist_markets": [],
            "description": "the asset before the update",
            "extensions": {},
        },
        "dynamic_asset_data_id": "2.3.1",
        "creation_block_num": 1,
        "creation_time": "2026-01-01T00:00:00",
    })
}

pub(crate) fn dynamic_global_properties_json() -> Value {
    json!({
        "id": "2.1.0",
        "head_block_number": 100,
        "head_block_id": format!("00000064{}{}", "11223344", "00".repeat(12)),
        "time": HEAD_TIME,
        "current_witness": "1.6.1",
        "next_maintenance_time": HEAD_TIME,
        "last_vote_tally_time": HEAD_TIME,
        "last_budget_time": HEAD_TIME,
        "witness_budget": 0,
        "total_pob": 0,
        "total_inactive": 0,
        "accounts_registered_this_interval": 0,
        "recently_missed_count": 0,
        "current_aslot": 1,
        "recent_slots_filled": "1",
        "dynamic_flags": 0,
        "last_irreversible_block_num": 99,
        "maintenance_seed": "1",
    })
}

/// The chain parameters of every chain at once: a chain's bindings skip the fields it lacks.
pub(crate) fn chain_parameters_json() -> Value {
    json!({
        "current_fees": {"parameters": [], "scale": 10000},
        "block_interval": 3,
        "maintenance_interval": 86400,
        "maintenance_skip_slots": 3,
        "committee_proposal_review_period": 3600,
        "maximum_transaction_size": 98304,
        "maximum_block_size": 2097152,
        "maximum_time_until_expiration": 86400,
        "maximum_proposal_lifetime": 2419200,
        "maximum_asset_whitelist_authorities": 10,
        "maximum_asset_feed_publishers": 10,
        "maximum_witness_count": 1001,
        "maximum_committee_count": 1001,
        "maximum_authority_membership": 10,
        "reserve_percent_of_fee": 2000,
        "network_percent_of_fee": 2000,
        "lifetime_referrer_percent_of_fee": 3000,
        "cashback_vesting_period_seconds": 31536000,
        "cashback_vesting_threshold": 10000000,
        "count_non_member_votes": true,
        "allow_non_member_whitelists": false,
        "witness_pay_per_block": 1000000,
        "worker_budget_per_day": "50000000000",
        // R-Squared's switch for the worker budget, not an amount.
        "worker_budget": false,
        "max_predicate_opcode": 1,
        "fee_liquidation_threshold": 10000000,
        "accounts_per_fee_scale": 1000,
        "account_fee_scale_bitshifts": 4,
        "max_authority_depth": 2,
        "mirrornet_witnesses_top_max": 21,
        "mirrornet_witnesses_active_max": 21,
        "rsquared_witnesses_top_max": 21,
        "rsquared_witnesses_active_max": 21,
        "extensions": {
            "custom_authority_options": {
                "max_custom_authority_lifetime_seconds": 7200,
                "max_custom_authorities_per_account": 10,
                "max_custom_authorities_per_account_op": 3,
                "max_custom_authority_restrictions": 10,
            },
        },
    })
}

pub(crate) fn global_properties_json() -> Value {
    json!({
        "id": "2.0.0",
        "parameters": chain_parameters_json(),
        "next_available_vote_id": 100,
        "active_committee_members": [],
        "active_witnesses": [],
    })
}

fn account_by_name_or_id(name_or_id: &str) -> Value {
    match name_or_id {
        "alice" | ALICE => account_json(ALICE, "alice"),
        "bob" | BOB => account_json(BOB, "bob"),
        _ => Value::Null,
    }
}

fn asset_by_symbol_or_id(symbol_or_id: &str) -> Value {
    match symbol_or_id {
        "CORE" | CORE => asset_json(CORE, "CORE", 5),
        "USD" | USD => asset_json(USD, "USD", 4),
        _ => Value::Null,
    }
}

/// The operations each `get_required_fees` received, in order.
type FeeRequests = Arc<Mutex<Vec<Value>>>;

async fn start_node(fee_requests: FeeRequests) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve(stream, fee_requests.clone()));
        }
    });

    format!("ws://{address}")
}

async fn serve(stream: TcpStream, fee_requests: FeeRequests) {
    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();

    while let Some(Ok(Message::Text(text))) = socket.next().await {
        let request: Value = serde_json::from_str(&text).unwrap();
        let method = request["params"][1].as_str().unwrap().to_owned();
        let params = request["params"][2].clone();

        let answer = match answer(&method, &params, &fee_requests) {
            Some(result) => json!({"id": request["id"], "jsonrpc": "2.0", "result": result}),
            None => {
                json!({"id": request["id"], "jsonrpc": "2.0", "error": {"message": "no such method"}})
            }
        };
        socket
            .send(Message::Text(answer.to_string()))
            .await
            .unwrap();
    }
}

fn answer(method: &str, params: &Value, fee_requests: &FeeRequests) -> Option<Value> {
    let first_of = |list: &Value| list[0][0].as_str().unwrap_or_default().to_owned();

    match method {
        "login" => Some(json!(true)),
        "database" => Some(json!(2)),
        "network_broadcast" => Some(json!(3)),
        "get_chain_id" => Some(json!(bindings::generated::ids::CHAIN_ID_HEX)),
        "get_dynamic_global_properties" => Some(dynamic_global_properties_json()),
        "get_global_properties" => Some(global_properties_json()),
        "get_accounts" => Some(json!([account_by_name_or_id(&first_of(params))])),
        "get_assets" | "lookup_asset_symbols" => {
            Some(json!([asset_by_symbol_or_id(&first_of(params))]))
        }
        "get_account_balances" => {
            Some(json!([{"amount": 1_000_000_000i64, "asset_id": params[1][0]}]))
        }
        "get_required_fees" => {
            let operations = params[0].as_array().unwrap().clone();
            let fee_asset = params[1].clone();
            fee_requests
                .lock()
                .unwrap()
                .push(Value::Array(operations.clone()));
            let fees = operations
                .iter()
                .map(|_| json!({"amount": NODE_FEE, "asset_id": fee_asset}))
                .collect::<Vec<_>>();
            Some(Value::Array(fees))
        }
        _ => None,
    }
}

/// The names of the cases, one or more per builder.
pub(crate) fn case_names() -> Vec<&'static str> {
    let mut names = vec![
        "transfer_raw",
        "transfer_decimal_by_names",
        "transaction_two_operations",
        "limit_order_create",
        "limit_order_cancel",
        "account_update_options",
        "account_update_authorities",
        "account_create_keys",
        "account_create_authorities",
        "account_upgrade",
        "account_whitelist",
        "account_transfer",
        "asset_issue",
        "asset_reserve",
        "asset_update",
        "asset_create",
        "asset_update_issuer",
        "asset_fund_fee_pool",
        "asset_claim_pool",
        "asset_claim_fees",
        "asset_settle",
        "asset_global_settle",
        "asset_update_feed_producers",
        "asset_publish_feed",
        "override_transfer",
        "asset_update_bitasset",
        "htlc_create",
        "htlc_redeem",
        "htlc_extend",
        "call_order_update",
        "withdraw_permission_create_default_start",
        "withdraw_permission_create_given_start",
        "withdraw_permission_update_default_start",
        "withdraw_permission_claim",
        "withdraw_permission_delete",
        "vesting_balance_create_linear_default_start",
        "vesting_balance_create_cdd_given_start",
        "vesting_balance_create_instant",
        "vesting_balance_withdraw",
        "ticket_create",
        "ticket_update",
        "ticket_update_whole",
        "proposal_create",
        "proposal_update",
        "proposal_delete",
        "committee_member_create",
        "committee_member_update",
        "witness_create",
        "witness_update",
        "worker_create_vesting",
        "worker_create_burn",
        "custom",
        "custom_authority_create_default_period",
        "custom_authority_create_given_period",
        "custom_authority_update",
        "custom_authority_delete",
        "assert",
        "balance_claim",
        "committee_member_update_global_parameters",
    ];
    #[cfg(feature = "bitshares7")]
    names.extend([
        "limit_order_update",
        "limit_order_update_extend",
        "credit_offer_create_default_disable_time",
        "credit_offer_create_given_disable_time",
        "credit_offer_update",
        "credit_offer_delete",
        "credit_offer_accept",
        "credit_deal_repay",
        "credit_deal_update",
        "samet_fund_create",
        "samet_fund_update",
        "samet_fund_delete",
        "samet_fund_borrow",
        "samet_fund_repay",
        "liquidity_pool_create",
        "liquidity_pool_delete",
        "liquidity_pool_deposit",
        "liquidity_pool_withdraw",
        "liquidity_pool_exchange",
        "liquidity_pool_update",
        "bid_collateral",
        "transfer_to_blind",
        "blind_transfer",
        "transfer_from_blind",
    ]);
    names
}

fn operations_json<T: serde::Serialize>(operations: &[T]) -> Value {
    serde_json::to_value(operations).unwrap()
}

fn price(
    base_amount: i64,
    base_asset: &str,
    quote_amount: i64,
    quote_asset: &str,
) -> (i64, String, i64, String) {
    (
        base_amount,
        base_asset.to_string(),
        quote_amount,
        quote_asset.to_string(),
    )
}

/// Runs one case through the session path and gives the operations of the prepared transaction.
async fn run_session_case(api: &mut ChainApi, name: &str) -> Result<Value, ChainApiError> {
    let commitment = vec![2u8; 33];
    let range_proof = vec![9u8; 40];
    let blinding_factor = vec![5u8; 32];
    let (base, base_asset, quote, quote_asset) = price(10, USD, 25, CORE);

    let prepared = match name {
        "transfer_raw" => {
            let transfer = api
                .operations()
                .transfer()
                .from(ALICE)
                .to(BOB)
                .amount_raw(12_345, CORE)
                .max_fee_raw(1_000)
                .prepare()
                .await?;
            return Ok(operations_json(&transfer.transaction().operations));
        }
        "transfer_decimal_by_names" => {
            let transfer = api
                .operations()
                .transfer()
                .from("alice")
                .to("bob")
                .amount_decimal("1.25", "USD")
                .fee_asset("USD")
                .max_fee_raw(1_000)
                .prepare()
                .await?;
            return Ok(operations_json(&transfer.transaction().operations));
        }
        "transaction_two_operations" => {
            let cancel = bindings::generated::static_variants::Operation::limit_order_cancel(
                bindings::generated::operations::LimitOrderCancelOperation {
                    fee: crate::Asset::new(0, crate::AssetId(CORE.to_string())),
                    fee_paying_account: crate::AccountId(ALICE.to_string()),
                    order: crate::LimitOrderId("1.7.42".to_string()),
                    extensions: vec![],
                },
            );
            api.operations()
                .transaction()
                .add_operation(cancel.clone())
                .add_operation(cancel)
                .fee_asset(USD)
                .max_fee(100)
                .prepare()
                .await?
        }
        "limit_order_create" => {
            api.operations()
                .limit_order_create(ALICE)
                .sell(1_000, CORE)
                .receive(30, USD)
                .fill_or_kill(true)
                .order_duration(Duration::from_secs(600))
                .prepare()
                .await?
        }
        "limit_order_cancel" => {
            api.operations()
                .limit_order_cancel(ALICE, "1.7.42")
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "limit_order_update" => {
            api.operations()
                .limit_order_update(ALICE, "1.7.42")
                .new_price(base, base_asset, quote, quote_asset)
                .add_to_sell(50, CORE)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "limit_order_update_extend" => {
            api.operations()
                .limit_order_update(ALICE, "1.7.42")
                .remove_from_sell(20, CORE)
                .extend_by(Duration::from_secs(900))
                .prepare()
                .await?
        }
        "account_update_options" => {
            api.operations()
                .account_update(ALICE)
                .memo_key(other_public_key())
                .voting_account(BOB)
                .num_witness(5)
                .votes(["1:30"])
                .prepare()
                .await?
        }
        "account_update_authorities" => {
            let authority = crate::Authority {
                weight_threshold: 2,
                account_auths: vec![(crate::AccountId(BOB.to_string()), 1)],
                key_auths: vec![(other_public_key(), 1)],
                address_auths: vec![],
            };
            api.operations()
                .account_update(ALICE)
                .owner(authority.clone())
                .active(authority)
                .prepare()
                .await?
        }
        "account_create_keys" => {
            api.operations()
                .account_create(ALICE, "carol-new")
                .keys(public_key())
                .memo_key(other_public_key())
                .referrer(BOB, 50)
                .prepare()
                .await?
        }
        "account_create_authorities" => {
            let authority = crate::Authority {
                weight_threshold: 1,
                account_auths: vec![(crate::AccountId(BOB.to_string()), 1)],
                key_auths: vec![],
                address_auths: vec![],
            };
            api.operations()
                .account_create(ALICE, "dave-new")
                .owner_authority(authority.clone())
                .active_authority(authority)
                .owner_key(public_key())
                .active_key(public_key())
                .memo_key(public_key())
                .prepare()
                .await?
        }
        "account_upgrade" => {
            api.operations()
                .account_upgrade(ALICE)
                .lifetime_member(true)
                .prepare()
                .await?
        }
        "account_whitelist" => {
            api.operations()
                .account_whitelist(ALICE, BOB)
                .black_listed()
                .prepare()
                .await?
        }
        "account_transfer" => {
            api.operations()
                .account_transfer(ALICE, BOB)
                .prepare()
                .await?
        }
        "asset_issue" => {
            api.operations()
                .asset_issue(ALICE)
                .issue(500, USD)
                .to(BOB)
                .prepare()
                .await?
        }
        "asset_reserve" => {
            api.operations()
                .asset_reserve(ALICE)
                .amount(40, USD)
                .prepare()
                .await?
        }
        "asset_update" => {
            api.operations()
                .asset_update(ALICE, USD)
                .new_issuer(BOB)
                .description("the asset after the update")
                .max_supply(2_000_000)
                .market_fee_percent(25)
                .max_market_fee(9)
                .flags(4)
                .prepare()
                .await?
        }
        "asset_create" => {
            api.operations()
                .asset_create(ALICE, "GOLD", 3)
                .max_supply(1_000_000)
                .market_fee_percent(5)
                .description("gold")
                .prepare()
                .await?
        }
        "asset_update_issuer" => {
            api.operations()
                .asset_update_issuer(ALICE, USD, BOB)
                .prepare()
                .await?
        }
        "asset_fund_fee_pool" => {
            api.operations()
                .asset_fund_fee_pool(ALICE, USD, 1_000)
                .prepare()
                .await?
        }
        "asset_claim_pool" => {
            api.operations()
                .asset_claim_pool(ALICE, USD, 300)
                .prepare()
                .await?
        }
        "asset_claim_fees" => {
            api.operations()
                .asset_claim_fees(ALICE)
                .amount(60, USD)
                .prepare()
                .await?
        }
        "asset_settle" => {
            api.operations()
                .asset_settle(ALICE)
                .amount(70, USD)
                .prepare()
                .await?
        }
        "asset_global_settle" => {
            api.operations()
                .asset_global_settle(ALICE, USD)
                .settle_price(base, base_asset, quote, quote_asset)
                .prepare()
                .await?
        }
        "asset_update_feed_producers" => {
            api.operations()
                .asset_update_feed_producers(ALICE, USD)
                .producers([ALICE, BOB])
                .prepare()
                .await?
        }
        "asset_publish_feed" => {
            api.operations()
                .asset_publish_feed(ALICE, USD)
                .settlement_price(10, USD, 25, CORE)
                .core_exchange_rate(11, USD, 26, CORE)
                .maintenance_collateral_ratio(1750)
                .maximum_short_squeeze_ratio(1100)
                .prepare()
                .await?
        }
        "override_transfer" => {
            api.operations()
                .override_transfer(ALICE, BOB, ALICE)
                .amount(80, USD)
                .prepare()
                .await?
        }
        "asset_update_bitasset" => {
            api.operations()
                .asset_update_bitasset(ALICE, USD, CORE)
                .feed_lifetime_sec(3600)
                .minimum_feeds(3)
                .force_settlement_delay_sec(600)
                .force_settlement_offset_percent(100)
                .maximum_force_settlement_volume(2000)
                .prepare()
                .await?
        }
        "htlc_create" => {
            api.operations()
                .htlc_create(ALICE, BOB)
                .amount(90, CORE)
                .lock_sha256(b"the preimage")
                .claim_period(Duration::from_secs(7200))
                .prepare()
                .await?
        }
        "htlc_redeem" => {
            api.operations()
                .htlc_redeem("1.16.4", BOB)
                .preimage(b"the preimage")
                .prepare()
                .await?
        }
        "htlc_extend" => {
            api.operations()
                .htlc_extend("1.16.4", ALICE)
                .extend_by(Duration::from_secs(1800))
                .prepare()
                .await?
        }
        "call_order_update" => {
            api.operations()
                .call_order_update(ALICE)
                .delta_collateral(1_000, CORE)
                .delta_debt(10, USD)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "credit_offer_create_default_disable_time" => {
            api.operations()
                .credit_offer_create(ALICE, CORE, 50_000)
                .fee_rate(500)
                .max_duration_seconds(86400)
                .min_deal_amount(100)
                .enabled(true)
                .accept_collateral(USD, 1, USD, 30, CORE)
                .accept_borrower(BOB, 10_000)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "credit_offer_create_given_disable_time" => {
            api.operations()
                .credit_offer_create(ALICE, CORE, 50_000)
                .auto_disable_time("2026-06-01T00:00:00")
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "credit_offer_update" => {
            api.operations()
                .credit_offer_update(ALICE, "1.21.3")
                .delta_amount(-100, CORE)
                .fee_rate(400)
                .max_duration_seconds(3600)
                .min_deal_amount(5)
                .enabled(false)
                .auto_disable_time("2026-07-01T00:00:00")
                .accept_collateral(USD, 1, USD, 31, CORE)
                .accept_borrower(BOB, 900)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "credit_offer_delete" => {
            api.operations()
                .credit_offer_delete(ALICE, "1.21.3")
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "credit_offer_accept" => {
            api.operations()
                .credit_offer_accept(BOB, "1.21.3")
                .borrow(1_000, CORE)
                .collateral(50, USD)
                .max_fee_rate(600)
                .min_duration_seconds(3600)
                .auto_repay(1)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "credit_deal_repay" => {
            api.operations()
                .credit_deal_repay(BOB, "1.22.7")
                .repay(1_000, CORE)
                .credit_fee(12, CORE)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "credit_deal_update" => {
            api.operations()
                .credit_deal_update(BOB, "1.22.7", 2)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "samet_fund_create" => {
            api.operations()
                .samet_fund_create(ALICE, CORE, 10_000)
                .fee_rate(300)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "samet_fund_update" => {
            api.operations()
                .samet_fund_update(ALICE, "1.20.2")
                .delta_amount(500, CORE)
                .fee_rate(350)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "samet_fund_delete" => {
            api.operations()
                .samet_fund_delete(ALICE, "1.20.2")
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "samet_fund_borrow" => {
            api.operations()
                .samet_fund_borrow(BOB, "1.20.2")
                .amount(700, CORE)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "samet_fund_repay" => {
            api.operations()
                .samet_fund_repay(BOB, "1.20.2")
                .repay(700, CORE)
                .fund_fee(3, CORE)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "liquidity_pool_create" => {
            api.operations()
                .liquidity_pool_create(ALICE)
                .assets(CORE, USD)
                .share_asset("1.3.2")
                .taker_fee_percent(30)
                .withdrawal_fee_percent(10)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "liquidity_pool_delete" => {
            api.operations()
                .liquidity_pool_delete(ALICE, "1.19.1")
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "liquidity_pool_deposit" => {
            api.operations()
                .liquidity_pool_deposit(ALICE, "1.19.1")
                .amount_a(100, CORE)
                .amount_b(4, USD)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "liquidity_pool_withdraw" => {
            api.operations()
                .liquidity_pool_withdraw(ALICE, "1.19.1")
                .share_amount(55, "1.3.2")
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "liquidity_pool_exchange" => {
            api.operations()
                .liquidity_pool_exchange(ALICE, "1.19.1")
                .sell(100, CORE)
                .min_to_receive(3, USD)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "liquidity_pool_update" => {
            api.operations()
                .liquidity_pool_update(ALICE, "1.19.1")
                .taker_fee_percent(40)
                .withdrawal_fee_percent(20)
                .prepare()
                .await?
        }
        "withdraw_permission_create_default_start" => {
            api.operations()
                .withdraw_permission_create(ALICE, BOB)
                .limit(100, CORE)
                .period_sec(3600)
                .periods_until_expiration(12)
                .prepare()
                .await?
        }
        "withdraw_permission_create_given_start" => {
            api.operations()
                .withdraw_permission_create(ALICE, BOB)
                .limit(100, CORE)
                .period_start_time("2026-06-01T00:00:00")
                .prepare()
                .await?
        }
        "withdraw_permission_update_default_start" => {
            api.operations()
                .withdraw_permission_update(ALICE, BOB, "1.12.3")
                .limit(150, CORE)
                .period_sec(7200)
                .periods_until_expiration(6)
                .prepare()
                .await?
        }
        "withdraw_permission_claim" => {
            api.operations()
                .withdraw_permission_claim("1.12.3", ALICE, BOB)
                .amount(100, CORE)
                .prepare()
                .await?
        }
        "withdraw_permission_delete" => {
            api.operations()
                .withdraw_permission_delete(ALICE, BOB, "1.12.3")
                .prepare()
                .await?
        }
        "vesting_balance_create_linear_default_start" => {
            api.operations()
                .vesting_balance_create(ALICE, BOB)
                .amount(1_000, CORE)
                .linear(3600, 86400)
                .prepare()
                .await?
        }
        "vesting_balance_create_cdd_given_start" => {
            api.operations()
                .vesting_balance_create(ALICE, BOB)
                .amount(1_000, CORE)
                .cdd(86400)
                .start_time("2026-06-01T00:00:00")
                .prepare()
                .await?
        }
        "vesting_balance_create_instant" => {
            api.operations()
                .vesting_balance_create(ALICE, BOB)
                .amount(1_000, CORE)
                .prepare()
                .await?
        }
        "vesting_balance_withdraw" => {
            api.operations()
                .vesting_balance_withdraw("1.13.9", BOB)
                .amount(250, CORE)
                .prepare()
                .await?
        }
        "ticket_create" => {
            api.operations()
                .ticket_create(ALICE, 2)
                .amount(5_000, CORE)
                .prepare()
                .await?
        }
        "ticket_update" => {
            api.operations()
                .ticket_update("1.18.4", ALICE, 3)
                .amount(1_000, CORE)
                .prepare()
                .await?
        }
        "ticket_update_whole" => {
            api.operations()
                .ticket_update("1.18.4", ALICE, 0)
                .prepare()
                .await?
        }
        "proposal_create" => {
            let transfer = bindings::generated::static_variants::Operation::transfer(
                bindings::generated::operations::TransferOperation {
                    fee: crate::Asset::new(0, crate::AssetId(CORE.to_string())),
                    from: crate::AccountId(ALICE.to_string()),
                    to: crate::AccountId(BOB.to_string()),
                    amount: crate::Asset::new(100, crate::AssetId(CORE.to_string())),
                    memo: None,
                    extensions: vec![],
                },
            );
            let cancel = bindings::generated::static_variants::Operation::limit_order_cancel(
                bindings::generated::operations::LimitOrderCancelOperation {
                    fee: crate::Asset::new(0, crate::AssetId(CORE.to_string())),
                    fee_paying_account: crate::AccountId(ALICE.to_string()),
                    order: crate::LimitOrderId("1.7.42".to_string()),
                    extensions: vec![],
                },
            );
            api.operations()
                .proposal_create(ALICE)
                .propose(transfer.clone())
                .propose(cancel)
                .companion(transfer)
                .expiration(Duration::from_secs(7200))
                .review_period(Duration::from_secs(600))
                .prepare()
                .await?
        }
        "proposal_update" => {
            api.operations()
                .proposal_update(ALICE, "1.10.5")
                .approve_active("bob")
                .unapprove_active(ALICE)
                .approve_owner(BOB)
                .unapprove_owner("alice")
                .approve_key(public_key())
                .unapprove_key(other_public_key())
                .prepare()
                .await?
        }
        "proposal_delete" => {
            api.operations()
                .proposal_delete(ALICE, "1.10.5")
                .using_owner_authority(true)
                .prepare()
                .await?
        }
        "committee_member_create" => {
            api.operations()
                .committee_member_create(ALICE)
                .url("https://alice.example")
                .prepare()
                .await?
        }
        "committee_member_update" => {
            api.operations()
                .committee_member_update("1.5.3", ALICE)
                .url("https://alice.example/new")
                .prepare()
                .await?
        }
        "witness_create" => {
            api.operations()
                .witness_create(ALICE, public_key())
                .url("https://witness.example")
                .prepare()
                .await?
        }
        "witness_update" => {
            api.operations()
                .witness_update("1.6.8", ALICE)
                .url("https://witness.example/new")
                .signing_key(other_public_key())
                .prepare()
                .await?
        }
        "worker_create_vesting" => {
            api.operations()
                .worker_create(ALICE, "a worker")
                .daily_pay(1_000)
                .work_period("2026-06-01T00:00:00", "2026-12-01T00:00:00")
                .url("https://worker.example")
                .vesting(30)
                .prepare()
                .await?
        }
        "worker_create_burn" => {
            api.operations()
                .worker_create(ALICE, "a burner")
                .daily_pay(10)
                .work_period("2026-06-01T00:00:00", "2026-07-01T00:00:00")
                .burn()
                .prepare()
                .await?
        }
        "custom" => {
            api.operations()
                .custom(ALICE)
                .require_auth(BOB)
                .id(7)
                .data(b"payload".to_vec())
                .prepare()
                .await?
        }
        "custom_authority_create_default_period" => {
            api.operations()
                .custom_authority_create(ALICE, 0)
                .auth_key(public_key())
                .enabled(true)
                .prepare()
                .await?
        }
        "custom_authority_create_given_period" => {
            let authority = crate::Authority {
                weight_threshold: 1,
                account_auths: vec![(crate::AccountId(BOB.to_string()), 1)],
                key_auths: vec![],
                address_auths: vec![],
            };
            api.operations()
                .custom_authority_create(ALICE, 0)
                .auth(authority)
                .valid_period("2026-06-01T00:00:00", "2026-06-02T00:00:00")
                .prepare()
                .await?
        }
        "custom_authority_update" => {
            api.operations()
                .custom_authority_update(ALICE, "1.17.2")
                .enabled(false)
                .valid_period("2026-06-01T00:00:00", "2026-06-03T00:00:00")
                .auth_key(other_public_key())
                .remove_restriction(1)
                .prepare()
                .await?
        }
        "custom_authority_delete" => {
            api.operations()
                .custom_authority_delete(ALICE, "1.17.2")
                .prepare()
                .await?
        }
        "assert" => {
            api.operations()
                .assert(ALICE)
                .assert_account_name(BOB, "bob")
                .assert_asset_symbol(USD, "USD")
                .assert_block_id(vec![1u8; 20])
                .require_auth(BOB)
                .prepare()
                .await?
        }
        "balance_claim" => {
            api.operations()
                .balance_claim(ALICE, "1.15.0", public_key())
                .amount(4_000, CORE)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "bid_collateral" => {
            api.operations()
                .bid_collateral(ALICE)
                .collateral(1_000, CORE)
                .debt_covered(10, USD)
                .prepare()
                .await?
        }
        "committee_member_update_global_parameters" => {
            let parameters: crate::ChainParameters =
                serde_json::from_value(chain_parameters_json()).unwrap();
            api.operations()
                .committee_member_update_global_parameters(parameters)
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "transfer_to_blind" => {
            api.operations()
                .transfer_to_blind(ALICE, 1_000, CORE)
                .blinding_factor(blinding_factor)
                .output(commitment, range_proof, public_key())
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "blind_transfer" => {
            api.operations()
                .blind_transfer()
                .input(commitment.clone(), public_key())
                .output(commitment, range_proof, other_public_key())
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "transfer_from_blind" => {
            api.operations()
                .transfer_from_blind(BOB, 900, CORE)
                .blinding_factor(blinding_factor)
                .input(commitment, public_key())
                .prepare()
                .await?
        }
        other => panic!("no session case {other}"),
    };

    Ok(operations_json(&prepared.transaction().operations))
}

/// What one case gives: the operations sent for pricing, then the prepared ones.
async fn record_session_case(url: &str, fee_requests: &FeeRequests, name: &str) -> Value {
    fee_requests.lock().unwrap().clear();

    let mut api = ChainApi::connect([url], None).await.unwrap();
    let prepared = run_session_case(&mut api, name)
        .await
        .unwrap_or_else(|error| panic!("case {name}: {error}"));

    let priced = fee_requests.lock().unwrap().clone();
    json!({
        "priced": priced,
        "prepared": prepared,
    })
}

pub(crate) fn read_goldens() -> Map<String, Value> {
    let text = std::fs::read_to_string(golden_path())
        .unwrap_or_else(|error| panic!("{}: {error}", golden_path().display()));
    serde_json::from_str(&text).unwrap()
}

#[tokio::test]
async fn session_builders_give_the_recorded_operations() {
    let fee_requests = FeeRequests::default();
    let url = start_node(fee_requests.clone()).await;

    let mut recorded = Map::new();
    for name in case_names() {
        let case = record_session_case(&url, &fee_requests, name).await;
        recorded.insert(name.to_string(), case);
    }

    if std::env::var_os("RECORD_BUILDER_GOLDENS").is_some() {
        let text = serde_json::to_string_pretty(&Value::Object(recorded)).unwrap();
        std::fs::create_dir_all(golden_path().parent().unwrap()).unwrap();
        std::fs::write(golden_path(), text + "\n").unwrap();
        return;
    }

    let goldens = read_goldens();
    assert_eq!(
        goldens.len(),
        recorded.len(),
        "cases and goldens differ in number"
    );
    for (name, case) in recorded {
        assert_eq!(goldens.get(&name), Some(&case), "case {name}");
    }
}
