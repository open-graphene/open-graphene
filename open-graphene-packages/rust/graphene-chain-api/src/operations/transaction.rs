//! Generic transaction builder: put any supported operation on the wire.
//!
//! Build one or more operations, let the node price them, sign, and hand the JSON to
//! `network_broadcast`. The same flow that `transfer` uses, but for any operation the bindings can
//! serialize. Fee write-back uses the generated `Operation::set_fee`, so every broadcastable
//! operation is supported without per-operation wiring.

//!
//! The pieces from a head block to a signed transaction are pure functions, for a caller who
//! talks to the node itself: [`transaction_header`], [`transaction_from_header`], [`write_fees`],
//! [`ensure_fees_within`], then [`PreparedTransaction`] for the id, the digest and the signatures.
//! [`TransactionBuilder`] (feature `session`) runs them against its own session.

use std::time::Duration;

use bindings::generated::fc::sha256_bytes;
#[cfg(feature = "signing")]
use bindings::generated::fc::{decode_public_key, verify_compact_signature_public_key};
#[cfg(feature = "signing")]
use bindings::generated::ids::PUBLIC_KEY_PREFIX;
use bindings::generated::rpc::database::get_required_fees as rpc_get_required_fees;
use bindings::generated::static_variants::Operation;
use bindings::generated::types::{
    Asset, DynamicGlobalPropertyObject, Signature, SignedTransaction, Transaction,
};
use open_graphene_core::{HeadBlock, TransactionHeader, transaction_header_from_head};
use open_graphene_fc::FcSerialize;
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;
use serde_json::{Value, json};

use crate::ChainApiError;
#[cfg(feature = "session")]
use crate::DatabaseApi;

#[cfg(feature = "session")]
const DEFAULT_EXPIRATION: Duration = Duration::from_secs(60);
#[cfg(feature = "session")]
const DEFAULT_FEE_ASSET_ID: &str = "1.3.0";

/// The reference to a recent block and the expiration of a transaction made now, from the head
/// block the node reported: it expires `expiration` after the head block's time.
pub fn transaction_header(
    properties: &DynamicGlobalPropertyObject,
    expiration: Duration,
) -> Result<TransactionHeader, ChainApiError> {
    let head = HeadBlock {
        number: u64::from(properties.head_block_number),
        id: hex::encode(&properties.head_block_id),
        time: properties.time.clone(),
    };

    Ok(transaction_header_from_head(&head, expiration)?)
}

/// The unsigned transaction of `operations` under `header`.
pub fn transaction_from_header(
    header: TransactionHeader,
    operations: Vec<Operation>,
) -> Transaction {
    Transaction {
        ref_block_num: header.ref_block_num,
        ref_block_prefix: header.ref_block_prefix,
        expiration: header.expiration,
        operations,
        extensions: vec![],
    }
}

/// Write the fees the node asked (`get_required_fees`, one per operation, in order) into the
/// operations. Refuses a list of another length and a virtual operation, which nobody can send.
pub fn write_fees(operations: &mut [Operation], fees: Vec<Asset>) -> Result<(), ChainApiError> {
    if fees.len() != operations.len() {
        return Err(ChainApiError::UnexpectedResponse {
            method: rpc_get_required_fees::METHOD,
            message: format!("{} fees for {} operations", fees.len(), operations.len()),
        });
    }

    for (operation, fee) in operations.iter_mut().zip(fees) {
        set_operation_fee(operation, fee)?;
    }
    Ok(())
}

/// Refuse fees that together cost more than `max_fee` raw units of their asset.
pub fn ensure_fees_within(fees: &[Asset], max_fee: i64) -> Result<(), ChainApiError> {
    let required = fees
        .iter()
        .try_fold(0i64, |sum, fee| sum.checked_add(fee.amount))
        .unwrap_or(i64::MAX);

    if required > max_fee {
        return Err(ChainApiError::FeeTooHigh {
            required,
            max: max_fee,
        });
    }
    Ok(())
}

/// Builder for a signed transaction carrying one or more operations.
#[cfg(feature = "session")]
pub struct TransactionBuilder<'session> {
    session: &'session mut GrapheneSession,
    operations: Vec<Operation>,
    fee_asset: Option<String>,
    expiration: Duration,
    max_fee: Option<i64>,
}

