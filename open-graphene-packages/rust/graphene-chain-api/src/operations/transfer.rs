//! The transfer: from a person's words (account names, an asset symbol, a decimal amount) to a
//! transfer operation, and the session's prepare and sign around it.
//!
//! [`Transfer::resolve`] is the pure step: it reads the two accounts and the assets through
//! [`NodeReads`] and gives a [`ResolvedTransfer`]. A memo is sealed by the caller's vault after
//! that, for the recipient's memo key the resolved transfer carries, and attached with
//! [`ResolvedTransfer::with_memo`]; the library seals nothing. `TransferRequest` (feature
//! `session`) runs the same step on its session, then prices the transfer, checks `max_fee` and the
//! sender's balance.

#[cfg(feature = "session")]
use std::time::Duration;

#[cfg(feature = "signing")]
use bindings::generated::fc::{decode_public_key, verify_compact_signature_public_key};
#[cfg(feature = "signing")]
use bindings::generated::ids::PUBLIC_KEY_PREFIX;
use bindings::generated::ids::{AccountId, AssetId};
use bindings::generated::operations::TransferOperation;
use bindings::generated::static_variants::Operation;
use bindings::generated::types::{Asset, MemoData};
#[cfg(feature = "session")]
use bindings::generated::types::{SignedTransaction, Transaction};
#[cfg(all(test, feature = "session"))]
use open_graphene_core::TransactionHeader;
use open_graphene_core::decimal_to_raw_amount;
#[cfg(feature = "session")]
use open_graphene_core::{AssetAmount, AssetIdRef, BalanceCheck, ensure_sufficient_balance};
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;
#[cfg(feature = "session")]
use serde_json::{Value, json};

use crate::ChainApiError;
#[cfg(feature = "session")]
use crate::DatabaseApi;

use super::reads::{BuildError, NodeReads, read_account, read_asset};
#[cfg(feature = "session")]
use super::transaction::{transaction_from_header, transaction_header};

#[cfg(feature = "session")]
const DEFAULT_EXPIRATION: Duration = Duration::from_secs(60);
const DEFAULT_FEE_ASSET_ID: &str = "1.3.0";

/// How much a transfer moves, in the asset named by its symbol or id (`1.3.x`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferAmount {
    /// Raw units of the asset (`12345` of a 5-decimal asset is `0.12345`).
    Raw { amount: i64, asset: String },
    /// A decimal amount such as `"1.25"`; more decimals than the asset has are refused.
    Decimal { amount: String, asset: String },
}

/// `transfer`, in a person's words: `amount` from `from` to `to`, each account by name or id.
///
/// `fee_asset` is the asset the fee will be paid in (the core asset when unset); the fee itself is
/// priced later, by whoever prices the transaction. `memo` is for a caller that already holds a
/// sealed memo; usually it is attached after [`resolve`](Self::resolve), when the recipient's
/// memo key is known ([`ResolvedTransfer::with_memo`]).
pub struct Transfer {
    pub from: String,
    pub to: String,
    pub amount: TransferAmount,
    pub fee_asset: Option<String>,
    pub memo: Option<MemoData>,
}

impl Transfer {
    /// Read the accounts and the assets and give the resolved transfer.
    ///
    /// Refuses an unknown account or asset, a decimal amount with more decimals than the asset
    /// has, and a memo not sealed from the sender's memo key to the recipient's.
    pub async fn resolve<R: NodeReads>(
        self,
        reads: &mut R,
    ) -> Result<ResolvedTransfer, BuildError<R::Error>> {
        let from_account = read_account(reads, &self.from).await?;
        let to_account = read_account(reads, &self.to).await?;
        let asset = read_asset(reads, self.amount.asset()).await?;
        let fee_asset_ref = self.fee_asset.as_deref().unwrap_or(DEFAULT_FEE_ASSET_ID);
        let fee_asset = read_asset(reads, fee_asset_ref).await?;

        let amount = self.amount.raw_amount(asset.precision)?;

        let resolved = ResolvedTransfer {
            from_id: from_account.id.0,
            to_id: to_account.id.0,
            asset_id: asset.id.0,
            amount,
            asset_precision: asset.precision,
            fee_asset_id: fee_asset.id.0,
            from_memo_key: from_account.options.memo_key,
            to_memo_key: to_account.options.memo_key,
            memo: None,
        };
        match self.memo {
            Some(memo) => Ok(resolved.with_memo(memo)?),
            None => Ok(resolved),
        }
    }
}

