//! Thin builders for confidential (blind) transfers: move funds into, between and out of Pedersen
//! commitments.
//!
//! These are deliberately low-level. A blind transfer is only valid when the input commitments plus
//! the fee balance the output commitments, which means the caller owns the cryptography: build the
//! commitments, range proofs and blinding factors with [`CryptoApi`](crate::CryptoApi) (or any
//! libsecp256k1-compatible tool) and hand the finished bytes here. This module shapes them into the
//! operation (the pure steps [`TransferToBlind`], [`BlindTransfer`], [`TransferFromBlind`]) and,
//! with the `session` feature, prices it; it does not generate or balance the commitments for you.

use bindings::generated::ids::{AccountId, AssetId};
use bindings::generated::operations::{
    BlindTransferOperation, TransferFromBlindOperation, TransferToBlindOperation,
};
use bindings::generated::static_variants::Operation;
use bindings::generated::types::{Asset, BlindInput, BlindOutput};
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;

use crate::ChainApiError;

#[cfg(feature = "session")]
use super::account::single_key_authority;
#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, prepare_operation};

const CORE_ASSET_ID: &str = "1.3.0";

fn core_fee() -> Asset {
    Asset::new(0, AssetId(CORE_ASSET_ID.to_string()))
}

#[cfg(feature = "session")]
/// Build a [`BlindOutput`] owned by a single key, with no stealth memo. Bytes are the finished
/// commitment and range proof (from [`CryptoApi`](crate::CryptoApi)).
fn blind_output(
    commitment: impl Into<Vec<u8>>,
    range_proof: impl Into<Vec<u8>>,
    owner_key: String,
) -> BlindOutput {
    BlindOutput {
        commitment: commitment.into(),
        range_proof: range_proof.into(),
        owner: single_key_authority(owner_key),
        stealth_memo: None,
    }
}

#[cfg(feature = "session")]
/// Build a [`BlindInput`] owned by a single key, spending a finished commitment.
fn blind_input(commitment: impl Into<Vec<u8>>, owner_key: String) -> BlindInput {
    BlindInput {
        commitment: commitment.into(),
        owner: single_key_authority(owner_key),
    }
}

/// `transfer_to_blind`: move the public `amount` from `from` into blind `outputs` (at least one).
/// `blinding_factor` is the sum of the outputs' blinding factors; the outputs must balance
/// `amount`.
pub struct TransferToBlind {
    pub from: AccountId,
    pub amount: Asset,
    pub blinding_factor: Vec<u8>,
    pub outputs: Vec<BlindOutput>,
}

impl TransferToBlind {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        if self.outputs.is_empty() {
            return Err(ChainApiError::MissingTransferField { field: "output" });
        }

        Ok(Operation::transfer_to_blind(TransferToBlindOperation {
            fee: core_fee(),
            amount: self.amount,
            from: self.from,
            blinding_factor: self.blinding_factor,
            outputs: self.outputs,
        }))
    }
}

/// Builder for `transfer_to_blind`: move a public `amount` from `from` into blind outputs.
///
/// Required: `from`, the `.amount(..)`, the `.blinding_factor(..)` (the sum of the output blinding
/// factors) and at least one `.output(..)`. The output commitments must balance the public amount.
#[cfg(feature = "session")]
pub struct TransferToBlindRequest<'session> {
    session: &'session mut GrapheneSession,
    from: String,
    amount: i64,
    asset: String,
    blinding_factor: Option<Vec<u8>>,
    outputs: Vec<BlindOutput>,
}

