//! Ergonomic builders for the liquidity pool operations.
//!
//! Each operation has a pure step ([`LiquidityPoolCreate`] and the others) and a session builder
//! (`LiquidityPoolCreateRequest` and the others, feature `session`) that fills it and prices it.
//! `create` opens a
//! pool for an asset pair backed by a share asset; `delete` closes an empty pool. Deposit, withdraw
//! and exchange live alongside once a pool has balances.

use bindings::generated::ids::{AccountId, AssetId, LiquidityPoolId};
use bindings::generated::operations::{
    LiquidityPoolCreateOperation, LiquidityPoolDeleteOperation, LiquidityPoolDepositOperation,
    LiquidityPoolExchangeOperation, LiquidityPoolUpdateOperation, LiquidityPoolWithdrawOperation,
};
use bindings::generated::static_variants::Operation;
use bindings::generated::types::Asset;
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;

use crate::ChainApiError;

#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, prepare_operation};

const FEE_ASSET_ID: &str = "1.3.0";

/// `liquidity_pool_create`: `account` opens a pool for `asset_a`/`asset_b` backed by
/// `share_asset`. `asset_a` must order before `asset_b` (lower instance) and `share_asset` must be
/// an empty user asset `account` issues; fees are in hundredths of a percent.
pub struct LiquidityPoolCreate {
    pub account: AccountId,
    pub asset_a: AssetId,
    pub asset_b: AssetId,
    pub share_asset: AssetId,
    pub taker_fee_percent: u16,
    pub withdrawal_fee_percent: u16,
}

impl LiquidityPoolCreate {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::liquidity_pool_create(
            LiquidityPoolCreateOperation {
                fee: Asset::new(0, AssetId(FEE_ASSET_ID.to_string())),
                account: self.account,
                asset_a: self.asset_a,
                asset_b: self.asset_b,
                share_asset: self.share_asset,
                taker_fee_percent: self.taker_fee_percent,
                withdrawal_fee_percent: self.withdrawal_fee_percent,
                extensions: vec![],
            },
        ))
    }
}

/// Builder for `liquidity_pool_create`: open a pool for `asset_a`/`asset_b` backed by `share_asset`.
///
/// `asset_a` must order before `asset_b` (lower instance), and `share_asset` must be an empty user
/// asset you issue, dedicated to this pool.
#[cfg(feature = "session")]
pub struct LiquidityPoolCreateRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    asset_a: Option<String>,
    asset_b: Option<String>,
    share_asset: Option<String>,
    taker_fee_percent: u16,
    withdrawal_fee_percent: u16,
}

#[cfg(feature = "session")]
impl<'session> LiquidityPoolCreateRequest<'session> {
    pub(super) fn new(session: &'session mut GrapheneSession, account: impl Into<String>) -> Self {
        Self {
            session,
            account: account.into(),
            asset_a: None,
            asset_b: None,
            share_asset: None,
            taker_fee_percent: 0,
            withdrawal_fee_percent: 0,
        }
    }

    /// The pooled pair, by asset id; `asset_a` must order before `asset_b`.
    pub fn assets(mut self, asset_a: impl Into<String>, asset_b: impl Into<String>) -> Self {
        self.asset_a = Some(asset_a.into());
        self.asset_b = Some(asset_b.into());
        self
    }

    /// The asset that represents shares in the pool (an empty user asset you issue).
    pub fn share_asset(mut self, share_asset: impl Into<String>) -> Self {
        self.share_asset = Some(share_asset.into());
        self
    }

    /// Fee taken from a trade against the pool, in hundredths of a percent.
    pub fn taker_fee_percent(mut self, taker_fee_percent: u16) -> Self {
        self.taker_fee_percent = taker_fee_percent;
        self
    }