/// A transfer whose accounts and assets the node confirmed, before its fee is priced.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedTransfer {
    pub from_id: String,
    pub to_id: String,
    pub asset_id: String,
    /// In raw units of the asset.
    pub amount: i64,
    pub asset_precision: u8,
    pub fee_asset_id: String,
    /// The sender's memo key as the chain has it: a memo is sealed FROM this key.
    pub from_memo_key: String,
    /// The recipient's memo key as the chain has it: a memo is sealed FOR this key.
    pub to_memo_key: String,
    memo: Option<MemoData>,
}

impl ResolvedTransfer {
    /// Attach a memo the caller's vault sealed. The library holds no key, so it checks only that
    /// the memo is sealed from the sender's memo key to the recipient's.
    pub fn with_memo(mut self, memo: MemoData) -> Result<Self, ChainApiError> {
        let sealed_between_the_accounts =
            memo.from == self.from_memo_key && memo.to == self.to_memo_key;
        if !sealed_between_the_accounts {
            return Err(ChainApiError::InvalidTransfer {
                message: "the memo is not sealed from the sender's memo key to the recipient's"
                    .to_string(),
            });
        }

        self.memo = Some(memo);
        Ok(self)
    }

    pub fn memo(&self) -> Option<&MemoData> {
        self.memo.as_ref()
    }

    /// The transfer operation, its fee left at zero in the fee asset. Price it after the memo is
    /// attached: the fee depends on the memo's size.
    pub fn operation(&self) -> Operation {
        Operation::transfer(TransferOperation {
            fee: Asset::new(0, AssetId(self.fee_asset_id.clone())),
            from: AccountId(self.from_id.clone()),
            to: AccountId(self.to_id.clone()),
            amount: Asset::new(self.amount, AssetId(self.asset_id.clone())),
            memo: self.memo.clone(),
            extensions: vec![],
        })
    }
}

#[cfg(feature = "session")]
pub struct TransferRequest<'session> {
    session: &'session mut GrapheneSession,
    from: Option<String>,
    to: Option<String>,
    amount: Option<TransferAmount>,
    fee_asset: Option<String>,
    max_fee: Option<i64>,
    expiration: Duration,
    memo: Option<MemoData>,
}

#[cfg(feature = "session")]
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedTransfer {
    transaction: Transaction,
    chain_id: String,
    from_id: String,
    to_id: String,
    asset_id: String,
    amount: i64,
    fee: Asset,
    balance_before: i64,
    balance_after: i64,
    asset_precision: u8,
    head_block_number: u64,
}

#[cfg(feature = "session")]
#[derive(Clone, Debug, PartialEq)]
pub struct SignedTransfer {
    signed_transaction: SignedTransaction,
    from_id: String,
    to_id: String,
    asset_id: String,
    amount: i64,
    fee: Asset,
    balance_before: i64,
    balance_after: i64,
    asset_precision: u8,
    head_block_number: u64,
}

#[cfg(feature = "session")]
impl<'session> TransferRequest<'session> {
    pub(super) fn new(session: &'session mut GrapheneSession) -> Self {
        Self {
            session,
            from: None,
            to: None,
            amount: None,
            fee_asset: None,
            max_fee: None,
            expiration: DEFAULT_EXPIRATION,
            memo: None,
        }
    }

    pub fn from(mut self, account_name_or_id: impl Into<String>) -> Self {
        self.from = Some(account_name_or_id.into());
        self
    }