#[cfg(feature = "session")]
impl<'session> TransferToBlindRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        from: impl Into<String>,
        amount: i64,
        asset: impl Into<String>,
    ) -> Self {
        Self {
            session,
            from: from.into(),
            amount,
            asset: asset.into(),
            blinding_factor: None,
            outputs: vec![],
        }
    }

    /// The 32-byte blinding factor that balances the outputs against the public amount.
    pub fn blinding_factor(mut self, blinding_factor: impl Into<Vec<u8>>) -> Self {
        self.blinding_factor = Some(blinding_factor.into());
        self
    }

    /// Add a blind output owned by `owner_key`, carrying the given commitment and range proof.
    pub fn output(
        mut self,
        commitment: impl Into<Vec<u8>>,
        range_proof: impl Into<Vec<u8>>,
        owner_key: impl Into<String>,
    ) -> Self {
        self.outputs
            .push(blind_output(commitment, range_proof, owner_key.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let blinding_factor = self
            .blinding_factor
            .ok_or(ChainApiError::MissingTransferField {
                field: "blinding_factor",
            })?;
        let operation = TransferToBlind {
            from: AccountId(self.from),
            amount: Asset::new(self.amount, AssetId(self.asset)),
            blinding_factor,
            outputs: self.outputs,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `blind_transfer`: spend blind `inputs` into blind `outputs` (at least one of each); they must
/// balance with the fee.
pub struct BlindTransfer {
    pub inputs: Vec<BlindInput>,
    pub outputs: Vec<BlindOutput>,
}

impl BlindTransfer {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        if self.inputs.is_empty() {
            return Err(ChainApiError::MissingTransferField { field: "input" });
        }
        if self.outputs.is_empty() {
            return Err(ChainApiError::MissingTransferField { field: "output" });
        }

        Ok(Operation::blind_transfer(BlindTransferOperation {
            fee: core_fee(),
            inputs: self.inputs,
            outputs: self.outputs,
        }))
    }
}

/// Builder for `blind_transfer`: move funds between blind commitments (input commitments plus fee
/// balance the outputs).
///
/// Required: at least one `.input(..)` and one `.output(..)`.
#[cfg(feature = "session")]
pub struct BlindTransferRequest<'session> {
    session: &'session mut GrapheneSession,
    inputs: Vec<BlindInput>,
    outputs: Vec<BlindOutput>,
}

#[cfg(feature = "session")]
impl<'session> BlindTransferRequest<'session> {
    pub(super) fn new(session: &'session mut GrapheneSession) -> Self {
        Self {
            session,
            inputs: vec![],
            outputs: vec![],
        }
    }

    /// Spend a blind commitment owned by `owner_key`.
    pub fn input(mut self, commitment: impl Into<Vec<u8>>, owner_key: impl Into<String>) -> Self {
        self.inputs.push(blind_input(commitment, owner_key.into()));
        self
    }

    /// Add a blind output owned by `owner_key`, carrying the given commitment and range proof.
    pub fn output(
        mut self,
        commitment: impl Into<Vec<u8>>,
        range_proof: impl Into<Vec<u8>>,
        owner_key: impl Into<String>,
    ) -> Self {
        self.outputs
            .push(blind_output(commitment, range_proof, owner_key.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = BlindTransfer {
            inputs: self.inputs,
            outputs: self.outputs,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `transfer_from_blind`: spend blind `inputs` (at least one) into the public `amount` for `to`.
/// `blinding_factor` is the sum of the inputs' blinding factors.
pub struct TransferFromBlind {
    pub to: AccountId,
    pub amount: Asset,
    pub blinding_factor: Vec<u8>,
    pub inputs: Vec<BlindInput>,
}

impl TransferFromBlind {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        if self.inputs.is_empty() {
            return Err(ChainApiError::MissingTransferField { field: "input" });
        }

        Ok(Operation::transfer_from_blind(TransferFromBlindOperation {
            fee: core_fee(),
            amount: self.amount,
            to: self.to,
            blinding_factor: self.blinding_factor,
            inputs: self.inputs,
        }))
    }
}

/// Builder for `transfer_from_blind`: move a public `amount` out of blind inputs to `to`.
///
/// Required: `to`, the `.amount(..)`, the `.blinding_factor(..)` and at least one `.input(..)`. The
/// input commitments must balance the public amount plus the fee.
#[cfg(feature = "session")]
pub struct TransferFromBlindRequest<'session> {
    session: &'session mut GrapheneSession,
    to: String,
    amount: i64,
    asset: String,
    blinding_factor: Option<Vec<u8>>,
    inputs: Vec<BlindInput>,
}

#[cfg(feature = "session")]
impl<'session> TransferFromBlindRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        to: impl Into<String>,
        amount: i64,
        asset: impl Into<String>,
    ) -> Self {
        Self {
            session,
            to: to.into(),
            amount,
            asset: asset.into(),
            blinding_factor: None,
            inputs: vec![],
        }
    }

    /// The 32-byte blinding factor that balances the inputs against the public amount and fee.
    pub fn blinding_factor(mut self, blinding_factor: impl Into<Vec<u8>>) -> Self {
        self.blinding_factor = Some(blinding_factor.into());
        self
    }

    /// Spend a blind commitment owned by `owner_key`.
    pub fn input(mut self, commitment: impl Into<Vec<u8>>, owner_key: impl Into<String>) -> Self {
        self.inputs.push(blind_input(commitment, owner_key.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let blinding_factor = self
            .blinding_factor
            .ok_or(ChainApiError::MissingTransferField {
                field: "blinding_factor",
            })?;
        let operation = TransferFromBlind {
            to: AccountId(self.to),
            amount: Asset::new(self.amount, AssetId(self.asset)),
            blinding_factor,
            inputs: self.inputs,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
