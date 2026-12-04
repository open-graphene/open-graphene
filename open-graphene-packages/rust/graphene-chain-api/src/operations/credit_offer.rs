//! Ergonomic builders for the credit-offer family: a lender posts an `offer` of funds against
//! `acceptable_collateral`, a borrower `accept`s it (opening a `deal`), then `repay`s or tweaks the
//! deal's auto-repay setting.
//!
//! Each operation has a pure step ([`CreditOfferCreate`] and the others) and a session builder
//! (`CreditOfferCreateRequest` and the others, feature `session`) that fills it and prices it.
//! `credit_deal_expired` is a virtual op (the chain emits it when a deal lapses), so it has no
//! builder by design.

use bindings::generated::ids::{AccountId, AssetId, CreditDealId, CreditOfferId};
use bindings::generated::operations::{
    CreditDealRepayOperation, CreditDealUpdateOperation, CreditOfferAcceptOperation,
    CreditOfferCreateOperation, CreditOfferDeleteOperation, CreditOfferUpdateOperation,
};
use bindings::generated::static_variants::Operation;
use std::time::Duration;

use bindings::generated::types::{Asset, CreditOfferAcceptOperationExt, Price};
use open_graphene_core::expiration_from_head_time;

use super::reads::{BuildError, NodeReads, read_head_time};
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;

use crate::ChainApiError;
#[cfg(feature = "session")]
use crate::DatabaseApi;

#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, prepare_operation};

const CORE_ASSET_ID: &str = "1.3.0";

/// Default lifetime a deal may run before it must be repaid (thirty days).
#[cfg(feature = "session")]
const DEFAULT_MAX_DURATION_SECONDS: u32 = 30 * 24 * 60 * 60;

/// How far ahead to auto-disable an offer when the caller does not set a time. The chain caps this
/// at 380 days from the head block, so we sit just under that.
const DEFAULT_AUTO_DISABLE_AHEAD: Duration = Duration::from_secs(364 * 24 * 60 * 60);

fn core_fee() -> Asset {
    Asset::new(0, AssetId(CORE_ASSET_ID.to_string()))
}

/// One accepted-collateral entry: the collateral asset and the price the lender values it at.
#[cfg(feature = "session")]
type CollateralRate = (String, ((i64, String), (i64, String)));

#[cfg(feature = "session")]
fn collateral_to_pairs(rates: Vec<CollateralRate>) -> Vec<(AssetId, Price)> {
    rates
        .into_iter()
        .map(
            |(asset, ((base_amount, base_asset), (quote_amount, quote_asset)))| {
                (
                    AssetId(asset),
                    Price::new(
                        Asset::new(base_amount, AssetId(base_asset)),
                        Asset::new(quote_amount, AssetId(quote_asset)),
                    ),
                )
            },
        )
        .collect()
}

/// The borrowers with their limits in the chain's type of a limit: a bare `i64`, or the
/// `ShareAmount` of bindings that hold an amount inside a list as its own JSON type.
#[cfg(feature = "session")]
fn borrowers_to_ids(borrowers: Vec<(String, i64)>) -> Vec<(AccountId, i64)> {
    borrowers
        .into_iter()
        .map(|(account, limit)| (AccountId(account), limit))
        .collect()
}

/// The borrowers' limits in the limit type of this chain's bindings.
fn borrower_limits<Limit: From<i64>>(borrowers: Vec<(AccountId, i64)>) -> Vec<(AccountId, Limit)> {
    borrowers
        .into_iter()
        .map(|(account, limit)| (account, Limit::from(limit)))
        .collect()
}

/// `credit_offer_create`: `owner_account` offers `balance` of `asset_type` to lend.
///
/// `fee_rate` is in millionths of the borrowed amount (`1000` is 0.1%). `acceptable_collateral`
/// prices each collateral asset; `acceptable_borrowers` limits who may borrow and how much (empty
/// lets anyone). [`resolve`](Self::resolve) reads the head block only when `auto_disable_time` is
/// unset, and then disables the offer 364 days after it.
pub struct CreditOfferCreate {
    pub owner_account: AccountId,
    pub asset_type: AssetId,
    pub balance: i64,
    pub fee_rate: u32,
    pub max_duration_seconds: u32,
    pub min_deal_amount: i64,
    pub enabled: bool,
    pub auto_disable_time: Option<String>,
    pub acceptable_collateral: Vec<(AssetId, Price)>,
    pub acceptable_borrowers: Vec<(AccountId, i64)>,
}

