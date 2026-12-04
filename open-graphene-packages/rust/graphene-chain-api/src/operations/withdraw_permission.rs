//! Ergonomic builders for withdraw permissions: an account authorises another to pull a capped
//! amount on a recurring schedule, the authorised account claims against it, and either side can
//! update or delete it.
//!
//! Each operation has a pure step ([`WithdrawPermissionCreate`] and the others) and a session
//! builder (feature `session`) that fills it and prices it. A first period with no start time
//! starts a few minutes past the head block, which the create and update steps read through
//! [`NodeReads`].

use bindings::generated::ids::{AccountId, AssetId, WithdrawPermissionId};
use bindings::generated::operations::{
    WithdrawPermissionClaimOperation, WithdrawPermissionCreateOperation,
    WithdrawPermissionDeleteOperation, WithdrawPermissionUpdateOperation,
};
use bindings::generated::static_variants::Operation;
use std::time::Duration;

use bindings::generated::types::{Asset, MemoData};
use open_graphene_core::expiration_from_head_time;
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;

use crate::ChainApiError;
#[cfg(feature = "session")]
use crate::DatabaseApi;

use super::reads::{BuildError, NodeReads, read_head_time};

#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, prepare_operation};

const CORE_ASSET_ID: &str = "1.3.0";

/// One day, the default withdrawal period when the caller does not set one.
#[cfg(feature = "session")]
const DEFAULT_PERIOD_SEC: u32 = 24 * 60 * 60;

/// Default number of periods a fresh permission runs for.
#[cfg(feature = "session")]
const DEFAULT_PERIODS_UNTIL_EXPIRATION: u32 = 12;

/// The chain requires the first period to start in the future, so the default sits a few minutes
/// past the head block.
const DEFAULT_START_AHEAD: Duration = Duration::from_secs(5 * 60);

fn core_fee() -> Asset {
    Asset::new(0, AssetId(CORE_ASSET_ID.to_string()))
}

/// `start_time` when given, else the default first-period start: a few minutes past the
/// head-block time.
async fn period_start_time<R: NodeReads>(
    start_time: Option<String>,
    reads: &mut R,
) -> Result<String, BuildError<R::Error>> {
    if let Some(time) = start_time {
        return Ok(time);
    }

    let head_time = read_head_time(reads).await?;
    let start_time =
        expiration_from_head_time(&head_time, DEFAULT_START_AHEAD).map_err(ChainApiError::from)?;
    Ok(start_time)
}

/// `withdraw_permission_create`: `withdraw_from` lets `authorized_account` pull up to
/// `withdrawal_limit` every `withdrawal_period_sec`, for `periods_until_expiration` periods from
/// `period_start_time` (unset: a few minutes past the head block, read by
/// [`resolve`](Self::resolve)).
pub struct WithdrawPermissionCreate {
    pub withdraw_from: AccountId,
    pub authorized_account: AccountId,
    pub withdrawal_limit: Asset,
    pub withdrawal_period_sec: u32,
    pub periods_until_expiration: u32,
    pub period_start_time: Option<String>,
}

impl WithdrawPermissionCreate {
    pub async fn resolve<R: NodeReads>(
        self,
        reads: &mut R,
    ) -> Result<Operation, BuildError<R::Error>> {
        let period_start_time = period_start_time(self.period_start_time, reads).await?;

        Ok(Operation::withdraw_permission_create(
            WithdrawPermissionCreateOperation {
                fee: core_fee(),
                withdraw_from_account: self.withdraw_from,
                authorized_account: self.authorized_account,
                withdrawal_limit: self.withdrawal_limit,
                withdrawal_period_sec: self.withdrawal_period_sec,
                periods_until_expiration: self.periods_until_expiration,
                period_start_time,
            },
        ))
    }
}

/// Builder for `withdraw_permission_create`: let `authorized_account` pull from `withdraw_from`.
///
/// Required: `withdraw_from`, the `authorized_account` and the per-period `.limit(..)`. The schedule
/// defaults to twelve daily periods starting a few minutes past the head block (the chain requires a
/// future start); override with the setters.
#[cfg(feature = "session")]
pub struct WithdrawPermissionCreateRequest<'session> {
    session: &'session mut GrapheneSession,
    withdraw_from: String,
    authorized_account: String,
    limit: Option<(i64, String)>,
    period_sec: u32,
    periods_until_expiration: u32,
    period_start_time: Option<String>,
}

