//! Ergonomic builders for the SameT-fund family: a lender posts a fund, and a borrower takes a
//! flash loan that must be repaid inside the same transaction.
//!
//! Each operation has a pure step ([`SametFundCreate`] and the others) and a session builder
//! (`SametFundCreateRequest` and the others, feature `session`) that fills it and prices it.
//! `borrow` and `repay` only validate as a pair in one transaction: build both pure steps and put
//! them into one transaction yourself.

use bindings::generated::ids::{AccountId, AssetId, SametFundId};
use bindings::generated::operations::{
    SametFundBorrowOperation, SametFundCreateOperation, SametFundDeleteOperation,
    SametFundRepayOperation, SametFundUpdateOperation,
};
use bindings::generated::static_variants::Operation;
use bindings::generated::types::Asset;
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;

use crate::ChainApiError;

#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, prepare_operation};

const CORE_ASSET_ID: &str = "1.3.0";

fn core_fee() -> Asset {
    Asset::new(0, AssetId(CORE_ASSET_ID.to_string()))
}

/// `samet_fund_create`: `owner_account` commits `balance` of `asset_type` for flash loans at
/// `fee_rate` millionths.
pub struct SametFundCreate {
    pub owner_account: AccountId,
    pub asset_type: AssetId,
    pub balance: i64,
    pub fee_rate: u32,
}

impl SametFundCreate {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::samet_fund_create(SametFundCreateOperation {
            fee: core_fee(),
            owner_account: self.owner_account,
            asset_type: self.asset_type,
            balance: self.balance,
            fee_rate: self.fee_rate,
            extensions: vec![],
        }))
    }
}

/// Builder for `samet_fund_create`: post funds for flash-loan borrowing.
///
/// Required: `owner_account`, the `asset_type` to lend and the `balance` to commit. `.fee_rate(..)`
/// sets the flash-loan fee (defaults to none).
#[cfg(feature = "session")]
pub struct SametFundCreateRequest<'session> {
    session: &'session mut GrapheneSession,
    owner_account: String,
    asset_type: String,
    balance: i64,
    fee_rate: u32,
}

#[cfg(feature = "session")]
impl<'session> SametFundCreateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        owner_account: impl Into<String>,
        asset_type: impl Into<String>,
        balance: i64,
    ) -> Self {
        Self {
            session,
            owner_account: owner_account.into(),
            asset_type: asset_type.into(),
            balance,
            fee_rate: 0,
        }
    }

    /// Flash-loan fee charged on a borrow, in millionths (1000000 = 100%).
    pub fn fee_rate(mut self, fee_rate: u32) -> Self {
        self.fee_rate = fee_rate;
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = SametFundCreate {
            owner_account: AccountId(self.owner_account),
            asset_type: AssetId(self.asset_type),
            balance: self.balance,
            fee_rate: self.fee_rate,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `samet_fund_update`: `owner_account` adds to (or, negative, takes from) its fund `fund_id`
/// or changes its fee rate; an unset field keeps its value.
pub struct SametFundUpdate {
    pub owner_account: AccountId,
    pub fund_id: SametFundId,
    pub delta_amount: Option<Asset>,
    pub new_fee_rate: Option<u32>,
}

impl SametFundUpdate {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::samet_fund_update(SametFundUpdateOperation {
            fee: core_fee(),
            owner_account: self.owner_account,
            fund_id: self.fund_id,
            delta_amount: self.delta_amount,
            new_fee_rate: self.new_fee_rate,
            extensions: vec![],
        }))
    }
}

/// Builder for `samet_fund_update`: change a live fund in place.
///
/// Required: `owner_account` and the `fund_id`. `.delta_amount(..)` tops up (positive) or withdraws
/// (negative) the committed balance; `.fee_rate(..)` changes the flash-loan fee. Both are partial.
#[cfg(feature = "session")]
pub struct SametFundUpdateRequest<'session> {
    session: &'session mut GrapheneSession,
    owner_account: String,
    fund_id: String,
    delta_amount: Option<(i64, String)>,
    new_fee_rate: Option<u32>,
}

#[cfg(feature = "session")]
impl<'session> SametFundUpdateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        owner_account: impl Into<String>,
        fund_id: impl Into<String>,
    ) -> Self {
        Self {
            session,
            owner_account: owner_account.into(),
            fund_id: fund_id.into(),
            delta_amount: None,
            new_fee_rate: None,
        }
    }

    /// Top up (positive) or withdraw (negative) committed balance, in raw units of `asset`.
    pub fn delta_amount(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.delta_amount = Some((amount, asset.into()));
        self
    }

    /// New flash-loan fee, in millionths.
    pub fn fee_rate(mut self, fee_rate: u32) -> Self {
        self.new_fee_rate = Some(fee_rate);
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = SametFundUpdate {
            owner_account: AccountId(self.owner_account),
            fund_id: SametFundId(self.fund_id),
            delta_amount: self
                .delta_amount
                .map(|(amount, asset)| Asset::new(amount, AssetId(asset))),
            new_fee_rate: self.new_fee_rate,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `samet_fund_delete`: `owner_account` closes its fund `fund_id`.
pub struct SametFundDelete {
    pub owner_account: AccountId,
    pub fund_id: SametFundId,
}

impl SametFundDelete {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::samet_fund_delete(SametFundDeleteOperation {
            fee: core_fee(),
            owner_account: self.owner_account,
            fund_id: self.fund_id,
            extensions: vec![],
        }))
    }
}