impl CreditOfferCreate {
    pub async fn resolve<R: NodeReads>(
        self,
        reads: &mut R,
    ) -> Result<Operation, BuildError<R::Error>> {
        let auto_disable_time = match self.auto_disable_time {
            Some(time) => time,
            None => {
                let head_time = read_head_time(reads).await?;
                expiration_from_head_time(&head_time, DEFAULT_AUTO_DISABLE_AHEAD)
                    .map_err(ChainApiError::from)?
            }
        };

        Ok(Operation::credit_offer_create(CreditOfferCreateOperation {
            fee: core_fee(),
            owner_account: self.owner_account,
            asset_type: self.asset_type,
            balance: self.balance,
            fee_rate: self.fee_rate,
            max_duration_seconds: self.max_duration_seconds,
            min_deal_amount: self.min_deal_amount,
            enabled: self.enabled,
            auto_disable_time,
            acceptable_collateral: self.acceptable_collateral,
            acceptable_borrowers: borrower_limits(self.acceptable_borrowers),
            extensions: vec![],
        }))
    }
}

/// Builder for `credit_offer_create`: post funds to lend.
///
/// Required: `owner_account`, the `asset_type` to lend and the `balance` to commit. Add at least one
/// `.accept_collateral(..)` so borrowers have something to pledge; the rest take sensible defaults
/// (no fee rate, thirty-day max duration, enabled, auto-disables just under the chain's cap, open to
/// any borrower).
#[cfg(feature = "session")]
pub struct CreditOfferCreateRequest<'session> {
    session: &'session mut GrapheneSession,
    owner_account: String,
    asset_type: String,
    balance: i64,
    fee_rate: u32,
    max_duration_seconds: u32,
    min_deal_amount: i64,
    enabled: bool,
    auto_disable_time: Option<String>,
    acceptable_collateral: Vec<CollateralRate>,
    acceptable_borrowers: Vec<(String, i64)>,
}

#[cfg(feature = "session")]
impl<'session> CreditOfferCreateRequest<'session> {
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
            max_duration_seconds: DEFAULT_MAX_DURATION_SECONDS,
            min_deal_amount: 0,
            enabled: true,
            auto_disable_time: None,
            acceptable_collateral: vec![],
            acceptable_borrowers: vec![],
        }
    }

    /// Interest rate charged on a deal, in millionths (1000000 = 100%).
    pub fn fee_rate(mut self, fee_rate: u32) -> Self {
        self.fee_rate = fee_rate;
        self
    }

    /// Longest a deal opened against this offer may run before repayment is due.
    pub fn max_duration_seconds(mut self, seconds: u32) -> Self {
        self.max_duration_seconds = seconds;
        self
    }

    /// Smallest borrow this offer will accept, in raw units of the lent asset.
    pub fn min_deal_amount(mut self, amount: i64) -> Self {
        self.min_deal_amount = amount;
        self
    }

    /// Whether the offer is open for borrowing.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// When the offer disables itself automatically (defaults to just under the chain's 380-day cap
    /// ahead of the head block). Format: `YYYY-MM-DDThh:mm:ss`.
    pub fn auto_disable_time(mut self, time: impl Into<String>) -> Self {
        self.auto_disable_time = Some(time.into());
        self
    }

    /// Accept `collateral_asset` as collateral, valued at the given price. The price `base` must be
    /// the lent `asset_type` and the `quote` the collateral asset. Call once per asset you take.
    pub fn accept_collateral(
        mut self,
        collateral_asset: impl Into<String>,
        base_amount: i64,
        base_asset: impl Into<String>,
        quote_amount: i64,
        quote_asset: impl Into<String>,
    ) -> Self {
        self.acceptable_collateral.push((
            collateral_asset.into(),
            (
                (base_amount, base_asset.into()),
                (quote_amount, quote_asset.into()),
            ),
        ));
        self
    }

    /// Restrict borrowing to `account`, capped at `max_amount` (omit entirely to allow anyone).
    pub fn accept_borrower(mut self, account: impl Into<String>, max_amount: i64) -> Self {
        self.acceptable_borrowers.push((account.into(), max_amount));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let offer = CreditOfferCreate {
            owner_account: AccountId(self.owner_account),
            asset_type: AssetId(self.asset_type),
            balance: self.balance,
            fee_rate: self.fee_rate,
            max_duration_seconds: self.max_duration_seconds,
            min_deal_amount: self.min_deal_amount,
            enabled: self.enabled,
            auto_disable_time: self.auto_disable_time,
            acceptable_collateral: collateral_to_pairs(self.acceptable_collateral),
            acceptable_borrowers: borrowers_to_ids(self.acceptable_borrowers),
        };
        let mut database = DatabaseApi {
            session: self.session,
        };
        let operation = offer.resolve(&mut database).await?;

        prepare_operation(database.session, operation).await
    }
}