#[cfg(feature = "session")]
impl<'session> WithdrawPermissionCreateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        withdraw_from: impl Into<String>,
        authorized_account: impl Into<String>,
    ) -> Self {
        Self {
            session,
            withdraw_from: withdraw_from.into(),
            authorized_account: authorized_account.into(),
            limit: None,
            period_sec: DEFAULT_PERIOD_SEC,
            periods_until_expiration: DEFAULT_PERIODS_UNTIL_EXPIRATION,
            period_start_time: None,
        }
    }

    /// The most the authorised account may pull per period, in raw units of `asset`.
    pub fn limit(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.limit = Some((amount, asset.into()));
        self
    }

    /// Length of one withdrawal period in seconds (default one day).
    pub fn period_sec(mut self, period_sec: u32) -> Self {
        self.period_sec = period_sec;
        self
    }

    /// How many periods the permission lasts (default twelve).
    pub fn periods_until_expiration(mut self, periods: u32) -> Self {
        self.periods_until_expiration = periods;
        self
    }

    /// When the first period starts (defaults to the head-block time). Format: `YYYY-MM-DDThh:mm:ss`.
    pub fn period_start_time(mut self, time: impl Into<String>) -> Self {
        self.period_start_time = Some(time.into());
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset) = self
            .limit
            .ok_or(ChainApiError::MissingTransferField { field: "limit" })?;

        let permission = WithdrawPermissionCreate {
            withdraw_from: AccountId(self.withdraw_from),
            authorized_account: AccountId(self.authorized_account),
            withdrawal_limit: Asset::new(amount, AssetId(asset)),
            withdrawal_period_sec: self.period_sec,
            periods_until_expiration: self.periods_until_expiration,
            period_start_time: self.period_start_time,
        };
        let mut database = DatabaseApi {
            session: self.session,
        };
        let operation = permission.resolve(&mut database).await?;

        prepare_operation(database.session, operation).await
    }
}

/// `withdraw_permission_update`: `withdraw_from` replaces the terms of its permission `permission`
/// for `authorized_account`; the terms are those of [`WithdrawPermissionCreate`].
pub struct WithdrawPermissionUpdate {
    pub withdraw_from: AccountId,
    pub authorized_account: AccountId,
    pub permission: WithdrawPermissionId,
    pub withdrawal_limit: Asset,
    pub withdrawal_period_sec: u32,
    pub periods_until_expiration: u32,
    pub period_start_time: Option<String>,
}

impl WithdrawPermissionUpdate {
    pub async fn resolve<R: NodeReads>(
        self,
        reads: &mut R,
    ) -> Result<Operation, BuildError<R::Error>> {
        let period_start_time = period_start_time(self.period_start_time, reads).await?;

        Ok(Operation::withdraw_permission_update(
            WithdrawPermissionUpdateOperation {
                fee: core_fee(),
                withdraw_from_account: self.withdraw_from,
                authorized_account: self.authorized_account,
                permission_to_update: self.permission,
                withdrawal_limit: self.withdrawal_limit,
                withdrawal_period_sec: self.withdrawal_period_sec,
                period_start_time,
                periods_until_expiration: self.periods_until_expiration,
            },
        ))
    }
}

/// Builder for `withdraw_permission_update`: change a live permission in place.
///
/// Required: `withdraw_from`, the `authorized_account`, the `permission` id, the new per-period
/// `.limit(..)` and `.period_start_time(..)`. The schedule fields default as for create.
#[cfg(feature = "session")]
pub struct WithdrawPermissionUpdateRequest<'session> {
    session: &'session mut GrapheneSession,
    withdraw_from: String,
    authorized_account: String,
    permission: String,
    limit: Option<(i64, String)>,
    period_sec: u32,
    periods_until_expiration: u32,
    period_start_time: Option<String>,
}

#[cfg(feature = "session")]
impl<'session> WithdrawPermissionUpdateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        withdraw_from: impl Into<String>,
        authorized_account: impl Into<String>,
        permission: impl Into<String>,
    ) -> Self {
        Self {
            session,
            withdraw_from: withdraw_from.into(),
            authorized_account: authorized_account.into(),
            permission: permission.into(),
            limit: None,
            period_sec: DEFAULT_PERIOD_SEC,
            periods_until_expiration: DEFAULT_PERIODS_UNTIL_EXPIRATION,
            period_start_time: None,
        }
    }

    /// New per-period cap, in raw units of `asset`.
    pub fn limit(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.limit = Some((amount, asset.into()));
        self
    }

    /// New withdrawal period length in seconds.
    pub fn period_sec(mut self, period_sec: u32) -> Self {
        self.period_sec = period_sec;
        self
    }

    /// New number of periods until the permission expires.
    pub fn periods_until_expiration(mut self, periods: u32) -> Self {
        self.periods_until_expiration = periods;
        self
    }

    /// New period start time (defaults to the head-block time).
    pub fn period_start_time(mut self, time: impl Into<String>) -> Self {
        self.period_start_time = Some(time.into());
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset) = self
            .limit
            .ok_or(ChainApiError::MissingTransferField { field: "limit" })?;

        let permission = WithdrawPermissionUpdate {
            withdraw_from: AccountId(self.withdraw_from),
            authorized_account: AccountId(self.authorized_account),
            permission: WithdrawPermissionId(self.permission),
            withdrawal_limit: Asset::new(amount, AssetId(asset)),
            withdrawal_period_sec: self.period_sec,
            periods_until_expiration: self.periods_until_expiration,
            period_start_time: self.period_start_time,
        };
        let mut database = DatabaseApi {
            session: self.session,
        };
        let operation = permission.resolve(&mut database).await?;

        prepare_operation(database.session, operation).await
    }
}