    pub fn to(mut self, account_name_or_id: impl Into<String>) -> Self {
        self.to = Some(account_name_or_id.into());
        self
    }

    pub fn amount_raw(mut self, amount: i64, asset_symbol_or_id: impl Into<String>) -> Self {
        self.amount = Some(TransferAmount::Raw {
            amount,
            asset: asset_symbol_or_id.into(),
        });
        self
    }

    pub fn amount_decimal(
        mut self,
        amount: impl Into<String>,
        asset_symbol_or_id: impl Into<String>,
    ) -> Self {
        self.amount = Some(TransferAmount::Decimal {
            amount: amount.into(),
            asset: asset_symbol_or_id.into(),
        });
        self
    }

    pub fn fee_asset(mut self, asset_symbol_or_id: impl Into<String>) -> Self {
        self.fee_asset = Some(asset_symbol_or_id.into());
        self
    }

    pub fn max_fee_raw(mut self, amount: i64) -> Self {
        self.max_fee = Some(amount);
        self
    }

    pub fn expiration(mut self, expiration: Duration) -> Self {
        self.expiration = expiration;
        self
    }

    /// A memo already sealed from the sender's memo key for the recipient's; `prepare()` refuses
    /// one sealed between other keys.
    pub fn memo(mut self, memo: MemoData) -> Self {
        self.memo = Some(memo);
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransfer, ChainApiError> {
        let from = self
            .from
            .ok_or(ChainApiError::MissingTransferField { field: "from" })?;
        let to = self
            .to
            .ok_or(ChainApiError::MissingTransferField { field: "to" })?;
        let amount = self
            .amount
            .ok_or(ChainApiError::MissingTransferField { field: "amount" })?;
        let max_fee = self
            .max_fee
            .ok_or(ChainApiError::MissingTransferField { field: "max_fee" })?;

        let transfer = Transfer {
            from,
            to,
            amount,
            fee_asset: self.fee_asset,
            memo: self.memo,
        };
        let mut database = DatabaseApi {
            session: self.session,
        };
        let resolved = transfer.resolve(&mut database).await?;

        let properties = database.get_dynamic_global_properties().await?;
        let header = transaction_header(&properties, self.expiration)?;
        let head_block_number = u64::from(properties.head_block_number);
        let mut transaction = transaction_from_header(header, vec![resolved.operation()]);

        let required_fee =
            required_transfer_fee(database.session, &transaction, &resolved.fee_asset_id).await?;
        if required_fee.amount > max_fee {
            return Err(ChainApiError::TransferFeeTooHigh {
                required: required_fee.amount,
                max: max_fee,
            });
        }
        set_transfer_fee(&mut transaction, required_fee.clone())?;

        let balances = database
            .get_account_balances_by_id(&resolved.from_id, vec![resolved.asset_id.clone()])
            .await?;
        let balance_before = balances.first().map(|balance| balance.amount).unwrap_or(0);
        let amount_raw = resolved.amount;
        let balance_after = if resolved.asset_id == required_fee.asset_id.0 {
            balance_before - amount_raw - required_fee.amount
        } else {
            balance_before - amount_raw
        };
        ensure_sufficient_balance(&BalanceCheck {
            balance: AssetAmount::new(balance_before, AssetIdRef::parse(&resolved.asset_id)?),
            transfer_amount: AssetAmount::new(amount_raw, AssetIdRef::parse(&resolved.asset_id)?),
            fee: AssetAmount::new(
                required_fee.amount,
                AssetIdRef::parse(&required_fee.asset_id.0)?,
            ),
        })?;

        Ok(PreparedTransfer {
            transaction,
            chain_id: database.session.chain_id().to_string(),
            from_id: resolved.from_id,
            to_id: resolved.to_id,
            asset_id: resolved.asset_id,
            amount: amount_raw,
            fee: required_fee,
            balance_before,
            balance_after,
            asset_precision: resolved.asset_precision,
            head_block_number,
        })
    }
}

impl TransferAmount {
    fn asset(&self) -> &str {
        match self {
            Self::Raw { asset, .. } | Self::Decimal { asset, .. } => asset,
        }
    }