/// Builder for `samet_fund_delete`: withdraw a fund and reclaim its balance.
#[cfg(feature = "session")]
pub struct SametFundDeleteRequest<'session> {
    session: &'session mut GrapheneSession,
    owner_account: String,
    fund_id: String,
}

#[cfg(feature = "session")]
impl<'session> SametFundDeleteRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        owner_account: impl Into<String>,
        fund_id: impl Into<String>,
    ) -> Self {
        Self {
            session,
            owner_account: owner_account.into(),
            fund_id: fund_id.into(),
        }
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = SametFundDelete {
            owner_account: AccountId(self.owner_account),
            fund_id: SametFundId(self.fund_id),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `samet_fund_borrow`: `borrower` takes `borrow_amount` from the fund `fund_id`, to repay in the
/// same transaction.
pub struct SametFundBorrow {
    pub borrower: AccountId,
    pub fund_id: SametFundId,
    pub borrow_amount: Asset,
}

impl SametFundBorrow {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::samet_fund_borrow(SametFundBorrowOperation {
            fee: core_fee(),
            borrower: self.borrower,
            fund_id: self.fund_id,
            borrow_amount: self.borrow_amount,
            extensions: vec![],
        }))
    }
}

/// Builder for `samet_fund_borrow`: take a flash loan from a fund.
///
/// Required: the `borrower`, the `fund_id` and the `.amount(..)` to borrow. The loan must be repaid
/// with a `samet_fund_repay` in the **same transaction**, so compose both into one
/// [`TransactionBuilder`](super::transaction::TransactionBuilder) rather than broadcasting alone.
#[cfg(feature = "session")]
pub struct SametFundBorrowRequest<'session> {
    session: &'session mut GrapheneSession,
    borrower: String,
    fund_id: String,
    borrow_amount: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> SametFundBorrowRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        borrower: impl Into<String>,
        fund_id: impl Into<String>,
    ) -> Self {
        Self {
            session,
            borrower: borrower.into(),
            fund_id: fund_id.into(),
            borrow_amount: None,
        }
    }

    /// How much to borrow, in raw units of the fund's asset.
    pub fn amount(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.borrow_amount = Some((amount, asset.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset) = self
            .borrow_amount
            .ok_or(ChainApiError::MissingTransferField {
                field: "borrow_amount",
            })?;
        let operation = SametFundBorrow {
            borrower: AccountId(self.borrower),
            fund_id: SametFundId(self.fund_id),
            borrow_amount: Asset::new(amount, AssetId(asset)),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `samet_fund_repay`: `account` repays `repay_amount` to the fund `fund_id` with its
/// `fund_fee`.
pub struct SametFundRepay {
    pub account: AccountId,
    pub fund_id: SametFundId,
    pub repay_amount: Asset,
    pub fund_fee: Asset,
}

impl SametFundRepay {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::samet_fund_repay(SametFundRepayOperation {
            fee: core_fee(),
            account: self.account,
            fund_id: self.fund_id,
            repay_amount: self.repay_amount,
            fund_fee: self.fund_fee,
            extensions: vec![],
        }))
    }
}

/// Builder for `samet_fund_repay`: repay a flash loan plus its fund fee.
///
/// Required: the `account`, the `fund_id`, the `.repay(..)` amount and the `.fund_fee(..)` owed.
/// Pair this with `samet_fund_borrow` in the same transaction.
#[cfg(feature = "session")]
pub struct SametFundRepayRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    fund_id: String,
    repay_amount: Option<(i64, String)>,
    fund_fee: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> SametFundRepayRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        fund_id: impl Into<String>,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            fund_id: fund_id.into(),
            repay_amount: None,
            fund_fee: None,
        }
    }

    /// How much principal to repay, in raw units of `asset`.
    pub fn repay(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.repay_amount = Some((amount, asset.into()));
        self
    }

    /// The fund fee owed on this loan, in raw units of `asset`.
    pub fn fund_fee(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.fund_fee = Some((amount, asset.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (repay_amount, repay_asset) =
            self.repay_amount
                .ok_or(ChainApiError::MissingTransferField {
                    field: "repay_amount",
                })?;
        let (fee_amount, fee_asset) = self
            .fund_fee
            .ok_or(ChainApiError::MissingTransferField { field: "fund_fee" })?;
        let operation = SametFundRepay {
            account: AccountId(self.account),
            fund_id: SametFundId(self.fund_id),
            repay_amount: Asset::new(repay_amount, AssetId(repay_asset)),
            fund_fee: Asset::new(fee_amount, AssetId(fee_asset)),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
