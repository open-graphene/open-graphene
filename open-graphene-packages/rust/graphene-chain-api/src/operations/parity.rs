//! Proof that every builder's pure step gives exactly the operations its session path built
//! before the split, and that the session path still builds them.
//!
//! The goldens in `graphene-chain-api/goldens/` were recorded by the session test below from the
//! code BEFORE the builders were split (commit 6ae2cb0); a case's golden is the list of operation
//! lists sent to `get_required_fees` ("priced": the operations as a builder built them, before
//! fees), then the operations of the prepared transaction ("prepared").
//!
//! The session test (feature `session`) plays a node over a local websocket and runs every
//! `*Request::prepare()`. The pure test runs every pure step against [`FakeNode`], a
//! [`NodeReads`](crate::NodeReads) answering from the same objects, and compares its operations
//! and its pricing reads with the goldens.
//!
//! Record again only on purpose, when a builder's output is meant to change:
//! `RECORD_BUILDER_GOLDENS=1 cargo test parity`.

#[cfg(feature = "session")]
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(feature = "session")]
use futures_util::{SinkExt, StreamExt};
use serde_json::{Map, Value, json};
#[cfg(feature = "session")]
use tokio::net::{TcpListener, TcpStream};
#[cfg(feature = "session")]
use tokio_tungstenite::tungstenite::Message;

use bindings::generated::ids::{
    AccountId, AssetId, BalanceId, CommitteeMemberId, CustomAuthorityId, HtlcId, LimitOrderId,
    ProposalId, TicketId, VestingBalanceId, WithdrawPermissionId, WitnessId,
};
#[cfg(feature = "bitshares7")]
use bindings::generated::ids::{CreditDealId, CreditOfferId, LiquidityPoolId, SametFundId};
use bindings::generated::operations::{LimitOrderCancelOperation, TransferOperation};
use bindings::generated::static_variants::{HtlcHash, Operation, Predicate, WorkerInitializer};
use bindings::generated::types::{
    AccountNameEqLitPredicate, AccountObject, Asset, AssetObject, AssetSymbolEqLitPredicate,
    Authority, BlockIdPredicate, BurnWorkerInitializer, DynamicGlobalPropertyObject,
    GlobalPropertyObject, Price, PriceFeed, VestingBalanceWorkerInitializer,
};
#[cfg(feature = "bitshares7")]
use bindings::generated::types::{BlindInput, BlindOutput};
use sha2::{Digest, Sha256};

use super::build::*;
use super::reads::NodeReads;
#[cfg(feature = "session")]
use crate::ChainApi;
use crate::{ChainApiError, PUBLIC_KEY_PREFIX};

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
#[cfg(feature = "session")]
type FeeRequests = Arc<Mutex<Vec<Value>>>;

#[cfg(feature = "session")]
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

#[cfg(feature = "session")]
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

#[cfg(feature = "session")]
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
    let every_chain = vec![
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

    every_chain
        .into_iter()
        .chain(bitshares7_case_names())
        .collect()
}

#[cfg(feature = "bitshares7")]
fn bitshares7_case_names() -> Vec<&'static str> {
    vec![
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
    ]
}

#[cfg(not(feature = "bitshares7"))]
fn bitshares7_case_names() -> Vec<&'static str> {
    Vec::new()
}

#[cfg(feature = "session")]
fn operations_json<T: serde::Serialize>(operations: &[T]) -> Value {
    serde_json::to_value(operations).unwrap()
}

#[cfg(feature = "session")]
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

#[cfg(feature = "session")]
/// Runs one case through the session path and gives the operations of the prepared transaction.
async fn run_session_case(api: &mut ChainApi, name: &str) -> Result<Value, ChainApiError> {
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
                .blinding_factor(vec![5u8; 32])
                .output(vec![2u8; 33], vec![9u8; 40], public_key())
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "blind_transfer" => {
            api.operations()
                .blind_transfer()
                .input(vec![2u8; 33], public_key())
                .output(vec![2u8; 33], vec![9u8; 40], other_public_key())
                .prepare()
                .await?
        }
        #[cfg(feature = "bitshares7")]
        "transfer_from_blind" => {
            api.operations()
                .transfer_from_blind(BOB, 900, CORE)
                .blinding_factor(vec![5u8; 32])
                .input(vec![2u8; 33], public_key())
                .prepare()
                .await?
        }
        other => panic!("no session case {other}"),
    };

    Ok(operations_json(&prepared.transaction().operations))
}