/// `withdraw_permission_claim`: the authorized account pulls `amount_to_withdraw` from
/// `withdraw_from` to `withdraw_to` under `permission`.
///
/// `memo` is a memo the caller's vault has already sealed for `withdraw_from`'s memo key; the
/// library seals nothing.
pub struct WithdrawPermissionClaim {
    pub permission: WithdrawPermissionId,
    pub withdraw_from: AccountId,
    pub withdraw_to: AccountId,
    pub amount_to_withdraw: Asset,
    pub memo: Option<MemoData>,
}

impl WithdrawPermissionClaim {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::withdraw_permission_claim(
            WithdrawPermissionClaimOperation {
                fee: core_fee(),
                withdraw_permission: self.permission,
                withdraw_from_account: self.withdraw_from,
                withdraw_to_account: self.withdraw_to,
                amount_to_withdraw: self.amount_to_withdraw,
                memo: self.memo,
            },
        ))
    }
}

/// Builder for `withdraw_permission_claim`: the authorised account pulls funds.
///
/// Required: the `permission` id, the `withdraw_from` and `withdraw_to` accounts and the
/// `.amount(..)` to pull (within the per-period limit).
#[cfg(feature = "session")]
pub struct WithdrawPermissionClaimRequest<'session> {
    session: &'session mut GrapheneSession,
    permission: String,
    withdraw_from: String,
    withdraw_to: String,
    amount: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> WithdrawPermissionClaimRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        permission: impl Into<String>,
        withdraw_from: impl Into<String>,
        withdraw_to: impl Into<String>,
    ) -> Self {
        Self {
            session,
            permission: permission.into(),
            withdraw_from: withdraw_from.into(),
            withdraw_to: withdraw_to.into(),
            amount: None,
        }
    }

    /// How much to pull, in raw units of `asset`.
    pub fn amount(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.amount = Some((amount, asset.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset) = self
            .amount
            .ok_or(ChainApiError::MissingTransferField { field: "amount" })?;
        let operation = WithdrawPermissionClaim {
            permission: WithdrawPermissionId(self.permission),
            withdraw_from: AccountId(self.withdraw_from),
            withdraw_to: AccountId(self.withdraw_to),
            amount_to_withdraw: Asset::new(amount, AssetId(asset)),
            memo: None,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `withdraw_permission_delete`: `withdraw_from` revokes its permission `permission` for
/// `authorized_account`.
pub struct WithdrawPermissionDelete {
    pub withdraw_from: AccountId,
    pub authorized_account: AccountId,
    pub permission: WithdrawPermissionId,
}

impl WithdrawPermissionDelete {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::withdraw_permission_delete(
            WithdrawPermissionDeleteOperation {
                fee: core_fee(),
                withdraw_from_account: self.withdraw_from,
                authorized_account: self.authorized_account,
                withdrawal_permission: self.permission,
            },
        ))
    }
}

/// Builder for `withdraw_permission_delete`: revoke a permission.
#[cfg(feature = "session")]
pub struct WithdrawPermissionDeleteRequest<'session> {
    session: &'session mut GrapheneSession,
    withdraw_from: String,
    authorized_account: String,
    permission: String,
}

#[cfg(feature = "session")]
impl<'session> WithdrawPermissionDeleteRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        withdraw_from: impl Into<String>,
        authorized_account: impl Into<String>,
        permission: impl Into<String>,
    ) -> Self {
        Self {
            session,
            withdraw_from: withdraw_from.into(),
            authorized_account: authorized_account.into(),
            permission: permission.into(),
        }
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = WithdrawPermissionDelete {
            withdraw_from: AccountId(self.withdraw_from),
            authorized_account: AccountId(self.authorized_account),
            permission: WithdrawPermissionId(self.permission),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
