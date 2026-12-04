//! Ergonomic builders for the market operations: place, change and cancel a limit order.
//!
//! Each operation has a pure step ([`LimitOrderCreate`], [`LimitOrderCancel`],
//! [`LimitOrderUpdate`]) and a session builder (feature `session`) that fills it and prices it.
//! An order's expiration counts from the head block, so the create and update steps read it
//! through [`NodeReads`].

use std::time::Duration;

use bindings::generated::ids::{AccountId, AssetId, LimitOrderId};
#[cfg(feature = "bitshares7")]
use bindings::generated::operations::LimitOrderUpdateOperation;
use bindings::generated::operations::{LimitOrderCancelOperation, LimitOrderCreateOperation};
use bindings::generated::static_variants::Operation;
use bindings::generated::types::Asset;
#[cfg(feature = "bitshares7")]
use bindings::generated::types::Price;
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;

use crate::ChainApiError;
#[cfg(feature = "session")]
use crate::DatabaseApi;

use super::reads::{BuildError, NodeReads};
use super::transaction::transaction_header;

#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, prepare_operation};

// BitShares 7 limit orders take options (on-fill actions); older chains have plain extensions.
#[cfg(feature = "bitshares7")]
fn no_limit_order_options() -> bindings::generated::types::LimitOrderCreateOperationOptionsType {
    bindings::generated::types::LimitOrderCreateOperationOptionsType { on_fill: None }
}
#[cfg(not(feature = "bitshares7"))]
fn no_limit_order_options() -> Vec<bindings::generated::static_variants::FutureExtensions> {
    Vec::new()
}

/// How long the order rests on the book if not set (the node also caps this).
#[cfg(feature = "session")]
const DEFAULT_ORDER_DURATION: Duration = Duration::from_secs(3600);

/// `limit_order_create`: `seller` offers `amount_to_sell` for at least `min_to_receive`; the order
/// rests on the book `order_duration` after the head block, which [`resolve`](Self::resolve)
/// reads. With `fill_or_kill` an order that does not fill at once is refused. The fee placeholder
/// is in the sold asset.
pub struct LimitOrderCreate {
    pub seller: AccountId,
    pub amount_to_sell: Asset,
    pub min_to_receive: Asset,
    pub fill_or_kill: bool,
    pub order_duration: Duration,
}

impl LimitOrderCreate {
    pub async fn resolve<R: NodeReads>(
        self,
        reads: &mut R,
    ) -> Result<Operation, BuildError<R::Error>> {
        let properties = reads
            .dynamic_global_properties()
            .await
            .map_err(BuildError::Read)?;
        let expiration = transaction_header(&properties, self.order_duration)?.expiration;

        Ok(Operation::limit_order_create(LimitOrderCreateOperation {
            fee: Asset::new(0, self.amount_to_sell.asset_id.clone()),
            seller: self.seller,
            amount_to_sell: self.amount_to_sell,
            min_to_receive: self.min_to_receive,
            expiration,
            fill_or_kill: self.fill_or_kill,
            extensions: no_limit_order_options(),
        }))
    }
}

/// Builder for `limit_order_create`: offer `sell` for at least `receive`.
#[cfg(feature = "session")]
pub struct LimitOrderCreateRequest<'session> {
    session: &'session mut GrapheneSession,
    seller: String,
    sell: Option<(i64, String)>,
    receive: Option<(i64, String)>,
    fill_or_kill: bool,
    order_duration: Duration,
}

#[cfg(feature = "session")]
impl<'session> LimitOrderCreateRequest<'session> {
    pub(super) fn new(session: &'session mut GrapheneSession, seller: impl Into<String>) -> Self {
        Self {
            session,
            seller: seller.into(),
            sell: None,
            receive: None,
            fill_or_kill: false,
            order_duration: DEFAULT_ORDER_DURATION,
        }
    }

    /// What you put up: raw `amount` of asset id `asset_id` (e.g. `1.3.0`).
    pub fn sell(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.sell = Some((amount, asset_id.into()));
        self
    }

    /// The minimum you accept in return: raw `amount` of asset id `asset_id`.
    pub fn receive(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.receive = Some((amount, asset_id.into()));
        self
    }

    /// Cancel instead of resting if it can't fill fully right away.
    pub fn fill_or_kill(mut self, fill_or_kill: bool) -> Self {
        self.fill_or_kill = fill_or_kill;
        self
    }

    /// How long the order may rest on the book (default one hour).
    pub fn order_duration(mut self, order_duration: Duration) -> Self {
        self.order_duration = order_duration;
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (sell_amount, sell_asset) = self
            .sell
            .ok_or(ChainApiError::MissingTransferField { field: "sell" })?;
        let (receive_amount, receive_asset) = self
            .receive
            .ok_or(ChainApiError::MissingTransferField { field: "receive" })?;

        let order = LimitOrderCreate {
            seller: AccountId(self.seller),
            amount_to_sell: Asset::new(sell_amount, AssetId(sell_asset)),
            min_to_receive: Asset::new(receive_amount, AssetId(receive_asset)),
            fill_or_kill: self.fill_or_kill,
            order_duration: self.order_duration,
        };
        let mut database = DatabaseApi {
            session: self.session,
        };
        let operation = order.resolve(&mut database).await?;

        prepare_operation(database.session, operation).await
    }
}