    /// Fee taken when withdrawing from the pool, in hundredths of a percent.
    pub fn withdrawal_fee_percent(mut self, withdrawal_fee_percent: u16) -> Self {
        self.withdrawal_fee_percent = withdrawal_fee_percent;
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let asset_a = self
            .asset_a
            .ok_or(ChainApiError::MissingTransferField { field: "assets" })?;
        let asset_b = self
            .asset_b
            .ok_or(ChainApiError::MissingTransferField { field: "assets" })?;
        let share_asset = self
            .share_asset
            .ok_or(ChainApiError::MissingTransferField {
                field: "share_asset",
            })?;

        let operation = LiquidityPoolCreate {
            account: AccountId(self.account),
            asset_a: AssetId(asset_a),
            asset_b: AssetId(asset_b),
            share_asset: AssetId(share_asset),
            taker_fee_percent: self.taker_fee_percent,
            withdrawal_fee_percent: self.withdrawal_fee_percent,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `liquidity_pool_delete`: `account` closes its empty `pool`.
pub struct LiquidityPoolDelete {
    pub account: AccountId,
    pub pool: LiquidityPoolId,
}

impl LiquidityPoolDelete {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::liquidity_pool_delete(
            LiquidityPoolDeleteOperation {
                fee: Asset::new(0, AssetId(FEE_ASSET_ID.to_string())),
                account: self.account,
                pool: self.pool,
                extensions: vec![],
            },
        ))
    }
}

/// Builder for `liquidity_pool_delete`: close an empty pool you own.
#[cfg(feature = "session")]
pub struct LiquidityPoolDeleteRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    pool: String,
}

#[cfg(feature = "session")]
impl<'session> LiquidityPoolDeleteRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        pool: impl Into<String>,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            pool: pool.into(),
        }
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = LiquidityPoolDelete {
            account: AccountId(self.account),
            pool: LiquidityPoolId(self.pool),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `liquidity_pool_deposit`: `account` adds `amount_a` and `amount_b` to `pool` for shares.
pub struct LiquidityPoolDeposit {
    pub account: AccountId,
    pub pool: LiquidityPoolId,
    pub amount_a: Asset,
    pub amount_b: Asset,
}

impl LiquidityPoolDeposit {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::liquidity_pool_deposit(
            LiquidityPoolDepositOperation {
                fee: Asset::new(0, AssetId(FEE_ASSET_ID.to_string())),
                account: self.account,
                pool: self.pool,
                amount_a: self.amount_a,
                amount_b: self.amount_b,
                extensions: vec![],
            },
        ))
    }
}