    fn raw_amount(&self, precision: u8) -> Result<i64, ChainApiError> {
        match self {
            Self::Raw { amount, .. } => Ok(*amount),
            Self::Decimal { amount, .. } => Ok(decimal_to_raw_amount(amount, precision)?),
        }
    }
}

#[cfg(feature = "session")]
impl PreparedTransfer {
    pub fn transaction(&self) -> &Transaction {
        &self.transaction
    }

    /// The network the signature is for: the chain id the node reported.
    pub fn chain_id(&self) -> &str {
        &self.chain_id
    }

    pub fn from_id(&self) -> &str {
        &self.from_id
    }

    pub fn to_id(&self) -> &str {
        &self.to_id
    }

    pub fn asset_id(&self) -> &str {
        &self.asset_id
    }

    pub fn amount(&self) -> i64 {
        self.amount
    }

    pub fn fee(&self) -> &Asset {
        &self.fee
    }

    pub fn balance_before(&self) -> i64 {
        self.balance_before
    }

    pub fn balance_after(&self) -> i64 {
        self.balance_after
    }

    pub fn asset_precision(&self) -> u8 {
        self.asset_precision
    }

    pub fn head_block_number(&self) -> u64 {
        self.head_block_number
    }

    #[cfg(feature = "signing")]
    pub fn sign_with_wif(
        self,
        wif: &str,
        expected_public_key: &str,
    ) -> Result<SignedTransfer, ChainApiError> {
        let signed_transaction = sign_transfer_transaction_checked(
            &self.transaction,
            &self.chain_id,
            wif,
            expected_public_key,
        )?;

        Ok(SignedTransfer {
            signed_transaction,
            from_id: self.from_id,
            to_id: self.to_id,
            asset_id: self.asset_id,
            amount: self.amount,
            fee: self.fee,
            balance_before: self.balance_before,
            balance_after: self.balance_after,
            asset_precision: self.asset_precision,
            head_block_number: self.head_block_number,
        })
    }
}

#[cfg(feature = "session")]
impl SignedTransfer {
    pub fn signed_transaction(&self) -> &SignedTransaction {
        &self.signed_transaction
    }

    pub fn transaction_json(&self) -> Result<Value, ChainApiError> {
        signed_transfer_json(&self.signed_transaction)
    }

    pub fn from_id(&self) -> &str {
        &self.from_id
    }

    pub fn to_id(&self) -> &str {
        &self.to_id
    }

    pub fn asset_id(&self) -> &str {
        &self.asset_id
    }

    pub fn amount(&self) -> i64 {
        self.amount
    }

    pub fn fee(&self) -> &Asset {
        &self.fee
    }

    pub fn balance_before(&self) -> i64 {
        self.balance_before
    }

    pub fn balance_after(&self) -> i64 {
        self.balance_after
    }

    pub fn asset_precision(&self) -> u8 {
        self.asset_precision
    }