#[cfg(feature = "session")]
impl<'session> TransactionBuilder<'session> {
    pub(super) fn new(session: &'session mut GrapheneSession) -> Self {
        Self {
            session,
            operations: Vec::new(),
            fee_asset: None,
            expiration: DEFAULT_EXPIRATION,
            max_fee: None,
        }
    }

    /// Add an operation to the transaction. Construct it from the binding types, e.g.
    /// `Operation::limit_order_cancel(...)`. Leave its `fee` at zero; the node sets it.
    pub fn add_operation(mut self, operation: Operation) -> Self {
        self.operations.push(operation);
        self
    }

    /// Pay fees in this asset (defaults to the core asset `1.3.0`).
    pub fn fee_asset(mut self, asset_id: impl Into<String>) -> Self {
        self.fee_asset = Some(asset_id.into());
        self
    }

    /// How long the transaction stays valid after the head block (default 60s).
    pub fn expiration(mut self, expiration: Duration) -> Self {
        self.expiration = expiration;
        self
    }

    /// The most all the operations together may cost, in raw units of the fee asset.
    /// [`prepare`](Self::prepare) refuses a transaction the node prices higher.
    pub fn max_fee(mut self, amount: i64) -> Self {
        self.max_fee = Some(amount);
        self
    }

    /// Fetch the head block, ask the node for the fees, write them into the operations, and
    /// return a transaction ready to sign.
    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        if self.operations.is_empty() {
            return Err(ChainApiError::InvalidTransfer {
                message: "transaction has no operations".to_string(),
            });
        }
        let fee_asset_id = self
            .fee_asset
            .unwrap_or_else(|| DEFAULT_FEE_ASSET_ID.to_string());

        let mut database = DatabaseApi {
            session: self.session,
        };
        let properties = database.get_dynamic_global_properties().await?;
        let header = transaction_header(&properties, self.expiration)?;

        let mut operations = self.operations;
        let fees = required_fees(database.session, &operations, &fee_asset_id).await?;
        if fees.len() == operations.len()
            && let Some(max) = self.max_fee
        {
            ensure_fees_within(&fees, max)?;
        }
        write_fees(&mut operations, fees)?;

        Ok(PreparedTransaction {
            transaction: transaction_from_header(header, operations),
            chain_id: database.session.chain_id().to_string(),
            head_block_number: u64::from(properties.head_block_number),
        })
    }
}

/// Price `operation` alone and prepare it: the `prepare()` of every builder of one operation.
#[cfg(feature = "session")]
pub(super) async fn prepare_operation(
    session: &mut GrapheneSession,
    operation: Operation,
) -> Result<PreparedTransaction, ChainApiError> {
    TransactionBuilder::new(session)
        .add_operation(operation)
        .prepare()
        .await
}

/// A transaction's id: the first 20 bytes of sha256 of its serialized form without
/// signatures, as hex. The same transaction has the same id on every network.
pub fn transaction_id(transaction: &Transaction) -> Result<String, ChainApiError> {
    let bytes = transaction
        .to_fc_bytes()
        .map_err(|error| ChainApiError::InvalidTransfer {
            message: format!("failed to serialize transaction: {error}"),
        })?;
    Ok(hex::encode(&sha256_bytes(&bytes)[..20]))
}

fn unsigned(signed: &SignedTransaction) -> Transaction {
    Transaction {
        ref_block_num: signed.ref_block_num,
        ref_block_prefix: signed.ref_block_prefix,
        expiration: signed.expiration.clone(),
        operations: signed.operations.clone(),
        extensions: signed.extensions.clone(),
    }
}

/// A priced transaction waiting for a signature, for the network it was prepared on.
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedTransaction {
    transaction: Transaction,
    chain_id: String,
    head_block_number: u64,
}

impl PreparedTransaction {
    /// A transaction prepared earlier (e.g. kept in a journal), for the network `chain_id`, at
    /// head block `head_block_number`.
    pub fn new(
        transaction: Transaction,
        chain_id: impl Into<String>,
        head_block_number: u64,
    ) -> Self {
        Self {
            transaction,
            chain_id: chain_id.into(),
            head_block_number,
        }
    }

    /// The head block when the transaction was prepared: it cannot be in an earlier block, so
    /// a search for it starts after this one.
    pub fn head_block_number(&self) -> u64 {
        self.head_block_number
    }