/// Builder for `liquidity_pool_deposit`: add both assets and receive pool shares.
#[cfg(feature = "session")]
pub struct LiquidityPoolDepositRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    pool: String,
    amount_a: Option<(i64, String)>,
    amount_b: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> LiquidityPoolDepositRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        pool: impl Into<String>,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            pool: pool.into(),
            amount_a: None,
            amount_b: None,
        }
    }

    /// How much of the pool's first asset to add.
    pub fn amount_a(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.amount_a = Some((amount, asset_id.into()));
        self
    }

    /// How much of the pool's second asset to add.
    pub fn amount_b(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.amount_b = Some((amount, asset_id.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount_a, asset_a) = self
            .amount_a
            .ok_or(ChainApiError::MissingTransferField { field: "amount_a" })?;
        let (amount_b, asset_b) = self
            .amount_b
            .ok_or(ChainApiError::MissingTransferField { field: "amount_b" })?;

        let operation = LiquidityPoolDeposit {
            account: AccountId(self.account),
            pool: LiquidityPoolId(self.pool),
            amount_a: Asset::new(amount_a, AssetId(asset_a)),
            amount_b: Asset::new(amount_b, AssetId(asset_b)),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `liquidity_pool_withdraw`: `account` returns `share_amount` of `pool`'s shares for its assets.
pub struct LiquidityPoolWithdraw {
    pub account: AccountId,
    pub pool: LiquidityPoolId,
    pub share_amount: Asset,
}

impl LiquidityPoolWithdraw {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::liquidity_pool_withdraw(
            LiquidityPoolWithdrawOperation {
                fee: Asset::new(0, AssetId(FEE_ASSET_ID.to_string())),
                account: self.account,
                pool: self.pool,
                share_amount: self.share_amount,
                extensions: vec![],
            },
        ))
    }
}

/// Builder for `liquidity_pool_withdraw`: burn pool shares and receive both assets back.
#[cfg(feature = "session")]
pub struct LiquidityPoolWithdrawRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    pool: String,
    share_amount: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> LiquidityPoolWithdrawRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        pool: impl Into<String>,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            pool: pool.into(),
            share_amount: None,
        }
    }

    /// How many shares to burn, of the pool's share asset.
    pub fn share_amount(mut self, amount: i64, share_asset_id: impl Into<String>) -> Self {
        self.share_amount = Some((amount, share_asset_id.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, share_asset) =
            self.share_amount
                .ok_or(ChainApiError::MissingTransferField {
                    field: "share_amount",
                })?;

        let operation = LiquidityPoolWithdraw {
            account: AccountId(self.account),
            pool: LiquidityPoolId(self.pool),
            share_amount: Asset::new(amount, AssetId(share_asset)),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `liquidity_pool_exchange`: `account` sells `amount_to_sell` to `pool` for at least
/// `min_to_receive`.
pub struct LiquidityPoolExchange {
    pub account: AccountId,
    pub pool: LiquidityPoolId,
    pub amount_to_sell: Asset,
    pub min_to_receive: Asset,
}

impl LiquidityPoolExchange {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::liquidity_pool_exchange(
            LiquidityPoolExchangeOperation {
                fee: Asset::new(0, AssetId(FEE_ASSET_ID.to_string())),
                account: self.account,
                pool: self.pool,
                amount_to_sell: self.amount_to_sell,
                min_to_receive: self.min_to_receive,
                extensions: vec![],
            },
        ))
    }
}

/// Builder for `liquidity_pool_exchange`: trade against the pool.
#[cfg(feature = "session")]
pub struct LiquidityPoolExchangeRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    pool: String,
    amount_to_sell: Option<(i64, String)>,
    min_to_receive: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> LiquidityPoolExchangeRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        pool: impl Into<String>,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            pool: pool.into(),
            amount_to_sell: None,
            min_to_receive: None,
        }
    }

    /// What you put into the pool: raw `amount` of asset `asset_id`.
    pub fn sell(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.amount_to_sell = Some((amount, asset_id.into()));
        self
    }

    /// The minimum you accept back: raw `amount` of asset `asset_id`.
    pub fn min_to_receive(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.min_to_receive = Some((amount, asset_id.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (sell_amount, sell_asset) = self
            .amount_to_sell
            .ok_or(ChainApiError::MissingTransferField { field: "sell" })?;
        let (receive_amount, receive_asset) =
            self.min_to_receive
                .ok_or(ChainApiError::MissingTransferField {
                    field: "min_to_receive",
                })?;

        let operation = LiquidityPoolExchange {
            account: AccountId(self.account),
            pool: LiquidityPoolId(self.pool),
            amount_to_sell: Asset::new(sell_amount, AssetId(sell_asset)),
            min_to_receive: Asset::new(receive_amount, AssetId(receive_asset)),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `liquidity_pool_update`: `account` changes its `pool`'s fees; an unset one keeps its value.
pub struct LiquidityPoolUpdate {
    pub account: AccountId,
    pub pool: LiquidityPoolId,
    pub taker_fee_percent: Option<u16>,
    pub withdrawal_fee_percent: Option<u16>,
}

impl LiquidityPoolUpdate {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::liquidity_pool_update(
            LiquidityPoolUpdateOperation {
                fee: Asset::new(0, AssetId(FEE_ASSET_ID.to_string())),
                account: self.account,
                pool: self.pool,
                taker_fee_percent: self.taker_fee_percent,
                withdrawal_fee_percent: self.withdrawal_fee_percent,
                extensions: vec![],
            },
        ))
    }
}

/// Builder for `liquidity_pool_update`: change a pool's fee settings in place.
#[cfg(feature = "session")]
pub struct LiquidityPoolUpdateRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    pool: String,
    taker_fee_percent: Option<u16>,
    withdrawal_fee_percent: Option<u16>,
}

#[cfg(feature = "session")]
impl<'session> LiquidityPoolUpdateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        pool: impl Into<String>,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            pool: pool.into(),
            taker_fee_percent: None,
            withdrawal_fee_percent: None,
        }
    }

    /// New taker fee, in hundredths of a percent.
    pub fn taker_fee_percent(mut self, taker_fee_percent: u16) -> Self {
        self.taker_fee_percent = Some(taker_fee_percent);
        self
    }

    /// New withdrawal fee, in hundredths of a percent.
    pub fn withdrawal_fee_percent(mut self, withdrawal_fee_percent: u16) -> Self {
        self.withdrawal_fee_percent = Some(withdrawal_fee_percent);
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = LiquidityPoolUpdate {
            account: AccountId(self.account),
            pool: LiquidityPoolId(self.pool),
            taker_fee_percent: self.taker_fee_percent,
            withdrawal_fee_percent: self.withdrawal_fee_percent,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