    pub fn head_block_number(&self) -> u64 {
        self.head_block_number
    }
}

/// The transaction of one transfer under `header`, as the tests build it.
#[cfg(all(test, feature = "session"))]
fn build_transfer_transaction(
    header: TransactionHeader,
    from_id: impl Into<String>,
    to_id: impl Into<String>,
    amount: i64,
    asset_id: impl Into<String>,
    fee_amount: i64,
    fee_asset_id: impl Into<String>,
) -> Transaction {
    let operation = TransferOperation {
        fee: Asset::new(fee_amount, AssetId(fee_asset_id.into())),
        from: AccountId(from_id.into()),
        to: AccountId(to_id.into()),
        amount: Asset::new(amount, AssetId(asset_id.into())),
        memo: None,
        extensions: vec![],
    };

    Transaction {
        ref_block_num: header.ref_block_num,
        ref_block_prefix: header.ref_block_prefix,
        expiration: header.expiration,
        operations: vec![Operation::transfer(operation)],
        extensions: vec![],
    }
}

#[cfg(feature = "session")]
async fn required_transfer_fee(
    session: &mut GrapheneSession,
    transaction: &Transaction,
    fee_asset_id: &str,
) -> Result<Asset, ChainApiError> {
    let operation_json = transaction
        .operations
        .first()
        .ok_or(ChainApiError::InvalidTransfer {
            message: "transaction contains no operations".to_string(),
        })
        .and_then(transfer_operation_json)?;
    let value = session
        .database_call("get_required_fees", json!([[operation_json], fee_asset_id]))
        .await?;
    let fees = value
        .as_array()
        .ok_or_else(|| ChainApiError::UnexpectedResponse {
            method: "get_required_fees",
            message: "expected fee array".to_string(),
        })?;
    let fee = fees
        .first()
        .cloned()
        .ok_or_else(|| ChainApiError::UnexpectedResponse {
            method: "get_required_fees",
            message: "missing transfer fee".to_string(),
        })?;

    serde_json::from_value(fee).map_err(|error| ChainApiError::UnexpectedResponse {
        method: "get_required_fees",
        message: error.to_string(),
    })
}

#[cfg(feature = "session")]
fn set_transfer_fee(transaction: &mut Transaction, fee: Asset) -> Result<(), ChainApiError> {
    let operation = transaction
        .operations
        .first_mut()
        .ok_or(ChainApiError::InvalidTransfer {
            message: "transaction contains no operations".to_string(),
        })?;
    let Operation::TransferOperation(operation) = operation else {
        return Err(ChainApiError::InvalidTransfer {
            message: "first operation is not a transfer".to_string(),
        });
    };
    operation.fee = fee;
    Ok(())
}

#[cfg(feature = "signing")]
fn sign_transfer_transaction_checked(
    transaction: &Transaction,
    chain_id: &str,
    wif: &str,
    expected_public_key: &str,
) -> Result<SignedTransaction, ChainApiError> {
    let signed_transaction = transaction
        .signed_with_wif_for_chain(wif, chain_id)
        .map_err(|_| ChainApiError::InvalidTransfer {
            message: "failed to sign transfer transaction".to_string(),
        })?;
    let signature =
        signed_transaction
            .signatures
            .first()
            .ok_or_else(|| ChainApiError::InvalidTransfer {
                message: "signed transfer transaction has no signature".to_string(),
            })?;
    if !crate::is_accepted_signature(&signature.0) {
        return Err(ChainApiError::InvalidTransfer {
            message: "signature is not canonical for this chain".to_string(),
        });
    }

    let digest = transaction
        .signature_digest_bytes_for_chain(chain_id)
        .map_err(|error| ChainApiError::InvalidTransfer {
            message: format!("failed to compute signature digest: {error}"),
        })?;
    let public_key =
        decode_public_key(expected_public_key, Some(PUBLIC_KEY_PREFIX)).map_err(|_| {
            ChainApiError::InvalidTransfer {
                message: "invalid expected public key".to_string(),
            }
        })?;
    let matches_public_key = verify_compact_signature_public_key(digest, &signature.0, public_key)
        .map_err(|error| ChainApiError::InvalidTransfer {
            message: format!("failed to verify signature public key: {error}"),
        })?;
    if !matches_public_key {
        return Err(ChainApiError::InvalidTransfer {
            message: "signature public key verification failed".to_string(),
        });
    }

    Ok(signed_transaction)
}

#[cfg(feature = "session")]
fn signed_transfer_json(signed_transaction: &SignedTransaction) -> Result<Value, ChainApiError> {
    let operations = signed_transaction
        .operations
        .iter()
        .map(transfer_operation_json)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(json!({
        "ref_block_num": signed_transaction.ref_block_num,
        "ref_block_prefix": signed_transaction.ref_block_prefix,
        "expiration": signed_transaction.expiration,
        "operations": operations,
        "extensions": [],
        "signatures": signed_transaction
            .signatures
            .iter()
            .map(|signature| hex::encode(&signature.0))
            .collect::<Vec<_>>(),
    }))
}

#[cfg(feature = "session")]
fn transfer_operation_json(operation: &Operation) -> Result<Value, ChainApiError> {
    let operation = operation
        .as_transfer()
        .ok_or(ChainApiError::InvalidTransfer {
            message: "operation is not a transfer".to_string(),
        })?;

    // `null` without a memo, as this path has always sent it; a sealed memo as the bindings write it.
    let memo = serde_json::to_value(&operation.memo).map_err(|error| {
        ChainApiError::UnexpectedResponse {
            method: "transfer",
            message: error.to_string(),
        }
    })?;

    Ok(json!([
        0,
        {
            "fee": asset_json(&operation.fee),
            "from": operation.from.0,
            "to": operation.to.0,
            "amount": asset_json(&operation.amount),
            "memo": memo,
            "extensions": []
        }
    ]))
}

#[cfg(feature = "session")]
fn asset_json(asset: &Asset) -> Value {
    json!({
        "amount": asset.amount,
        "asset_id": asset.asset_id.0,
    })
}

#[cfg(all(test, feature = "session"))]
mod tests {
    use super::*;
    use bindings::generated::ids::AssetId;