#[cfg(feature = "session")]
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

#[cfg(feature = "session")]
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

/// A node read failure of the fake node: it refuses every read when told to.
#[derive(Debug, PartialEq)]
pub(crate) struct NodeUnreachable;

/// The node the pure steps ask: the same objects the websocket node serves, and the operations
/// each `required_fees` received.
#[derive(Default)]
pub(crate) struct FakeNode {
    pub(crate) priced: Vec<Vec<Operation>>,
    pub(crate) unreachable: bool,
}

impl FakeNode {
    fn answer<T: serde::de::DeserializeOwned>(&self, value: Value) -> Result<T, NodeUnreachable> {
        if self.unreachable {
            return Err(NodeUnreachable);
        }
        Ok(serde_json::from_value(value).unwrap())
    }
}

impl NodeReads for FakeNode {
    type Error = NodeUnreachable;

    async fn account(
        &mut self,
        account_name_or_id: &str,
    ) -> Result<Option<AccountObject>, NodeUnreachable> {
        self.answer(account_by_name_or_id(account_name_or_id))
    }

    async fn asset(
        &mut self,
        asset_symbol_or_id: &str,
    ) -> Result<Option<AssetObject>, NodeUnreachable> {
        self.answer(asset_by_symbol_or_id(asset_symbol_or_id))
    }

    async fn dynamic_global_properties(
        &mut self,
    ) -> Result<DynamicGlobalPropertyObject, NodeUnreachable> {
        self.answer(dynamic_global_properties_json())
    }

    async fn global_properties(&mut self) -> Result<GlobalPropertyObject, NodeUnreachable> {
        self.answer(global_properties_json())
    }

    async fn required_fees(
        &mut self,
        operations: &[Operation],
        fee_asset_id: &str,
    ) -> Result<Vec<Asset>, NodeUnreachable> {
        if self.unreachable {
            return Err(NodeUnreachable);
        }

        self.priced.push(operations.to_vec());
        let fee = Asset::new(NODE_FEE, AssetId(fee_asset_id.to_string()));
        Ok(vec![fee; operations.len()])
    }
}

fn asset(amount: i64, asset_id: &str) -> Asset {
    Asset::new(amount, AssetId(asset_id.to_string()))
}

fn account(id: &str) -> AccountId {
    AccountId(id.to_string())
}

fn authority_of_bob() -> Authority {
    Authority {
        weight_threshold: 1,
        account_auths: vec![(account(BOB), 1)],
        key_auths: vec![],
        address_auths: vec![],
    }
}

fn single_key(key: String) -> Authority {
    Authority {
        weight_threshold: 1,
        account_auths: vec![],
        key_auths: vec![(key, 1)],
        address_auths: vec![],
    }
}

fn cancel_of_order_42() -> Operation {
    Operation::limit_order_cancel(LimitOrderCancelOperation {
        fee: asset(0, CORE),
        fee_paying_account: account(ALICE),
        order: LimitOrderId("1.7.42".to_string()),
        extensions: vec![],
    })
}

fn transfer_of_100() -> Operation {
    Operation::transfer(TransferOperation {
        fee: asset(0, CORE),
        from: account(ALICE),
        to: account(BOB),
        amount: asset(100, CORE),
        memo: None,
        extensions: vec![],
    })
}

#[cfg(feature = "bitshares7")]
fn price_of(base_amount: i64, base_asset: &str, quote_amount: i64, quote_asset: &str) -> Price {
    Price::new(
        asset(base_amount, base_asset),
        asset(quote_amount, quote_asset),
    )
}