    pub fn id(&self) -> Result<String, ChainApiError> {
        transaction_id(&self.transaction)
    }

    pub fn transaction(&self) -> &Transaction {
        &self.transaction
    }

    /// The network the signatures are for: the chain id the node reported.
    pub fn chain_id(&self) -> &str {
        &self.chain_id
    }

    /// What a signer signs: sha256 of the chain id and the serialized transaction.
    pub fn digest(&self) -> Result<[u8; 32], ChainApiError> {
        self.transaction
            .signature_digest_bytes_for_chain(&self.chain_id)
            .map_err(|error| ChainApiError::InvalidTransfer {
                message: format!("failed to compute signature digest: {error}"),
            })
    }

    /// The transaction with signatures made elsewhere (a vault, a hardware key), over
    /// [`digest`](Self::digest). Each must be a signature this chain's nodes accept.
    pub fn with_signatures(
        self,
        signatures: Vec<[u8; 65]>,
    ) -> Result<SignedTransactionEnvelope, ChainApiError> {
        if signatures.is_empty() {
            return Err(ChainApiError::InvalidTransfer {
                message: "no signatures given".to_string(),
            });
        }
        if signatures
            .iter()
            .any(|signature| !crate::is_accepted_signature(signature))
        {
            return Err(ChainApiError::InvalidTransfer {
                message: "signature is not canonical for this chain".to_string(),
            });
        }
        Ok(SignedTransactionEnvelope {
            signed: self.transaction.with_signatures(
                signatures
                    .into_iter()
                    .map(|signature| Signature(signature.to_vec()))
                    .collect(),
            ),
            head_block_number: self.head_block_number,
        })
    }

    /// Sign with a WIF private key, checking the signature really belongs to `expected_public_key`.
    #[cfg(feature = "signing")]
    pub fn sign_with_wif(
        self,
        wif: &str,
        expected_public_key: &str,
    ) -> Result<SignedTransactionEnvelope, ChainApiError> {
        let signed = sign_checked(&self.transaction, &self.chain_id, wif, expected_public_key)?;
        Ok(SignedTransactionEnvelope {
            signed,
            head_block_number: self.head_block_number,
        })
    }

    /// Sign with several keys at once, as `(wif, expected_public_key)` pairs.
    ///
    /// Some operations need more than one signature because they name more than one party: a
    /// balance claim is authorized by the key that owns the balance but paid for by an account,
    /// and a content card can be authored by one key and paid for by another. Each signature is
    /// checked against its expected key, exactly as the single-key path does.
    ///
    /// Order does not matter to the chain, but note it rejects a signature it did not need
    /// (`tx_irrelevant_sig`), so pass only the keys the operation actually requires.
    #[cfg(feature = "signing")]
    pub fn sign_with_wifs<I, S>(self, keys: I) -> Result<SignedTransactionEnvelope, ChainApiError>
    where
        I: IntoIterator<Item = (S, S)>,
        S: AsRef<str>,
    {
        // The same key may legitimately appear twice - a balance claim where the account paying
        // the fee also owns the balance, say - but the chain rejects a repeated signature
        // outright (tx_duplicate_sig), so sign once per distinct key.
        let mut seen = Vec::new();
        let mut signatures = Vec::new();
        for (wif, expected_public_key) in keys {
            let public_key = expected_public_key.as_ref().to_string();
            if seen.contains(&public_key) {
                continue;
            }
            let signed =
                sign_checked(&self.transaction, &self.chain_id, wif.as_ref(), &public_key)?;
            signatures.extend(signed.signatures);
            seen.push(public_key);
        }
        if signatures.is_empty() {
            return Err(ChainApiError::InvalidTransfer {
                message: "no signing keys given".to_string(),
            });
        }
        Ok(SignedTransactionEnvelope {
            signed: self.transaction.with_signatures(signatures),
            head_block_number: self.head_block_number,
        })
    }
}

/// A signed transaction, ready for `network_broadcast`.
#[derive(Clone, Debug, PartialEq)]
pub struct SignedTransactionEnvelope {
    signed: SignedTransaction,
    head_block_number: u64,
}

