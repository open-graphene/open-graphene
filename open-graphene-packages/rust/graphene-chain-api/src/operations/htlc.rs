//! Ergonomic builders for hashed time-locked contracts: lock funds under a hash, release with the
//! preimage.
//!
//! Each operation has a pure step ([`HtlcCreate`], [`HtlcRedeem`], [`HtlcExtend`]) and a session
//! builder (`HtlcCreateRequest` and the others, feature `session`) that fills it and prices it.
//! `htlc_create` locks an amount that only someone who knows the preimage can claim before the
//! deadline; after the deadline the sender can refund. `htlc_redeem` claims it by revealing the
//! preimage.

#[cfg(feature = "session")]
use std::time::Duration;

use bindings::generated::ids::{AccountId, AssetId, HtlcId};
use bindings::generated::operations::{
    HtlcCreateOperation, HtlcExtendOperation, HtlcRedeemOperation,
};
use bindings::generated::static_variants::{HtlcHash, Operation};
use bindings::generated::types::{Asset, HtlcCreateOperationAdditionalOptionsType, MemoData};
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;
#[cfg(feature = "session")]
use sha2::{Digest, Sha256};

use crate::ChainApiError;

#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, prepare_operation};

/// How long the contract stays claimable if not set; after it, the sender can refund.
#[cfg(feature = "session")]
const DEFAULT_CLAIM_PERIOD: Duration = Duration::from_secs(3600);

/// `htlc_create`: lock `amount` from `from` to `to`, claimable for `claim_period_seconds` by
/// whoever reveals the preimage of `preimage_hash`, which is `preimage_size` bytes long.
///
/// `memo` is a memo the caller's vault has already sealed for `to`'s memo key; the library seals
/// nothing.
pub struct HtlcCreate {
    pub from: AccountId,
    pub to: AccountId,
    pub amount: Asset,
    pub preimage_hash: HtlcHash,
    pub preimage_size: u16,
    pub claim_period_seconds: u32,
    pub memo: Option<MemoData>,
}

impl HtlcCreate {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::htlc_create(HtlcCreateOperation {
            fee: Asset::new(0, AssetId("1.3.0".to_string())),
            from: self.from,
            to: self.to,
            amount: self.amount,
            preimage_hash: self.preimage_hash,
            preimage_size: self.preimage_size,
            claim_period_seconds: self.claim_period_seconds,
            extensions: HtlcCreateOperationAdditionalOptionsType { memo: self.memo },
        }))
    }
}

/// Builder for `htlc_create`: lock `amount` from `from` to `to`, claimable with the preimage.
#[cfg(feature = "session")]
pub struct HtlcCreateRequest<'session> {
    session: &'session mut GrapheneSession,
    from: String,
    to: String,
    amount: Option<(i64, String)>,
    preimage: Option<Vec<u8>>,
    claim_period: Duration,
}

#[cfg(feature = "session")]
impl<'session> HtlcCreateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        from: impl Into<String>,
        to: impl Into<String>,
    ) -> Self {
        Self {
            session,
            from: from.into(),
            to: to.into(),
            amount: None,
            preimage: None,
            claim_period: DEFAULT_CLAIM_PERIOD,
        }
    }

    /// What to lock: raw `amount` of asset id `asset_id`.
    pub fn amount(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.amount = Some((amount, asset_id.into()));
        self
    }

    /// Lock under the SHA-256 of this secret. Keep the secret to redeem with later.
    pub fn lock_sha256(mut self, preimage: impl AsRef<[u8]>) -> Self {
        self.preimage = Some(preimage.as_ref().to_vec());
        self
    }

    /// How long the funds stay claimable before the sender may refund (default one hour).
    pub fn claim_period(mut self, claim_period: Duration) -> Self {
        self.claim_period = claim_period;
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset_id) = self
            .amount
            .ok_or(ChainApiError::MissingTransferField { field: "amount" })?;
        let preimage = self.preimage.ok_or(ChainApiError::MissingTransferField {
            field: "lock_sha256",
        })?;

        let digest = Sha256::digest(&preimage).to_vec();
        let operation = HtlcCreate {
            from: AccountId(self.from),
            to: AccountId(self.to),
            amount: Asset::new(amount, AssetId(asset_id)),
            preimage_hash: HtlcHash::HtlcAlgoSha256(Box::new(digest)),
            preimage_size: preimage.len() as u16,
            claim_period_seconds: self.claim_period.as_secs() as u32,
            memo: None,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `htlc_redeem`: `redeemer` claims the contract `htlc` by revealing its `preimage`.
pub struct HtlcRedeem {
    pub htlc: HtlcId,
    pub redeemer: AccountId,
    pub preimage: Vec<u8>,
}

impl HtlcRedeem {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::htlc_redeem(HtlcRedeemOperation {
            fee: Asset::new(0, AssetId("1.3.0".to_string())),
            htlc_id: self.htlc,
            redeemer: self.redeemer,
            preimage: self.preimage,
            extensions: vec![],
        }))
    }
}

/// Builder for `htlc_redeem`: claim a contract by revealing its preimage.
#[cfg(feature = "session")]
pub struct HtlcRedeemRequest<'session> {
    session: &'session mut GrapheneSession,
    htlc: String,
    redeemer: String,
    preimage: Option<Vec<u8>>,
}

#[cfg(feature = "session")]
impl<'session> HtlcRedeemRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        htlc: impl Into<String>,
        redeemer: impl Into<String>,
    ) -> Self {
        Self {
            session,
            htlc: htlc.into(),
            redeemer: redeemer.into(),
            preimage: None,
        }
    }

    /// The secret whose hash locked the contract.
    pub fn preimage(mut self, preimage: impl AsRef<[u8]>) -> Self {
        self.preimage = Some(preimage.as_ref().to_vec());
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let preimage = self
            .preimage
            .ok_or(ChainApiError::MissingTransferField { field: "preimage" })?;

        let operation = HtlcRedeem {
            htlc: HtlcId(self.htlc),
            redeemer: AccountId(self.redeemer),
            preimage,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `htlc_extend`: `update_issuer` adds `seconds_to_add` to the contract's deadline.
pub struct HtlcExtend {
    pub htlc: HtlcId,
    pub update_issuer: AccountId,
    pub seconds_to_add: u32,
}

impl HtlcExtend {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::htlc_extend(HtlcExtendOperation {
            fee: Asset::new(0, AssetId("1.3.0".to_string())),
            htlc_id: self.htlc,
            update_issuer: self.update_issuer,
            seconds_to_add: self.seconds_to_add,
            extensions: vec![],
        }))
    }
}

/// Builder for `htlc_extend`: push an existing contract's deadline further out.
#[cfg(feature = "session")]
pub struct HtlcExtendRequest<'session> {
    session: &'session mut GrapheneSession,
    htlc: String,
    update_issuer: String,
    seconds_to_add: u32,
}

#[cfg(feature = "session")]
impl<'session> HtlcExtendRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        htlc: impl Into<String>,
        update_issuer: impl Into<String>,
    ) -> Self {
        Self {
            session,
            htlc: htlc.into(),
            update_issuer: update_issuer.into(),
            seconds_to_add: 0,
        }
    }

    /// How much longer the contract stays claimable, added to its current deadline.
    pub fn extend_by(mut self, duration: Duration) -> Self {
        self.seconds_to_add = duration.as_secs() as u32;
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = HtlcExtend {
            htlc: HtlcId(self.htlc),
            update_issuer: AccountId(self.update_issuer),
            seconds_to_add: self.seconds_to_add,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