    const FIXTURE_WIF: &str = "5J4eFhjREJA7hKG6KcvHofHMXyGQZCDpQE463PAaKo9xXY6UDPq";
    // The text after the prefix does not depend on it: the checksum covers the key bytes only.
    fn fixture_public_key() -> String {
        format!(
            "{}7jDPoMwyjVH5obFmqzFNp4Ffp7G2nvC7FKFkrMBpo7Sy4uq5Mj",
            crate::PUBLIC_KEY_PREFIX
        )
    }
    fn wrong_public_key() -> String {
        format!(
            "{}6MRyAjQq8ud7hVNYcfnVPJqcVpscN5So8BhtHuGYqET5GDW5CV",
            crate::PUBLIC_KEY_PREFIX
        )
    }

    #[test]
    fn transfer_operation_json_matches_graphene_wire_shape() {
        let transaction = build_transfer_transaction(
            TransactionHeader {
                ref_block_num: 2,
                ref_block_prefix: 3,
                expiration: "2026-05-25T12:01:00".to_string(),
            },
            "1.2.100",
            "1.2.101",
            100_000,
            "1.3.0",
            0,
            "1.3.0",
        );

        assert_eq!(
            transfer_operation_json(transaction.operations.first().unwrap()).unwrap(),
            json!([0, {
                "fee": {"amount": 0, "asset_id": "1.3.0"},
                "from": "1.2.100",
                "to": "1.2.101",
                "amount": {"amount": 100000, "asset_id": "1.3.0"},
                "memo": null,
                "extensions": []
            }])
        );
    }

    #[test]
    fn set_transfer_fee_updates_transfer_operation() {
        let mut transaction = fixture_transfer_transaction();

        set_transfer_fee(
            &mut transaction,
            Asset::new(42, AssetId("1.3.0".to_string())),
        )
        .unwrap();

        let Operation::TransferOperation(operation) = transaction.operations.first().unwrap()
        else {
            panic!("fixture should contain transfer");
        };
        assert_eq!(operation.fee.amount, 42);
    }

    #[test]
    fn signs_prepared_transfer_when_expected_public_key_matches() {
        let prepared = fixture_prepared_transfer();

        let signed = prepared
            .sign_with_wif(FIXTURE_WIF, &fixture_public_key())
            .expect("fixture key signs transfer");

        assert_eq!(signed.signed_transaction().signatures.len(), 1);
        assert_eq!(signed.from_id(), "1.2.100");
        assert_eq!(signed.to_id(), "1.2.101");
        assert_eq!(signed.amount(), 100_000);
    }