/// `credit_offer_update`: `owner_account` changes the offer `offer_id` in place; a field left
/// unset keeps its value. `delta_amount` adds to (or, negative, takes from) the offer's balance.
pub struct CreditOfferUpdate {
    pub owner_account: AccountId,
    pub offer_id: CreditOfferId,
    pub delta_amount: Option<Asset>,
    pub fee_rate: Option<u32>,
    pub max_duration_seconds: Option<u32>,
    pub min_deal_amount: Option<i64>,
    pub enabled: Option<bool>,
    pub auto_disable_time: Option<String>,
    pub acceptable_collateral: Option<Vec<(AssetId, Price)>>,
    pub acceptable_borrowers: Option<Vec<(AccountId, i64)>>,
}

impl CreditOfferUpdate {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::credit_offer_update(CreditOfferUpdateOperation {
            fee: core_fee(),
            owner_account: self.owner_account,
            offer_id: self.offer_id,
            delta_amount: self.delta_amount,
            fee_rate: self.fee_rate,
            max_duration_seconds: self.max_duration_seconds,
            min_deal_amount: self.min_deal_amount,
            enabled: self.enabled,
            auto_disable_time: self.auto_disable_time,
            acceptable_collateral: self.acceptable_collateral,
            acceptable_borrowers: self.acceptable_borrowers.map(borrower_limits),
            extensions: vec![],
        }))
    }
}

/// Builder for `credit_offer_update`: change a live offer in place.
///
/// Required: `owner_account` and the `offer_id`. Every other field is a partial update; only the
/// setters you call are sent. `.delta_amount(..)` tops up (positive) or withdraws (negative) the
/// committed balance.
#[cfg(feature = "session")]
pub struct CreditOfferUpdateRequest<'session> {
    session: &'session mut GrapheneSession,
    owner_account: String,
    offer_id: String,
    delta_amount: Option<(i64, String)>,
    fee_rate: Option<u32>,
    max_duration_seconds: Option<u32>,
    min_deal_amount: Option<i64>,
    enabled: Option<bool>,
    auto_disable_time: Option<String>,
    acceptable_collateral: Option<Vec<CollateralRate>>,
    acceptable_borrowers: Option<Vec<(String, i64)>>,
}

#[cfg(feature = "session")]
impl<'session> CreditOfferUpdateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        owner_account: impl Into<String>,
        offer_id: impl Into<String>,
    ) -> Self {
        Self {
            session,
            owner_account: owner_account.into(),
            offer_id: offer_id.into(),
            delta_amount: None,
            fee_rate: None,
            max_duration_seconds: None,
            min_deal_amount: None,
            enabled: None,
            auto_disable_time: None,
            acceptable_collateral: None,
            acceptable_borrowers: None,
        }
    }

    /// Top up (positive) or withdraw (negative) committed balance, in raw units of `asset`.
    pub fn delta_amount(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.delta_amount = Some((amount, asset.into()));
        self
    }

    /// New interest rate, in millionths.
    pub fn fee_rate(mut self, fee_rate: u32) -> Self {
        self.fee_rate = Some(fee_rate);
        self
    }

    /// New maximum deal duration.
    pub fn max_duration_seconds(mut self, seconds: u32) -> Self {
        self.max_duration_seconds = Some(seconds);
        self
    }

    /// New minimum borrow.
    pub fn min_deal_amount(mut self, amount: i64) -> Self {
        self.min_deal_amount = Some(amount);
        self
    }

    /// Enable or disable the offer.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = Some(enabled);
        self
    }

    /// New auto-disable time.
    pub fn auto_disable_time(mut self, time: impl Into<String>) -> Self {
        self.auto_disable_time = Some(time.into());
        self
    }

    /// Replace the accepted-collateral set; call once per asset you want in the new set.
    pub fn accept_collateral(
        mut self,
        collateral_asset: impl Into<String>,
        base_amount: i64,
        base_asset: impl Into<String>,
        quote_amount: i64,
        quote_asset: impl Into<String>,
    ) -> Self {
        self.acceptable_collateral
            .get_or_insert_with(Vec::new)
            .push((
                collateral_asset.into(),
                (
                    (base_amount, base_asset.into()),
                    (quote_amount, quote_asset.into()),
                ),
            ));
        self
    }

    /// Replace the borrower whitelist; call once per allowed borrower.
    pub fn accept_borrower(mut self, account: impl Into<String>, max_amount: i64) -> Self {
        self.acceptable_borrowers
            .get_or_insert_with(Vec::new)
            .push((account.into(), max_amount));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = CreditOfferUpdate {
            owner_account: AccountId(self.owner_account),
            offer_id: CreditOfferId(self.offer_id),
            delta_amount: self
                .delta_amount
                .map(|(amount, asset)| Asset::new(amount, AssetId(asset))),
            fee_rate: self.fee_rate,
            max_duration_seconds: self.max_duration_seconds,
            min_deal_amount: self.min_deal_amount,
            enabled: self.enabled,
            auto_disable_time: self.auto_disable_time,
            acceptable_collateral: self.acceptable_collateral.map(collateral_to_pairs),
            acceptable_borrowers: self.acceptable_borrowers.map(borrowers_to_ids),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `credit_offer_delete`: `owner_account` withdraws the offer `offer_id`.
pub struct CreditOfferDelete {
    pub owner_account: AccountId,
    pub offer_id: CreditOfferId,
}

impl CreditOfferDelete {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::credit_offer_delete(CreditOfferDeleteOperation {
            fee: core_fee(),
            owner_account: self.owner_account,
            offer_id: self.offer_id,
            extensions: vec![],
        }))
    }
}