impl SignedTransactionEnvelope {
    /// A signed transaction kept earlier (e.g. in a journal as its
    /// [`transaction_json`](Self::transaction_json)), prepared at head block
    /// `head_block_number`.
    pub fn from_signed_transaction(signed: SignedTransaction, head_block_number: u64) -> Self {
        Self {
            signed,
            head_block_number,
        }
    }

    pub fn signed_transaction(&self) -> &SignedTransaction {
        &self.signed
    }

    /// The id the transaction will have in a block.
    pub fn id(&self) -> Result<String, ChainApiError> {
        transaction_id(&unsigned(&self.signed))
    }

    /// See [`PreparedTransaction::head_block_number`].
    pub fn head_block_number(&self) -> u64 {
        self.head_block_number
    }

    /// The JSON to pass to `network_broadcast().broadcast_transaction(..)`.
    pub fn transaction_json(&self) -> Result<Value, ChainApiError> {
        let operations = operations_json(&self.signed.operations)?;
        Ok(json!({
            "ref_block_num": self.signed.ref_block_num,
            "ref_block_prefix": self.signed.ref_block_prefix,
            "expiration": self.signed.expiration,
            "operations": operations,
            "extensions": [],
            "signatures": self.signed
                .signatures
                .iter()
                .map(|signature| hex::encode(&signature.0))
                .collect::<Vec<_>>(),
        }))
    }
}

/// Write the node-supplied `fee` into an operation. Virtual operations are emitted by the chain
/// itself and can never be broadcast, so they are rejected here before signing.
pub(super) fn set_operation_fee(
    operation: &mut Operation,
    fee: Asset,
) -> Result<(), ChainApiError> {
    if operation.is_virtual() {
        return Err(ChainApiError::InvalidTransfer {
            message: format!(
                "{} is a virtual operation emitted by the chain and cannot be broadcast",
                operation.name()
            ),
        });
    }
    operation.set_fee(fee);
    Ok(())
}

/// Serialize each operation to its `[op_id, body]` wire form via serde.
fn operations_json(operations: &[Operation]) -> Result<Vec<Value>, ChainApiError> {
    operations
        .iter()
        .map(|operation| {
            serde_json::to_value(operation).map_err(|error| ChainApiError::UnexpectedResponse {
                method: "operation",
                message: error.to_string(),
            })
        })
        .collect()
}

#[cfg(feature = "session")]
pub(super) async fn required_fees(
    session: &mut GrapheneSession,
    operations: &[Operation],
    fee_asset_id: &str,
) -> Result<Vec<Asset>, ChainApiError> {
    let params = rpc_get_required_fees::Params {
        ops: operations.to_vec(),
        asset_symbol_or_id: fee_asset_id.to_string(),
    }
    .to_params_value()
    .map_err(ChainApiError::unexpected(rpc_get_required_fees::METHOD))?;
    let value = session
        .database_call(rpc_get_required_fees::METHOD, params)
        .await?;
    let fees = rpc_get_required_fees::parse_returns(value)
        .map_err(ChainApiError::unexpected(rpc_get_required_fees::METHOD))?;
    Ok(fees.into_iter().map(required_fee_asset).collect())
}

#[cfg(feature = "session")]
fn required_fee_asset(fee: rpc_get_required_fees::RequiredFee) -> Asset {
    match fee {
        rpc_get_required_fees::RequiredFee::Asset(asset) => asset,
        rpc_get_required_fees::RequiredFee::Proposal(proposal) => proposal.0,
    }
}