    #[test]
    fn rejects_signature_when_expected_public_key_does_not_match() {
        let err = fixture_prepared_transfer()
            .sign_with_wif(FIXTURE_WIF, &wrong_public_key())
            .expect_err("wrong public key fails verification");

        assert_eq!(
            err.to_string(),
            "invalid transfer: signature public key verification failed"
        );
    }

    #[test]
    fn invalid_wif_error_does_not_echo_secret_like_input() {
        let secret_like_value = "not-a-wif-secret-like-value";
        let err = fixture_prepared_transfer()
            .sign_with_wif(secret_like_value, &fixture_public_key())
            .expect_err("invalid WIF fails");

        assert!(!err.to_string().contains(secret_like_value));
        assert_eq!(
            err.to_string(),
            "invalid transfer: failed to sign transfer transaction"
        );
    }

    #[test]
    fn signed_transfer_json_matches_broadcast_shape() {
        let signed = fixture_prepared_transfer()
            .sign_with_wif(FIXTURE_WIF, &fixture_public_key())
            .expect("fixture key signs transfer");
        let value = signed.transaction_json().unwrap();

        assert_eq!(value["ref_block_num"], json!(2));
        assert_eq!(value["ref_block_prefix"], json!(3));
        assert_eq!(value["expiration"], json!("2026-05-25T12:01:00"));
        assert_eq!(value["operations"][0][0], json!(0));
        assert_eq!(value["operations"][0][1]["from"], json!("1.2.100"));
        assert_eq!(value["operations"][0][1]["to"], json!("1.2.101"));
        assert_eq!(
            value["operations"][0][1]["amount"]["amount"],
            json!(100_000)
        );
        assert_eq!(value["operations"][0][1]["fee"]["amount"], json!(200_000));
        assert_eq!(value["signatures"].as_array().unwrap().len(), 1);
    }

    fn fixture_prepared_transfer() -> PreparedTransfer {
        let mut transaction = fixture_transfer_transaction();
        let fee = Asset::new(200_000, AssetId("1.3.0".to_string()));
        set_transfer_fee(&mut transaction, fee.clone()).unwrap();

        PreparedTransfer {
            transaction,
            chain_id: bindings::generated::ids::CHAIN_ID_HEX.to_string(),
            from_id: "1.2.100".to_string(),
            to_id: "1.2.101".to_string(),
            asset_id: "1.3.0".to_string(),
            amount: 100_000,
            fee,
            balance_before: 1_000_000,
            balance_after: 700_000,
            asset_precision: 5,
            head_block_number: 123,
        }
    }

    fn fixture_transfer_transaction() -> Transaction {
        build_transfer_transaction(
            TransactionHeader {
                ref_block_num: 2,
                ref_block_prefix: 3,
                expiration: "2026-05-25T12:01:00".to_string(),
            },
            "1.2.100",
            "1.2.101",
            100_000,
            "1.3.0",
            0,
            "1.3.0",
        )
    }
}

/// The transfer's pure step against a fake node: what it reads, what it refuses, the memo.
#[cfg(test)]
mod resolve_tests {
    use super::super::parity::{ALICE, BOB, CORE, FakeNode, NodeUnreachable, USD, public_key};
    use super::*;

    fn transfer(from: &str, to: &str, amount: TransferAmount) -> Transfer {
        Transfer {
            from: from.to_string(),
            to: to.to_string(),
            amount,
            fee_asset: None,
            memo: None,
        }
    }

    fn decimal(amount: &str, asset: &str) -> TransferAmount {
        TransferAmount::Decimal {
            amount: amount.to_string(),
            asset: asset.to_string(),
        }
    }

    /// A memo as a vault seals it between the two fake accounts' memo keys.
    fn memo_between_the_accounts() -> MemoData {
        MemoData {
            from: public_key(),
            to: public_key(),
            nonce: 7,
            message: vec![1, 2, 3],
        }
    }