/// `limit_order_cancel`: `fee_paying_account` cancels its resting `order`.
pub struct LimitOrderCancel {
    pub fee_paying_account: AccountId,
    pub order: LimitOrderId,
}

impl LimitOrderCancel {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::limit_order_cancel(LimitOrderCancelOperation {
            fee: Asset::new(0, AssetId("1.3.0".to_string())),
            fee_paying_account: self.fee_paying_account,
            order: self.order,
            extensions: vec![],
        }))
    }
}

/// Builder for `limit_order_cancel`: take an order off the book by its id.
#[cfg(feature = "session")]
pub struct LimitOrderCancelRequest<'session> {
    session: &'session mut GrapheneSession,
    fee_paying_account: String,
    order: String,
}

#[cfg(feature = "session")]
impl<'session> LimitOrderCancelRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        fee_paying_account: impl Into<String>,
        order: impl Into<String>,
    ) -> Self {
        Self {
            session,
            fee_paying_account: fee_paying_account.into(),
            order: order.into(),
        }
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = LimitOrderCancel {
            fee_paying_account: AccountId(self.fee_paying_account),
            order: LimitOrderId(self.order),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `limit_order_update`: `seller` changes its resting `order` in place: a `new_price`, more (or,
/// negative, less) to sell, or a new expiration `new_duration` after the head block, which
/// [`resolve`](Self::resolve) reads only when it is set.
#[cfg(feature = "bitshares7")]
pub struct LimitOrderUpdate {
    pub seller: AccountId,
    pub order: LimitOrderId,
    pub new_price: Option<Price>,
    pub delta_amount_to_sell: Option<Asset>,
    pub new_duration: Option<Duration>,
}

#[cfg(feature = "bitshares7")]
impl LimitOrderUpdate {
    pub async fn resolve<R: NodeReads>(
        self,
        reads: &mut R,
    ) -> Result<Operation, BuildError<R::Error>> {
        let new_expiration = match self.new_duration {
            Some(duration) => {
                let properties = reads
                    .dynamic_global_properties()
                    .await
                    .map_err(BuildError::Read)?;
                Some(transaction_header(&properties, duration)?.expiration)
            }
            None => None,
        };

        Ok(Operation::limit_order_update(LimitOrderUpdateOperation {
            fee: Asset::new(0, AssetId("1.3.0".to_string())),
            seller: self.seller,
            order: self.order,
            new_price: self.new_price,
            delta_amount_to_sell: self.delta_amount_to_sell,
            new_expiration,
            on_fill: None,
            extensions: vec![],
        }))
    }
}

/// Builder for `limit_order_update`: change a resting order without cancelling it.
///
/// Every change is optional, so set only what you want to move: `.new_price(..)` to reprice,
/// `.add_to_sell(..)` / `.remove_from_sell(..)` to grow or shrink the stake, `.extend_by(..)`
/// to push the expiry out. Nothing set means an empty update, which the node will reject, so
/// reach for at least one setter.
#[cfg(feature = "bitshares7")]
#[cfg(feature = "session")]
pub struct LimitOrderUpdateRequest<'session> {
    session: &'session mut GrapheneSession,
    seller: String,
    order: String,
    new_price: Option<((i64, String), (i64, String))>,
    delta_amount_to_sell: Option<(i64, String)>,
    new_duration: Option<Duration>,
}

#[cfg(feature = "bitshares7")]
#[cfg(feature = "session")]
impl<'session> LimitOrderUpdateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        seller: impl Into<String>,
        order: impl Into<String>,
    ) -> Self {
        Self {
            session,
            seller: seller.into(),
            order: order.into(),
            new_price: None,
            delta_amount_to_sell: None,
            new_duration: None,
        }
    }

    /// Reprice the order: `base` is what you give, `quote` what you want, each `(amount, asset_id)`.
    pub fn new_price(
        mut self,
        base_amount: i64,
        base_asset: impl Into<String>,
        quote_amount: i64,
        quote_asset: impl Into<String>,
    ) -> Self {
        self.new_price = Some((
            (base_amount, base_asset.into()),
            (quote_amount, quote_asset.into()),
        ));
        self
    }

    /// Put more on the order: raw `amount` of asset `asset_id` added to what is up for sale.
    pub fn add_to_sell(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.delta_amount_to_sell = Some((amount, asset_id.into()));
        self
    }

    /// Take some back off the order: the delta goes on the wire negative.
    pub fn remove_from_sell(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.delta_amount_to_sell = Some((-amount, asset_id.into()));
        self
    }

    /// Push the expiry out to `duration` measured from the current head block.
    pub fn extend_by(mut self, duration: Duration) -> Self {
        self.new_duration = Some(duration);
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let new_price =
            self.new_price
                .map(|((base_amount, base_asset), (quote_amount, quote_asset))| {
                    Price::new(
                        Asset::new(base_amount, AssetId(base_asset)),
                        Asset::new(quote_amount, AssetId(quote_asset)),
                    )
                });
        let delta_amount_to_sell = self
            .delta_amount_to_sell
            .map(|(amount, asset)| Asset::new(amount, AssetId(asset)));

        let update = LimitOrderUpdate {
            seller: AccountId(self.seller),
            order: LimitOrderId(self.order),
            new_price,
            delta_amount_to_sell,
            new_duration: self.new_duration,
        };
        let mut database = DatabaseApi {
            session: self.session,
        };
        let operation = update.resolve(&mut database).await?;

        prepare_operation(database.session, operation).await
    }
}