#[cfg(feature = "signing")]
fn sign_checked(
    transaction: &Transaction,
    chain_id: &str,
    wif: &str,
    expected_public_key: &str,
) -> Result<SignedTransaction, ChainApiError> {
    let signed = transaction
        .signed_with_wif_for_chain(wif, chain_id)
        .map_err(|_| ChainApiError::InvalidTransfer {
            message: "failed to sign transaction".to_string(),
        })?;
    let signature = signed
        .signatures
        .first()
        .ok_or_else(|| ChainApiError::InvalidTransfer {
            message: "signed transaction has no signature".to_string(),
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
    if !verify_compact_signature_public_key(digest, &signature.0, public_key).map_err(|error| {
        ChainApiError::InvalidTransfer {
            message: format!("failed to verify signature public key: {error}"),
        }
    })? {
        return Err(ChainApiError::InvalidTransfer {
            message: "signature public key verification failed".to_string(),
        });
    }
    Ok(signed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bindings::generated::ids::{AccountId, AssetId, LimitOrderId, ObjectId};
    use bindings::generated::operations::{
        FillOrderOperation, LimitOrderCancelOperation, TransferOperation,
    };
    use bindings::generated::types::Price;

    #[test]
    fn transfer_serializes_to_the_graphene_wire_shape() {
        let operation = Operation::transfer(TransferOperation {
            fee: Asset::new(0, AssetId("1.3.0".to_string())),
            from: AccountId("1.2.100".to_string()),
            to: AccountId("1.2.101".to_string()),
            amount: Asset::new(100_000, AssetId("1.3.0".to_string())),
            memo: None,
            extensions: vec![],
        });

        assert_eq!(
            serde_json::to_value(&operation).unwrap(),
            json!([0, {
                "fee": {"amount": 0, "asset_id": "1.3.0"},
                "from": "1.2.100",
                "to": "1.2.101",
                "amount": {"amount": 100000, "asset_id": "1.3.0"},
                "extensions": []
            }])
        );
    }

    #[test]
    fn limit_order_cancel_serializes_as_tagged_payload() {
        let operation = Operation::limit_order_cancel(LimitOrderCancelOperation {
            fee: Asset::new(0, AssetId("1.3.0".to_string())),
            fee_paying_account: AccountId("1.2.100".to_string()),
            order: LimitOrderId("1.7.42".to_string()),
            extensions: vec![],
        });

        let value = serde_json::to_value(&operation).unwrap();
        assert_eq!(
            value[1],
            json!({
                "fee": {"amount": 0, "asset_id": "1.3.0"},
                "fee_paying_account": "1.2.100",
                "order": "1.7.42",
                "extensions": []
            })
        );
        // The wire tag is the chain's own numbering: 2 in BitShares and its descendants. The
        // bindings' protocol vectors cover every chain's numbering.
        #[cfg(feature = "bitshares7")]
        assert_eq!(value[0], json!(2));
    }

    #[test]
    fn set_operation_fee_writes_into_a_cancel() {
        let mut operation = Operation::limit_order_cancel(LimitOrderCancelOperation {
            fee: Asset::new(0, AssetId("1.3.0".to_string())),
            fee_paying_account: AccountId("1.2.100".to_string()),
            order: LimitOrderId("1.7.42".to_string()),
            extensions: vec![],
        });

        set_operation_fee(&mut operation, Asset::new(55, AssetId("1.3.0".to_string()))).unwrap();

        let Operation::LimitOrderCancelOperation(cancel) = &operation else {
            panic!("expected cancel");
        };
        assert_eq!(cancel.fee.amount, 55);
    }

    #[cfg(feature = "session")]
    #[test]
    fn required_fee_asset_extracts_proposal_base_fee() {
        let base_fee = Asset::new(11, AssetId("1.3.0".to_string()));
        let nested_fee = Asset::new(7, AssetId("1.3.0".to_string()));
        let fee = rpc_get_required_fees::RequiredFee::Proposal(
            rpc_get_required_fees::ProposalRequiredFee(
                base_fee.clone(),
                vec![rpc_get_required_fees::RequiredFee::Asset(nested_fee)],
            ),
        );

        assert_eq!(required_fee_asset(fee), base_fee);
    }

    #[cfg(feature = "signing")]
    const FIXTURE_WIF: &str = "5J4eFhjREJA7hKG6KcvHofHMXyGQZCDpQE463PAaKo9xXY6UDPq";
    const OTHER_NETWORK: &str = "4f56ace51c8447aad49af5b522944836fa476bc9edabd5636a3a9d2afe8849cf";

    #[cfg(feature = "signing")]
    fn fixture_public_key() -> String {
        format!(
            "{}7jDPoMwyjVH5obFmqzFNp4Ffp7G2nvC7FKFkrMBpo7Sy4uq5Mj",
            crate::PUBLIC_KEY_PREFIX
        )
    }

    fn fixture_transaction() -> Transaction {
        Transaction {
            ref_block_num: 2,
            ref_block_prefix: 3,
            expiration: "2026-05-25T12:01:00".to_string(),
            operations: vec![Operation::limit_order_cancel(LimitOrderCancelOperation {
                fee: Asset::new(55, AssetId("1.3.0".to_string())),
                fee_paying_account: AccountId("1.2.100".to_string()),
                order: LimitOrderId("1.7.42".to_string()),
                extensions: vec![],
            })],
            extensions: vec![],
        }
    }

    /// A compact signature both signature rules accept, made without the curve: the pure part
    /// only shapes and checks bytes.
    fn signature_made_elsewhere() -> [u8; 65] {
        let mut signature = [0x22u8; 65];
        signature[0] = 31;
        signature[1..33].fill(0x11);
        signature
    }

    #[test]
    fn the_id_and_the_digest_need_no_curve() {
        let prepared = PreparedTransaction::new(fixture_transaction(), OTHER_NETWORK, 7);
        let bundled = PreparedTransaction::new(
            fixture_transaction(),
            bindings::generated::ids::CHAIN_ID_HEX,
            7,
        );

        assert_eq!(
            prepared.id().unwrap(),
            transaction_id(&fixture_transaction()).unwrap()
        );
        // The same id as the TypeScript API's transactionId(); R-Squared numbers operations
        // differently, so its id differs.
        #[cfg(feature = "bitshares7")]
        assert_eq!(
            prepared.id().unwrap(),
            "45e785188b52656bf68d7b4eae2971103b73df39"
        );
        assert_ne!(prepared.digest().unwrap(), bundled.digest().unwrap());
    }

    #[test]
    fn attaches_signatures_made_elsewhere_and_keeps_the_id() {
        let prepared = PreparedTransaction::new(fixture_transaction(), OTHER_NETWORK, 7);
        let signature = signature_made_elsewhere();

        let signed = prepared.clone().with_signatures(vec![signature]).unwrap();

        assert_eq!(
            signed.signed_transaction().signatures[0].0,
            signature.to_vec()
        );
        assert_eq!(signed.id().unwrap(), prepared.id().unwrap());
        assert_eq!(signed.head_block_number(), 7);
        assert!(prepared.clone().with_signatures(vec![]).is_err());

        // An s above half the curve order: neither rule accepts it.
        let mut not_canonical = signature;
        not_canonical[33] = 0xff;
        assert!(prepared.with_signatures(vec![not_canonical]).is_err());
    }

    #[test]
    fn the_header_counts_from_the_head_block() {
        let properties: DynamicGlobalPropertyObject =
            serde_json::from_value(super::super::parity::dynamic_global_properties_json()).unwrap();

        let header = transaction_header(&properties, Duration::from_secs(60)).unwrap();

        assert_eq!(header.ref_block_num, 100);
        assert_eq!(
            header.ref_block_prefix,
            u32::from_le_bytes([0x11, 0x22, 0x33, 0x44])
        );
        assert_eq!(header.expiration, "2026-05-25T12:01:00");

        let transaction = transaction_from_header(header, fixture_transaction().operations);
        assert_eq!(transaction.ref_block_num, 100);
        assert_eq!(transaction.operations, fixture_transaction().operations);
    }

    #[test]
    fn writes_one_fee_per_operation_and_refuses_another_count() {
        let mut operations = fixture_transaction().operations;
        let fee = Asset::new(9, AssetId("1.3.0".to_string()));

        let refused = write_fees(&mut operations, vec![fee.clone(), fee.clone()]);
        assert!(
            refused
                .unwrap_err()
                .to_string()
                .contains("2 fees for 1 operations")
        );

        write_fees(&mut operations, vec![fee]).unwrap();
        let Operation::LimitOrderCancelOperation(cancel) = &operations[0] else {
            panic!("expected cancel");
        };
        assert_eq!(cancel.fee.amount, 9);
    }

    #[test]
    fn refuses_fees_above_the_limit() {
        let fees = vec![
            Asset::new(40, AssetId("1.3.0".to_string())),
            Asset::new(30, AssetId("1.3.0".to_string())),
        ];

        assert!(ensure_fees_within(&fees, 70).is_ok());
        let refused = ensure_fees_within(&fees, 69).unwrap_err();
        assert_eq!(refused.to_string(), "required fees 70 exceed max fee 69");
    }

    #[cfg(feature = "signing")]
    #[test]
    fn signs_for_the_network_it_was_prepared_on() {
        let bundled = PreparedTransaction::new(
            fixture_transaction(),
            bindings::generated::ids::CHAIN_ID_HEX,
            7,
        );
        let other = PreparedTransaction::new(fixture_transaction(), OTHER_NETWORK, 7);
        assert_eq!(
            bundled.digest().unwrap(),
            fixture_transaction().signature_digest_bytes().unwrap()
        );
        assert_ne!(bundled.digest().unwrap(), other.digest().unwrap());

        // The checked signature verifies against the other network's digest
        let digest = other.digest().unwrap();
        let signed = other
            .sign_with_wif(FIXTURE_WIF, &fixture_public_key())
            .expect("signs for the other network");
        let signature = &signed.signed_transaction().signatures[0].0;
        let key = decode_public_key(&fixture_public_key(), Some(PUBLIC_KEY_PREFIX)).unwrap();
        assert!(verify_compact_signature_public_key(digest, signature, key).unwrap());
    }

    #[cfg(feature = "signing")]
    #[test]
    fn transaction_ids_match_the_typescript_api() {
        // transactionId() of @open-graphene/chain-mirrornet-api for the same transaction. The id
        // covers the operation tag, which is the chain's own numbering: BitShares and its
        // descendants share it, R-Squared does not.
        let prepared = PreparedTransaction::new(fixture_transaction(), OTHER_NETWORK, 7);
        #[cfg(feature = "bitshares7")]
        assert_eq!(
            prepared.id().unwrap(),
            "45e785188b52656bf68d7b4eae2971103b73df39"
        );
        // Signatures are not part of the id, and a journaled transaction keeps it
        let signed = prepared
            .clone()
            .sign_with_wif(FIXTURE_WIF, &fixture_public_key())
            .unwrap();
        assert_eq!(signed.id().unwrap(), prepared.id().unwrap());
        assert_eq!(signed.head_block_number(), 7);
        let restored: SignedTransaction =
            serde_json::from_value(signed.transaction_json().unwrap()).unwrap();
        let restored = SignedTransactionEnvelope::from_signed_transaction(restored, 7);
        assert_eq!(restored, signed);
    }

    #[cfg(feature = "signing")]
    #[test]
    fn takes_signatures_made_elsewhere_over_its_digest() {
        let prepared = PreparedTransaction::new(fixture_transaction(), OTHER_NETWORK, 7);
        let private_key = open_graphene_fc::decode_wif_private_key(FIXTURE_WIF).unwrap();
        let signature =
            open_graphene_fc::sign_digest_compact(prepared.digest().unwrap(), private_key).unwrap();
        let signed = prepared.clone().with_signatures(vec![signature]).unwrap();
        assert_eq!(
            signed.signed_transaction().signatures[0].0,
            signature.to_vec()
        );
        assert_eq!(
            signed.transaction_json().unwrap()["signatures"][0],
            json!(hex::encode(signature))
        );

        assert!(prepared.clone().with_signatures(vec![]).is_err());
        // The high-S twin of a valid signature: s' = n - s
        let mut high = signature;
        let order: [u8; 32] =
            hex::decode("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141")
                .unwrap()
                .try_into()
                .unwrap();
        let mut borrow = 0i16;
        for i in (0..32).rev() {
            let value = order[i] as i16 - signature[33 + i] as i16 - borrow;
            borrow = i16::from(value < 0);
            high[33 + i] = value.rem_euclid(256) as u8;
        }
        high[0] = if signature[0].is_multiple_of(2) {
            signature[0] - 1
        } else {
            signature[0] + 1
        };
        #[cfg(feature = "low-s")]
        assert!(prepared.with_signatures(vec![high]).is_err());
        #[cfg(not(feature = "low-s"))]
        let _ = (prepared, high);
    }

    #[test]
    fn set_operation_fee_rejects_a_virtual_operation() {
        let asset = |amount| Asset::new(amount, AssetId("1.3.0".to_string()));
        let mut operation = Operation::fill_order(FillOrderOperation {
            fee: asset(0),
            order_id: ObjectId::new("1.7.42"),
            account_id: AccountId("1.2.100".to_string()),
            pays: asset(100),
            receives: asset(100),
            fill_price: Price {
                base: asset(1),
                quote: asset(1),
            },
            is_maker: true,
        });

        let error = set_operation_fee(&mut operation, asset(55)).unwrap_err();

        assert!(error.to_string().contains("fill_order"));
        assert!(error.to_string().contains("virtual"));
    }
}