/// Builder for `credit_offer_delete`: withdraw an offer and reclaim its remaining balance.
#[cfg(feature = "session")]
pub struct CreditOfferDeleteRequest<'session> {
    session: &'session mut GrapheneSession,
    owner_account: String,
    offer_id: String,
}

#[cfg(feature = "session")]
impl<'session> CreditOfferDeleteRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        owner_account: impl Into<String>,
        offer_id: impl Into<String>,
    ) -> Self {
        Self {
            session,
            owner_account: owner_account.into(),
            offer_id: offer_id.into(),
        }
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = CreditOfferDelete {
            owner_account: AccountId(self.owner_account),
            offer_id: CreditOfferId(self.offer_id),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `credit_offer_accept`: `borrower` takes `borrow_amount` from the offer `offer_id` against
/// `collateral`, refusing a fee rate above `max_fee_rate` or a term under
/// `min_duration_seconds`. `auto_repay` is the deal's repayment mode (`0` none).
pub struct CreditOfferAccept {
    pub borrower: AccountId,
    pub offer_id: CreditOfferId,
    pub borrow_amount: Asset,
    pub collateral: Asset,
    pub max_fee_rate: u32,
    pub min_duration_seconds: u32,
    pub auto_repay: Option<u8>,
}

impl CreditOfferAccept {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::credit_offer_accept(CreditOfferAcceptOperation {
            fee: core_fee(),
            borrower: self.borrower,
            offer_id: self.offer_id,
            borrow_amount: self.borrow_amount,
            collateral: self.collateral,
            max_fee_rate: self.max_fee_rate,
            min_duration_seconds: self.min_duration_seconds,
            extensions: CreditOfferAcceptOperationExt {
                auto_repay: self.auto_repay,
            },
        }))
    }
}

/// Builder for `credit_offer_accept`: borrow against an offer, opening a deal.
///
/// Required: the `borrower`, the `offer_id`, the `.borrow(..)` amount and the `.collateral(..)` to
/// pledge. `.max_fee_rate(..)` and `.min_duration_seconds(..)` guard against an offer that changed
/// under you; `.auto_repay(..)` sets how the resulting deal repays.
#[cfg(feature = "session")]
pub struct CreditOfferAcceptRequest<'session> {
    session: &'session mut GrapheneSession,
    borrower: String,
    offer_id: String,
    borrow_amount: Option<(i64, String)>,
    collateral: Option<(i64, String)>,
    max_fee_rate: u32,
    min_duration_seconds: u32,
    auto_repay: Option<u8>,
}