/// Runs one case through its pure step and gives the operations it built, as the session path
/// would send them for pricing. The values are the session case's, resolved.
async fn run_pure_case(node: &mut FakeNode, name: &str) -> Vec<Operation> {
    let one = |operation: Result<Operation, ChainApiError>| vec![operation.unwrap()];

    match name {
        "transfer_raw" => {
            let transfer = Transfer {
                from: ALICE.to_string(),
                to: BOB.to_string(),
                amount: TransferAmount::Raw {
                    amount: 12_345,
                    asset: CORE.to_string(),
                },
                fee_asset: None,
                memo: None,
            };
            vec![transfer.resolve(node).await.unwrap().operation()]
        }
        "transfer_decimal_by_names" => {
            let transfer = Transfer {
                from: "alice".to_string(),
                to: "bob".to_string(),
                amount: TransferAmount::Decimal {
                    amount: "1.25".to_string(),
                    asset: "USD".to_string(),
                },
                fee_asset: Some("USD".to_string()),
                memo: None,
            };
            vec![transfer.resolve(node).await.unwrap().operation()]
        }
        "transaction_two_operations" => vec![cancel_of_order_42(), cancel_of_order_42()],
        "limit_order_create" => {
            let order = LimitOrderCreate {
                seller: account(ALICE),
                amount_to_sell: asset(1_000, CORE),
                min_to_receive: asset(30, USD),
                fill_or_kill: true,
                order_duration: Duration::from_secs(600),
            };
            vec![order.resolve(node).await.unwrap()]
        }
        "limit_order_cancel" => one(LimitOrderCancel {
            fee_paying_account: account(ALICE),
            order: LimitOrderId("1.7.42".to_string()),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "limit_order_update" => {
            let update = LimitOrderUpdate {
                seller: account(ALICE),
                order: LimitOrderId("1.7.42".to_string()),
                new_price: Some(price_of(10, USD, 25, CORE)),
                delta_amount_to_sell: Some(asset(50, CORE)),
                new_duration: None,
            };
            vec![update.resolve(node).await.unwrap()]
        }
        #[cfg(feature = "bitshares7")]
        "limit_order_update_extend" => {
            let update = LimitOrderUpdate {
                seller: account(ALICE),
                order: LimitOrderId("1.7.42".to_string()),
                new_price: None,
                delta_amount_to_sell: Some(asset(-20, CORE)),
                new_duration: Some(Duration::from_secs(900)),
            };
            vec![update.resolve(node).await.unwrap()]
        }
        "account_update_options" => {
            let update = AccountUpdate {
                account: account(ALICE),
                owner: None,
                active: None,
                memo_key: Some(other_public_key()),
                voting_account: Some(account(BOB)),
                num_witness: Some(5),
                num_committee: None,
                votes: Some(vec!["1:30".to_string()]),
            };
            vec![update.resolve(node).await.unwrap()]
        }
        "account_update_authorities" => {
            let authority = Authority {
                weight_threshold: 2,
                account_auths: vec![(account(BOB), 1)],
                key_auths: vec![(other_public_key(), 1)],
                address_auths: vec![],
            };
            let update = AccountUpdate {
                account: account(ALICE),
                owner: Some(authority.clone()),
                active: Some(authority),
                memo_key: None,
                voting_account: None,
                num_witness: None,
                num_committee: None,
                votes: None,
            };
            vec![update.resolve(node).await.unwrap()]
        }
        "account_create_keys" => one(AccountCreate {
            registrar: account(ALICE),
            name: "carol-new".to_string(),
            referrer: account(BOB),
            referrer_percent: 50,
            owner: single_key(public_key()),
            active: single_key(public_key()),
            memo_key: other_public_key(),
        }
        .operation()),
        "account_create_authorities" => one(AccountCreate {
            registrar: account(ALICE),
            name: "dave-new".to_string(),
            referrer: account(ALICE),
            referrer_percent: 0,
            owner: authority_of_bob(),
            active: authority_of_bob(),
            memo_key: public_key(),
        }
        .operation()),
        "account_upgrade" => one(AccountUpgrade {
            account: account(ALICE),
            upgrade_to_lifetime_member: true,
        }
        .operation()),
        "account_whitelist" => one(AccountWhitelist {
            authorizing_account: account(ALICE),
            account_to_list: account(BOB),
            new_listing: 2,
        }
        .operation()),
        "account_transfer" => one(AccountTransfer {
            account: account(ALICE),
            new_owner: account(BOB),
        }
        .operation()),
        "asset_issue" => one(AssetIssue {
            issuer: account(ALICE),
            asset_to_issue: asset(500, USD),
            issue_to_account: account(BOB),
            memo: None,
        }
        .operation()),
        "asset_reserve" => one(AssetReserve {
            payer: account(ALICE),
            amount_to_reserve: asset(40, USD),
        }
        .operation()),
        "asset_update" => {
            let update = AssetUpdate {
                issuer: account(ALICE),
                asset: AssetId(USD.to_string()),
                new_issuer: Some(account(BOB)),
                description: Some("the asset after the update".to_string()),
                max_supply: Some(2_000_000),
                market_fee_percent: Some(25),
                max_market_fee: Some(9),
                flags: Some(4),
            };
            vec![update.resolve(node).await.unwrap()]
        }
        "asset_create" => one(AssetCreate {
            issuer: account(ALICE),
            symbol: "GOLD".to_string(),
            precision: 3,
            max_supply: 1_000_000,
            market_fee_percent: 5,
            description: "gold".to_string(),
        }
        .operation()),
        "asset_update_issuer" => one(AssetUpdateIssuer {
            issuer: account(ALICE),
            asset: AssetId(USD.to_string()),
            new_issuer: account(BOB),
        }
        .operation()),
        "asset_fund_fee_pool" => one(AssetFundFeePool {
            from_account: account(ALICE),
            asset: AssetId(USD.to_string()),
            amount: 1_000,
        }
        .operation()),
        "asset_claim_pool" => one(AssetClaimPool {
            issuer: account(ALICE),
            asset: AssetId(USD.to_string()),
            amount: 300,
        }
        .operation()),
        "asset_claim_fees" => one(AssetClaimFees {
            issuer: account(ALICE),
            amount: asset(60, USD),
        }
        .operation()),
        "asset_settle" => one(AssetSettle {
            account: account(ALICE),
            amount: asset(70, USD),
        }
        .operation()),
        "asset_global_settle" => one(AssetGlobalSettle {
            issuer: account(ALICE),
            asset: AssetId(USD.to_string()),
            settle_price: Price::new(asset(10, USD), asset(25, CORE)),
        }
        .operation()),
        "asset_update_feed_producers" => one(AssetUpdateFeedProducers {
            issuer: account(ALICE),
            asset: AssetId(USD.to_string()),
            producers: vec![account(ALICE), account(BOB)],
        }
        .operation()),
        "asset_publish_feed" => one(AssetPublishFeed {
            publisher: account(ALICE),
            asset: AssetId(USD.to_string()),
            feed: PriceFeed {
                settlement_price: Price::new(asset(10, USD), asset(25, CORE)),
                maintenance_collateral_ratio: 1750,
                maximum_short_squeeze_ratio: 1100,
                core_exchange_rate: Price::new(asset(11, USD), asset(26, CORE)),
            },
        }
        .operation()),
        "override_transfer" => one(OverrideTransfer {
            issuer: account(ALICE),
            from: account(BOB),
            to: account(ALICE),
            amount: asset(80, USD),
            memo: None,
        }
        .operation()),
        "asset_update_bitasset" => one(AssetUpdateBitasset {
            issuer: account(ALICE),
            asset: AssetId(USD.to_string()),
            short_backing_asset: AssetId(CORE.to_string()),
            feed_lifetime_sec: 3600,
            minimum_feeds: 3,
            force_settlement_delay_sec: 600,
            force_settlement_offset_percent: 100,
            maximum_force_settlement_volume: 2000,
        }
        .operation()),
        "htlc_create" => {
            let preimage = b"the preimage";
            let hash = Sha256::digest(preimage).to_vec();
            one(HtlcCreate {
                from: account(ALICE),
                to: account(BOB),
                amount: asset(90, CORE),
                preimage_hash: HtlcHash::HtlcAlgoSha256(Box::new(hash)),
                preimage_size: preimage.len() as u16,
                claim_period_seconds: 7200,
                memo: None,
            }
            .operation())
        }
        "htlc_redeem" => one(HtlcRedeem {
            htlc: HtlcId("1.16.4".to_string()),
            redeemer: account(BOB),
            preimage: b"the preimage".to_vec(),
        }
        .operation()),
        "htlc_extend" => one(HtlcExtend {
            htlc: HtlcId("1.16.4".to_string()),
            update_issuer: account(ALICE),
            seconds_to_add: 1800,
        }
        .operation()),
        "call_order_update" => one(CallOrderUpdate {
            funding_account: account(ALICE),
            delta_collateral: asset(1_000, CORE),
            delta_debt: asset(10, USD),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "credit_offer_create_default_disable_time" => {
            let offer = CreditOfferCreate {
                owner_account: account(ALICE),
                asset_type: AssetId(CORE.to_string()),
                balance: 50_000,
                fee_rate: 500,
                max_duration_seconds: 86400,
                min_deal_amount: 100,
                enabled: true,
                auto_disable_time: None,
                acceptable_collateral: vec![(AssetId(USD.to_string()), price_of(1, USD, 30, CORE))],
                acceptable_borrowers: vec![(account(BOB), 10_000)],
            };
            vec![offer.resolve(node).await.unwrap()]
        }
        #[cfg(feature = "bitshares7")]
        "credit_offer_create_given_disable_time" => {
            let offer = CreditOfferCreate {
                owner_account: account(ALICE),
                asset_type: AssetId(CORE.to_string()),
                balance: 50_000,
                fee_rate: 0,
                max_duration_seconds: 30 * 24 * 60 * 60,
                min_deal_amount: 0,
                enabled: true,
                auto_disable_time: Some("2026-06-01T00:00:00".to_string()),
                acceptable_collateral: vec![],
                acceptable_borrowers: vec![],
            };
            vec![offer.resolve(node).await.unwrap()]
        }
        #[cfg(feature = "bitshares7")]
        "credit_offer_update" => one(CreditOfferUpdate {
            owner_account: account(ALICE),
            offer_id: CreditOfferId("1.21.3".to_string()),
            delta_amount: Some(asset(-100, CORE)),
            fee_rate: Some(400),
            max_duration_seconds: Some(3600),
            min_deal_amount: Some(5),
            enabled: Some(false),
            auto_disable_time: Some("2026-07-01T00:00:00".to_string()),
            acceptable_collateral: Some(vec![(
                AssetId(USD.to_string()),
                price_of(1, USD, 31, CORE),
            )]),
            acceptable_borrowers: Some(vec![(account(BOB), 900)]),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "credit_offer_delete" => one(CreditOfferDelete {
            owner_account: account(ALICE),
            offer_id: CreditOfferId("1.21.3".to_string()),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "credit_offer_accept" => one(CreditOfferAccept {
            borrower: account(BOB),
            offer_id: CreditOfferId("1.21.3".to_string()),
            borrow_amount: asset(1_000, CORE),
            collateral: asset(50, USD),
            max_fee_rate: 600,
            min_duration_seconds: 3600,
            auto_repay: Some(1),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "credit_deal_repay" => one(CreditDealRepay {
            account: account(BOB),
            deal_id: CreditDealId("1.22.7".to_string()),
            repay_amount: asset(1_000, CORE),
            credit_fee: asset(12, CORE),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "credit_deal_update" => one(CreditDealUpdate {
            account: account(BOB),
            deal_id: CreditDealId("1.22.7".to_string()),
            auto_repay: 2,
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "samet_fund_create" => one(SametFundCreate {
            owner_account: account(ALICE),
            asset_type: AssetId(CORE.to_string()),
            balance: 10_000,
            fee_rate: 300,
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "samet_fund_update" => one(SametFundUpdate {
            owner_account: account(ALICE),
            fund_id: SametFundId("1.20.2".to_string()),
            delta_amount: Some(asset(500, CORE)),
            new_fee_rate: Some(350),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "samet_fund_delete" => one(SametFundDelete {
            owner_account: account(ALICE),
            fund_id: SametFundId("1.20.2".to_string()),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "samet_fund_borrow" => one(SametFundBorrow {
            borrower: account(BOB),
            fund_id: SametFundId("1.20.2".to_string()),
            borrow_amount: asset(700, CORE),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "samet_fund_repay" => one(SametFundRepay {
            account: account(BOB),
            fund_id: SametFundId("1.20.2".to_string()),
            repay_amount: asset(700, CORE),
            fund_fee: asset(3, CORE),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "liquidity_pool_create" => one(LiquidityPoolCreate {
            account: account(ALICE),
            asset_a: AssetId(CORE.to_string()),
            asset_b: AssetId(USD.to_string()),
            share_asset: AssetId("1.3.2".to_string()),
            taker_fee_percent: 30,
            withdrawal_fee_percent: 10,
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "liquidity_pool_delete" => one(LiquidityPoolDelete {
            account: account(ALICE),
            pool: LiquidityPoolId("1.19.1".to_string()),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "liquidity_pool_deposit" => one(LiquidityPoolDeposit {
            account: account(ALICE),
            pool: LiquidityPoolId("1.19.1".to_string()),
            amount_a: asset(100, CORE),
            amount_b: asset(4, USD),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "liquidity_pool_withdraw" => one(LiquidityPoolWithdraw {
            account: account(ALICE),
            pool: LiquidityPoolId("1.19.1".to_string()),
            share_amount: asset(55, "1.3.2"),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "liquidity_pool_exchange" => one(LiquidityPoolExchange {
            account: account(ALICE),
            pool: LiquidityPoolId("1.19.1".to_string()),
            amount_to_sell: asset(100, CORE),
            min_to_receive: asset(3, USD),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "liquidity_pool_update" => one(LiquidityPoolUpdate {
            account: account(ALICE),
            pool: LiquidityPoolId("1.19.1".to_string()),
            taker_fee_percent: Some(40),
            withdrawal_fee_percent: Some(20),
        }
        .operation()),
        "withdraw_permission_create_default_start" => {
            let permission = WithdrawPermissionCreate {
                withdraw_from: account(ALICE),
                authorized_account: account(BOB),
                withdrawal_limit: asset(100, CORE),
                withdrawal_period_sec: 3600,
                periods_until_expiration: 12,
                period_start_time: None,
            };
            vec![permission.resolve(node).await.unwrap()]
        }
        "withdraw_permission_create_given_start" => {
            let permission = WithdrawPermissionCreate {
                withdraw_from: account(ALICE),
                authorized_account: account(BOB),
                withdrawal_limit: asset(100, CORE),
                withdrawal_period_sec: 24 * 60 * 60,
                periods_until_expiration: 12,
                period_start_time: Some("2026-06-01T00:00:00".to_string()),
            };
            vec![permission.resolve(node).await.unwrap()]
        }
        "withdraw_permission_update_default_start" => {
            let permission = WithdrawPermissionUpdate {
                withdraw_from: account(ALICE),
                authorized_account: account(BOB),
                permission: WithdrawPermissionId("1.12.3".to_string()),
                withdrawal_limit: asset(150, CORE),
                withdrawal_period_sec: 7200,
                periods_until_expiration: 6,
                period_start_time: None,
            };
            vec![permission.resolve(node).await.unwrap()]
        }
        "withdraw_permission_claim" => one(WithdrawPermissionClaim {
            permission: WithdrawPermissionId("1.12.3".to_string()),
            withdraw_from: account(ALICE),
            withdraw_to: account(BOB),
            amount_to_withdraw: asset(100, CORE),
            memo: None,
        }
        .operation()),
        "withdraw_permission_delete" => one(WithdrawPermissionDelete {
            withdraw_from: account(ALICE),
            authorized_account: account(BOB),
            permission: WithdrawPermissionId("1.12.3".to_string()),
        }
        .operation()),
        "vesting_balance_create_linear_default_start" => {
            let vesting = VestingBalanceCreate {
                creator: account(ALICE),
                owner: account(BOB),
                amount: asset(1_000, CORE),
                policy: VestingPolicy::Linear {
                    begin_timestamp: None,
                    cliff_seconds: 3600,
                    duration_seconds: 86400,
                },
            };
            vec![vesting.resolve(node).await.unwrap()]
        }
        "vesting_balance_create_cdd_given_start" => {
            let vesting = VestingBalanceCreate {
                creator: account(ALICE),
                owner: account(BOB),
                amount: asset(1_000, CORE),
                policy: VestingPolicy::Cdd {
                    start_claim: Some("2026-06-01T00:00:00".to_string()),
                    vesting_seconds: 86400,
                },
            };
            vec![vesting.resolve(node).await.unwrap()]
        }
        "vesting_balance_create_instant" => {
            let vesting = VestingBalanceCreate {
                creator: account(ALICE),
                owner: account(BOB),
                amount: asset(1_000, CORE),
                policy: VestingPolicy::Instant,
            };
            vec![vesting.resolve(node).await.unwrap()]
        }
        "vesting_balance_withdraw" => one(VestingBalanceWithdraw {
            vesting_balance: VestingBalanceId("1.13.9".to_string()),
            owner: account(BOB),
            amount: asset(250, CORE),
        }
        .operation()),
        "ticket_create" => one(TicketCreate {
            account: account(ALICE),
            target_type: 2,
            amount: asset(5_000, CORE),
        }
        .operation()),
        "ticket_update" => one(TicketUpdate {
            ticket: TicketId("1.18.4".to_string()),
            account: account(ALICE),
            target_type: 3,
            amount_for_new_target: Some(asset(1_000, CORE)),
        }
        .operation()),
        "ticket_update_whole" => one(TicketUpdate {
            ticket: TicketId("1.18.4".to_string()),
            account: account(ALICE),
            target_type: 0,
            amount_for_new_target: None,
        }
        .operation()),
        "proposal_create" => {
            let proposal = ProposalCreate {
                fee_paying_account: account(ALICE),
                proposed: vec![transfer_of_100(), cancel_of_order_42()],
                companions: vec![transfer_of_100()],
                expiration: Duration::from_secs(7200),
                review_period: Some(Duration::from_secs(600)),
            };
            proposal.resolve(node).await.unwrap()
        }
        "proposal_update" => {
            let update = ProposalUpdate {
                fee_paying_account: account(ALICE),
                proposal: ProposalId("1.10.5".to_string()),
                active_approvals_to_add: vec!["bob".to_string()],
                active_approvals_to_remove: vec![ALICE.to_string()],
                owner_approvals_to_add: vec![BOB.to_string()],
                owner_approvals_to_remove: vec!["alice".to_string()],
                key_approvals_to_add: vec![public_key()],
                key_approvals_to_remove: vec![other_public_key()],
            };
            vec![update.resolve(node).await.unwrap()]
        }
        "proposal_delete" => one(ProposalDelete {
            fee_paying_account: account(ALICE),
            proposal: ProposalId("1.10.5".to_string()),
            using_owner_authority: true,
        }
        .operation()),
        "committee_member_create" => one(CommitteeMemberCreate {
            account: account(ALICE),
            url: "https://alice.example".to_string(),
        }
        .operation()),
        "committee_member_update" => one(CommitteeMemberUpdate {
            committee_member: CommitteeMemberId("1.5.3".to_string()),
            account: account(ALICE),
            new_url: Some("https://alice.example/new".to_string()),
        }
        .operation()),
        "witness_create" => one(WitnessCreate {
            account: account(ALICE),
            block_signing_key: public_key(),
            url: "https://witness.example".to_string(),
        }
        .operation()),
        "witness_update" => one(WitnessUpdate {
            witness: WitnessId("1.6.8".to_string()),
            account: account(ALICE),
            new_url: Some("https://witness.example/new".to_string()),
            new_signing_key: Some(other_public_key()),
        }
        .operation()),
        "worker_create_vesting" => one(WorkerCreate {
            owner: account(ALICE),
            name: "a worker".to_string(),
            daily_pay: 1_000,
            work_begin_date: "2026-06-01T00:00:00".to_string(),
            work_end_date: "2026-12-01T00:00:00".to_string(),
            url: "https://worker.example".to_string(),
            initializer: WorkerInitializer::VestingBalanceWorkerInitializer(Box::new(
                VestingBalanceWorkerInitializer {
                    pay_vesting_period_days: 30,
                },
            )),
        }
        .operation()),
        "worker_create_burn" => one(WorkerCreate {
            owner: account(ALICE),
            name: "a burner".to_string(),
            daily_pay: 10,
            work_begin_date: "2026-06-01T00:00:00".to_string(),
            work_end_date: "2026-07-01T00:00:00".to_string(),
            url: String::new(),
            initializer: WorkerInitializer::BurnWorkerInitializer(Box::new(
                BurnWorkerInitializer {},
            )),
        }
        .operation()),
        "custom" => one(Custom {
            payer: account(ALICE),
            required_auths: vec![account(BOB)],
            id: 7,
            data: b"payload".to_vec(),
        }
        .operation()),
        "custom_authority_create_default_period" => {
            let authority = CustomAuthorityCreate {
                account: account(ALICE),
                operation_type: 0,
                enabled: true,
                valid_period: None,
                auth: single_key(public_key()),
                restrictions: vec![],
            };
            vec![authority.resolve(node).await.unwrap()]
        }
        "custom_authority_create_given_period" => {
            let authority = CustomAuthorityCreate {
                account: account(ALICE),
                operation_type: 0,
                enabled: true,
                valid_period: Some((
                    "2026-06-01T00:00:00".to_string(),
                    "2026-06-02T00:00:00".to_string(),
                )),
                auth: authority_of_bob(),
                restrictions: vec![],
            };
            vec![authority.resolve(node).await.unwrap()]
        }
        "custom_authority_update" => one(CustomAuthorityUpdate {
            account: account(ALICE),
            authority: CustomAuthorityId("1.17.2".to_string()),
            new_enabled: Some(false),
            new_valid_from: Some("2026-06-01T00:00:00".to_string()),
            new_valid_to: Some("2026-06-03T00:00:00".to_string()),
            new_auth: Some(single_key(other_public_key())),
            restrictions_to_remove: vec![1],
            restrictions_to_add: vec![],
        }
        .operation()),
        "custom_authority_delete" => one(CustomAuthorityDelete {
            account: account(ALICE),
            authority: CustomAuthorityId("1.17.2".to_string()),
        }
        .operation()),
        "assert" => one(Assert {
            fee_paying_account: account(ALICE),
            predicates: vec![
                Predicate::AccountNameEqLitPredicate(Box::new(AccountNameEqLitPredicate {
                    account_id: account(BOB),
                    name: "bob".to_string(),
                })),
                Predicate::AssetSymbolEqLitPredicate(Box::new(AssetSymbolEqLitPredicate {
                    asset_id: AssetId(USD.to_string()),
                    symbol: "USD".to_string(),
                })),
                Predicate::BlockIdPredicate(Box::new(BlockIdPredicate { id: vec![1u8; 20] })),
            ],
            required_auths: vec![account(BOB)],
        }
        .operation()),
        "balance_claim" => one(BalanceClaim {
            deposit_to: account(ALICE),
            balance: BalanceId("1.15.0".to_string()),
            owner_key: public_key(),
            total_claimed: asset(4_000, CORE),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "bid_collateral" => one(BidCollateral {
            bidder: account(ALICE),
            additional_collateral: asset(1_000, CORE),
            debt_covered: asset(10, USD),
        }
        .operation()),
        "committee_member_update_global_parameters" => one(CommitteeMemberUpdateGlobalParameters {
            new_parameters: serde_json::from_value(chain_parameters_json()).unwrap(),
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "transfer_to_blind" => one(TransferToBlind {
            from: account(ALICE),
            amount: asset(1_000, CORE),
            blinding_factor: vec![5u8; 32],
            outputs: vec![BlindOutput {
                commitment: vec![2u8; 33],
                range_proof: vec![9u8; 40],
                owner: single_key(public_key()),
                stealth_memo: None,
            }],
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "blind_transfer" => one(BlindTransfer {
            inputs: vec![BlindInput {
                commitment: vec![2u8; 33],
                owner: single_key(public_key()),
            }],
            outputs: vec![BlindOutput {
                commitment: vec![2u8; 33],
                range_proof: vec![9u8; 40],
                owner: single_key(other_public_key()),
                stealth_memo: None,
            }],
        }
        .operation()),
        #[cfg(feature = "bitshares7")]
        "transfer_from_blind" => one(TransferFromBlind {
            to: account(BOB),
            amount: asset(900, CORE),
            blinding_factor: vec![5u8; 32],
            inputs: vec![BlindInput {
                commitment: vec![2u8; 33],
                owner: single_key(public_key()),
            }],
        }
        .operation()),
        other => panic!("no pure case {other}"),
    }
}

fn operations_from_json(value: &Value) -> Vec<Operation> {
    serde_json::from_value(value.clone()).unwrap()
}

#[tokio::test]
async fn pure_steps_give_the_operations_the_session_path_built() {
    let goldens = read_goldens();

    for name in case_names() {
        let golden = &goldens[name];
        let golden_priced = golden["priced"].as_array().unwrap();
        let (golden_built, golden_reads) = golden_priced.split_last().unwrap();

        let mut node = FakeNode::default();
        let built = run_pure_case(&mut node, name).await;

        assert_eq!(built, operations_from_json(golden_built), "case {name}");
        let golden_reads: Vec<Vec<Operation>> =
            golden_reads.iter().map(operations_from_json).collect();
        assert_eq!(node.priced, golden_reads, "pricing reads of case {name}");
    }
}