    #[tokio::test]
    async fn resolves_names_symbols_and_a_decimal_amount() {
        let mut node = FakeNode::default();

        let resolved = transfer("alice", "bob", decimal("1.25", "USD"))
            .resolve(&mut node)
            .await
            .unwrap();

        assert_eq!(resolved.from_id, ALICE);
        assert_eq!(resolved.to_id, BOB);
        assert_eq!(resolved.asset_id, USD);
        assert_eq!(resolved.amount, 12_500);
        assert_eq!(resolved.asset_precision, 4);
        assert_eq!(resolved.fee_asset_id, CORE);
        assert_eq!(resolved.to_memo_key, public_key());
        assert!(node.priced.is_empty(), "resolving prices nothing");
    }

    #[tokio::test]
    async fn refuses_an_unknown_account() {
        let mut node = FakeNode::default();

        let refused = transfer("alice", "nobody", decimal("1", "USD"))
            .resolve(&mut node)
            .await
            .unwrap_err();

        let BuildError::Refused(ChainApiError::AccountNotFound { account }) = refused else {
            panic!("expected an unknown account, got {refused:?}");
        };
        assert_eq!(account, "nobody");
    }

    #[tokio::test]
    async fn refuses_an_unknown_asset() {
        let mut node = FakeNode::default();

        let refused = transfer("alice", "bob", decimal("1", "NOPE"))
            .resolve(&mut node)
            .await
            .unwrap_err();

        let BuildError::Refused(ChainApiError::AssetNotFound { asset }) = refused else {
            panic!("expected an unknown asset, got {refused:?}");
        };
        assert_eq!(asset, "NOPE");
    }

    #[tokio::test]
    async fn refuses_an_amount_with_more_decimals_than_the_asset() {
        let mut node = FakeNode::default();

        let refused = transfer("alice", "bob", decimal("1.23456", "USD"))
            .resolve(&mut node)
            .await
            .unwrap_err();

        assert!(
            matches!(refused, BuildError::Refused(ChainApiError::Amount(_))),
            "expected an amount refusal, got {refused:?}"
        );
    }

    #[tokio::test]
    async fn hands_back_the_callers_read_error_untouched() {
        let mut node = FakeNode {
            unreachable: true,
            ..FakeNode::default()
        };

        let failed = transfer("alice", "bob", decimal("1", "USD"))
            .resolve(&mut node)
            .await
            .unwrap_err();

        assert!(matches!(failed, BuildError::Read(NodeUnreachable)));
    }

    #[tokio::test]
    async fn attaches_a_memo_sealed_between_the_accounts_memo_keys() {
        let mut node = FakeNode::default();
        let resolved = transfer("alice", "bob", decimal("1", "USD"))
            .resolve(&mut node)
            .await
            .unwrap();

        let with_memo = resolved.with_memo(memo_between_the_accounts()).unwrap();

        let Operation::TransferOperation(operation) = with_memo.operation() else {
            panic!("expected a transfer");
        };
        assert_eq!(operation.memo, Some(memo_between_the_accounts()));
    }

    #[tokio::test]
    async fn refuses_a_memo_sealed_for_another_key() {
        let mut node = FakeNode::default();
        let resolved = transfer("alice", "bob", decimal("1", "USD"))
            .resolve(&mut node)
            .await
            .unwrap();
        let memo_for_someone_else = MemoData {
            to: super::super::parity::other_public_key(),
            ..memo_between_the_accounts()
        };

        let refused = resolved.clone().with_memo(memo_for_someone_else.clone());
        assert!(refused.is_err());

        // The same check holds for a memo given before resolving.
        let given_before = Transfer {
            memo: Some(memo_for_someone_else),
            ..transfer("alice", "bob", decimal("1", "USD"))
        };
        assert!(given_before.resolve(&mut node).await.is_err());
    }
}