#[cfg(feature = "session")]
impl<'session> CreditOfferAcceptRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        borrower: impl Into<String>,
        offer_id: impl Into<String>,
    ) -> Self {
        Self {
            session,
            borrower: borrower.into(),
            offer_id: offer_id.into(),
            borrow_amount: None,
            collateral: None,
            max_fee_rate: u32::MAX,
            min_duration_seconds: 0,
            auto_repay: None,
        }
    }

    /// How much to borrow, in raw units of the offer's lent asset.
    pub fn borrow(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.borrow_amount = Some((amount, asset.into()));
        self
    }

    /// How much collateral to pledge, in raw units of `asset`.
    pub fn collateral(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.collateral = Some((amount, asset.into()));
        self
    }

    /// Reject the deal if the offer's interest rate exceeds this (millionths; defaults to no cap).
    pub fn max_fee_rate(mut self, max_fee_rate: u32) -> Self {
        self.max_fee_rate = max_fee_rate;
        self
    }

    /// Reject the deal if its allowed duration is shorter than this many seconds.
    pub fn min_duration_seconds(mut self, seconds: u32) -> Self {
        self.min_duration_seconds = seconds;
        self
    }

    /// How the deal repays automatically (0 disabled, 1 from balance, 2 from collateral).
    pub fn auto_repay(mut self, auto_repay: u8) -> Self {
        self.auto_repay = Some(auto_repay);
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (borrow_amount, borrow_asset) =
            self.borrow_amount
                .ok_or(ChainApiError::MissingTransferField {
                    field: "borrow_amount",
                })?;
        let (collateral_amount, collateral_asset) =
            self.collateral.ok_or(ChainApiError::MissingTransferField {
                field: "collateral",
            })?;
        let operation = CreditOfferAccept {
            borrower: AccountId(self.borrower),
            offer_id: CreditOfferId(self.offer_id),
            borrow_amount: Asset::new(borrow_amount, AssetId(borrow_asset)),
            collateral: Asset::new(collateral_amount, AssetId(collateral_asset)),
            max_fee_rate: self.max_fee_rate,
            min_duration_seconds: self.min_duration_seconds,
            auto_repay: self.auto_repay,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `credit_deal_repay`: `account` repays `repay_amount` of the deal `deal_id` and pays its
/// `credit_fee`.
pub struct CreditDealRepay {
    pub account: AccountId,
    pub deal_id: CreditDealId,
    pub repay_amount: Asset,
    pub credit_fee: Asset,
}

impl CreditDealRepay {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::credit_deal_repay(CreditDealRepayOperation {
            fee: core_fee(),
            account: self.account,
            deal_id: self.deal_id,
            repay_amount: self.repay_amount,
            credit_fee: self.credit_fee,
            extensions: vec![],
        }))
    }
}

/// Builder for `credit_deal_repay`: pay back a deal (in part or full) plus its credit fee.
///
/// Required: the `account`, the `deal_id`, the `.repay(..)` amount and the `.credit_fee(..)` owed.
#[cfg(feature = "session")]
pub struct CreditDealRepayRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    deal_id: String,
    repay_amount: Option<(i64, String)>,
    credit_fee: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> CreditDealRepayRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        deal_id: impl Into<String>,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            deal_id: deal_id.into(),
            repay_amount: None,
            credit_fee: None,
        }
    }

    /// How much principal to repay, in raw units of `asset`.
    pub fn repay(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.repay_amount = Some((amount, asset.into()));
        self
    }

    /// The credit fee owed on this repayment, in raw units of `asset`.
    pub fn credit_fee(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.credit_fee = Some((amount, asset.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (repay_amount, repay_asset) =
            self.repay_amount
                .ok_or(ChainApiError::MissingTransferField {
                    field: "repay_amount",
                })?;
        let (fee_amount, fee_asset) =
            self.credit_fee.ok_or(ChainApiError::MissingTransferField {
                field: "credit_fee",
            })?;
        let operation = CreditDealRepay {
            account: AccountId(self.account),
            deal_id: CreditDealId(self.deal_id),
            repay_amount: Asset::new(repay_amount, AssetId(repay_asset)),
            credit_fee: Asset::new(fee_amount, AssetId(fee_asset)),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `credit_deal_update`: `account` sets the repayment mode of the deal `deal_id`.
pub struct CreditDealUpdate {
    pub account: AccountId,
    pub deal_id: CreditDealId,
    pub auto_repay: u8,
}

impl CreditDealUpdate {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::credit_deal_update(CreditDealUpdateOperation {
            fee: core_fee(),
            account: self.account,
            deal_id: self.deal_id,
            auto_repay: self.auto_repay,
            extensions: vec![],
        }))
    }
}

/// Builder for `credit_deal_update`: change a deal's auto-repay mode
/// (0 disabled, 1 from balance, 2 from collateral).
#[cfg(feature = "session")]
pub struct CreditDealUpdateRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    deal_id: String,
    auto_repay: u8,
}

#[cfg(feature = "session")]
impl<'session> CreditDealUpdateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        deal_id: impl Into<String>,
        auto_repay: u8,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            deal_id: deal_id.into(),
            auto_repay,
        }
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = CreditDealUpdate {
            account: AccountId(self.account),
            deal_id: CreditDealId(self.deal_id),
            auto_repay: self.auto_repay,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
