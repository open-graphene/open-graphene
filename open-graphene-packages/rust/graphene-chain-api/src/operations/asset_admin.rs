//! Ergonomic builders for the rest of the asset operations: lifecycle (`create`, `update_issuer`),
//! fee pool (`fund_fee_pool`, `claim_pool`, `claim_fees`) and the market-pegged-asset family
//! (`settle`, `global_settle`, `update_feed_producers`, `publish_feed`, `update_bitasset`).
//!
//! Each operation has a pure step ([`AssetCreate`] and the others) and a session builder
//! (`AssetCreateRequest`, feature `session`) that fills it and prices it. The MPA family is only
//! meaningful on a chain with bitassets; on other chains the node parses and prices these ops but
//! has no market-pegged asset to apply them to.

use bindings::generated::ids::{AccountId, AssetId};
use bindings::generated::operations::{
    AssetClaimFeesOperation, AssetClaimPoolOperation, AssetCreateOperation,
    AssetFundFeePoolOperation, AssetGlobalSettleOperation, AssetPublishFeedOperation,
    AssetSettleOperation, AssetUpdateBitassetOperation, AssetUpdateFeedProducersOperation,
    AssetUpdateIssuerOperation, OverrideTransferOperation,
};
use bindings::generated::static_variants::Operation;
use bindings::generated::types::{
    AdditionalAssetOptions, Asset, AssetClaimFeesOperationAdditionalOptionsType, AssetOptions,
    AssetPublishFeedOperationExt, BitassetOptions, BitassetOptionsExt, MemoData, Price, PriceFeed,
};
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;

use crate::ChainApiError;

#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, prepare_operation};

const CORE_ASSET_ID: &str = "1.3.0";

fn core_fee() -> Asset {
    Asset::new(0, AssetId(CORE_ASSET_ID.to_string()))
}

/// `asset_create`: `issuer` registers a user-issued asset `symbol` with `precision` decimals.
///
/// The asset has no market fee cap, no permissions or flags and a 1:1 core exchange rate.
/// Bitasset (market-pegged) creation is out of scope here.
pub struct AssetCreate {
    pub issuer: AccountId,
    pub symbol: String,
    pub precision: u8,
    /// Cap on total supply, in raw units.
    pub max_supply: i64,
    /// Market fee in hundredths of a percent.
    pub market_fee_percent: u16,
    pub description: String,
}

impl AssetCreate {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        let core = || Asset::new(1, AssetId(CORE_ASSET_ID.to_string()));

        Ok(Operation::asset_create(AssetCreateOperation {
            fee: core_fee(),
            issuer: self.issuer,
            symbol: self.symbol,
            precision: self.precision,
            common_options: AssetOptions {
                max_supply: self.max_supply,
                market_fee_percent: self.market_fee_percent,
                max_market_fee: 0,
                issuer_permissions: 0,
                flags: 0,
                // base = tworzony asset (placeholder 1.3.1, nadpisywany przez ewaluator na next_asset_id),
                // quote = core. Graphene wymaga base.asset_id != quote.asset_id i jedna strona = core.
                core_exchange_rate: Price::new(Asset::new(1, AssetId("1.3.1".to_string())), core()),
                whitelist_authorities: vec![],
                blacklist_authorities: vec![],
                whitelist_markets: vec![],
                blacklist_markets: vec![],
                description: self.description,
                extensions: AdditionalAssetOptions {
                    reward_percent: None,
                    whitelist_market_fee_sharing: None,
                    taker_fee_percent: None,
                },
            },
            bitasset_opts: None,
            is_prediction_market: false,
            extensions: vec![],
        }))
    }
}

/// Builder for `asset_create`: register a new user-issued asset.
///
/// Sensible defaults (no market fee, permissive supply, 1:1 core exchange rate); set the few fields
/// you care about. Bitasset (market-pegged) creation is out of scope here.
#[cfg(feature = "session")]
pub struct AssetCreateRequest<'session> {
    session: &'session mut GrapheneSession,
    issuer: String,
    symbol: String,
    precision: u8,
    max_supply: i64,
    market_fee_percent: u16,
    description: String,
}

#[cfg(feature = "session")]
impl<'session> AssetCreateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        issuer: impl Into<String>,
        symbol: impl Into<String>,
        precision: u8,
    ) -> Self {
        Self {
            session,
            issuer: issuer.into(),
            symbol: symbol.into(),
            precision,
            max_supply: 1_000_000_000_000_000,
            market_fee_percent: 0,
            description: String::new(),
        }
    }

    /// Cap on total supply, in raw units (default very large).
    pub fn max_supply(mut self, max_supply: i64) -> Self {
        self.max_supply = max_supply;
        self
    }

    /// Market fee in hundredths of a percent.
    pub fn market_fee_percent(mut self, market_fee_percent: u16) -> Self {
        self.market_fee_percent = market_fee_percent;
        self
    }

    /// Free-text description.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = AssetCreate {
            issuer: AccountId(self.issuer),
            symbol: self.symbol,
            precision: self.precision,
            max_supply: self.max_supply,
            market_fee_percent: self.market_fee_percent,
            description: self.description,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `asset_update_issuer`: `issuer` hands `asset` to `new_issuer`.
pub struct AssetUpdateIssuer {
    pub issuer: AccountId,
    pub asset: AssetId,
    pub new_issuer: AccountId,
}

impl AssetUpdateIssuer {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::asset_update_issuer(AssetUpdateIssuerOperation {
            fee: core_fee(),
            issuer: self.issuer,
            asset_to_update: self.asset,
            new_issuer: self.new_issuer,
            extensions: vec![],
        }))
    }
}

/// Builder for `asset_update_issuer`: hand a user asset to a new issuer.
#[cfg(feature = "session")]
pub struct AssetUpdateIssuerRequest<'session> {
    session: &'session mut GrapheneSession,
    issuer: String,
    asset: String,
    new_issuer: String,
}

#[cfg(feature = "session")]
impl<'session> AssetUpdateIssuerRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        issuer: impl Into<String>,
        asset: impl Into<String>,
        new_issuer: impl Into<String>,
    ) -> Self {
        Self {
            session,
            issuer: issuer.into(),
            asset: asset.into(),
            new_issuer: new_issuer.into(),
        }
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = AssetUpdateIssuer {
            issuer: AccountId(self.issuer),
            asset: AssetId(self.asset),
            new_issuer: AccountId(self.new_issuer),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `asset_fund_fee_pool`: `from_account` adds `amount` raw units of the core asset to the fee
/// pool of `asset`.
pub struct AssetFundFeePool {
    pub from_account: AccountId,
    pub asset: AssetId,
    pub amount: i64,
}

impl AssetFundFeePool {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::asset_fund_fee_pool(AssetFundFeePoolOperation {
            fee: core_fee(),
            from_account: self.from_account,
            asset_id: self.asset,
            amount: self.amount,
            extensions: vec![],
        }))
    }
}

/// Builder for `asset_fund_fee_pool`: top up an asset's fee pool with core asset.
#[cfg(feature = "session")]
pub struct AssetFundFeePoolRequest<'session> {
    session: &'session mut GrapheneSession,
    from_account: String,
    asset: String,
    amount: i64,
}

#[cfg(feature = "session")]
impl<'session> AssetFundFeePoolRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        from_account: impl Into<String>,
        asset: impl Into<String>,
        amount: i64,
    ) -> Self {
        Self {
            session,
            from_account: from_account.into(),
            asset: asset.into(),
            amount,
        }
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = AssetFundFeePool {
            from_account: AccountId(self.from_account),
            asset: AssetId(self.asset),
            amount: self.amount,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `asset_claim_pool`: `issuer` takes `amount` raw units of the core asset back from the fee
/// pool of `asset`.
pub struct AssetClaimPool {
    pub issuer: AccountId,
    pub asset: AssetId,
    pub amount: i64,
}

impl AssetClaimPool {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::asset_claim_pool(AssetClaimPoolOperation {
            fee: core_fee(),
            issuer: self.issuer,
            asset_id: self.asset,
            amount_to_claim: Asset::new(self.amount, AssetId(CORE_ASSET_ID.to_string())),
            extensions: vec![],
        }))
    }
}

/// Builder for `asset_claim_pool`: reclaim core asset from an asset's fee pool.
#[cfg(feature = "session")]
pub struct AssetClaimPoolRequest<'session> {
    session: &'session mut GrapheneSession,
    issuer: String,
    asset: String,
    amount: i64,
}

#[cfg(feature = "session")]
impl<'session> AssetClaimPoolRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        issuer: impl Into<String>,
        asset: impl Into<String>,
        amount: i64,
    ) -> Self {
        Self {
            session,
            issuer: issuer.into(),
            asset: asset.into(),
            amount,
        }
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = AssetClaimPool {
            issuer: AccountId(self.issuer),
            asset: AssetId(self.asset),
            amount: self.amount,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `asset_claim_fees`: `issuer` claims `amount` of the market fees its asset collected.
pub struct AssetClaimFees {
    pub issuer: AccountId,
    pub amount: Asset,
}

impl AssetClaimFees {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::asset_claim_fees(AssetClaimFeesOperation {
            fee: core_fee(),
            issuer: self.issuer,
            amount_to_claim: self.amount,
            extensions: AssetClaimFeesOperationAdditionalOptionsType {
                claim_from_asset_id: None,
            },
        }))
    }
}

/// Builder for `asset_claim_fees`: the issuer collects accumulated market fees.
#[cfg(feature = "session")]
pub struct AssetClaimFeesRequest<'session> {
    session: &'session mut GrapheneSession,
    issuer: String,
    amount: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> AssetClaimFeesRequest<'session> {
    pub(super) fn new(session: &'session mut GrapheneSession, issuer: impl Into<String>) -> Self {
        Self {
            session,
            issuer: issuer.into(),
            amount: None,
        }
    }

    /// How much to claim: raw `amount` of asset `asset_id`.
    pub fn amount(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.amount = Some((amount, asset_id.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset) = self
            .amount
            .ok_or(ChainApiError::MissingTransferField { field: "amount" })?;
        let operation = AssetClaimFees {
            issuer: AccountId(self.issuer),
            amount: Asset::new(amount, AssetId(asset)),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `asset_settle`: `account` asks to settle `amount` of a market-pegged asset.
pub struct AssetSettle {
    pub account: AccountId,
    pub amount: Asset,
}

impl AssetSettle {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::asset_settle(AssetSettleOperation {
            fee: core_fee(),
            account: self.account,
            amount: self.amount,
            extensions: vec![],
        }))
    }
}

/// Builder for `asset_settle`: settle a market-pegged asset for its backing collateral.
#[cfg(feature = "session")]
pub struct AssetSettleRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    amount: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> AssetSettleRequest<'session> {
    pub(super) fn new(session: &'session mut GrapheneSession, account: impl Into<String>) -> Self {
        Self {
            session,
            account: account.into(),
            amount: None,
        }
    }

    /// How much to settle: raw `amount` of the market-pegged asset `asset_id`.
    pub fn amount(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.amount = Some((amount, asset_id.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset) = self
            .amount
            .ok_or(ChainApiError::MissingTransferField { field: "amount" })?;
        let operation = AssetSettle {
            account: AccountId(self.account),
            amount: Asset::new(amount, AssetId(asset)),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `asset_global_settle`: `issuer` settles every position of `asset` at `settle_price`.
pub struct AssetGlobalSettle {
    pub issuer: AccountId,
    pub asset: AssetId,
    pub settle_price: Price,
}

impl AssetGlobalSettle {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::asset_global_settle(AssetGlobalSettleOperation {
            fee: core_fee(),
            issuer: self.issuer,
            asset_to_settle: self.asset,
            settle_price: self.settle_price,
            extensions: vec![],
        }))
    }
}

/// Builder for `asset_global_settle`: the issuer settles a whole market-pegged asset at a price.
#[cfg(feature = "session")]
pub struct AssetGlobalSettleRequest<'session> {
    session: &'session mut GrapheneSession,
    issuer: String,
    asset: String,
    settle_price: Option<((i64, String), (i64, String))>,
}

#[cfg(feature = "session")]
impl<'session> AssetGlobalSettleRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        issuer: impl Into<String>,
        asset: impl Into<String>,
    ) -> Self {
        Self {
            session,
            issuer: issuer.into(),
            asset: asset.into(),
            settle_price: None,
        }
    }

    /// The settlement price as `base` per `quote`, each `(amount, asset_id)`.
    pub fn settle_price(
        mut self,
        base_amount: i64,
        base_asset: impl Into<String>,
        quote_amount: i64,
        quote_asset: impl Into<String>,
    ) -> Self {
        self.settle_price = Some((
            (base_amount, base_asset.into()),
            (quote_amount, quote_asset.into()),
        ));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let ((base_amount, base_asset), (quote_amount, quote_asset)) =
            self.settle_price
                .ok_or(ChainApiError::MissingTransferField {
                    field: "settle_price",
                })?;
        let operation = AssetGlobalSettle {
            issuer: AccountId(self.issuer),
            asset: AssetId(self.asset),
            settle_price: Price::new(
                Asset::new(base_amount, AssetId(base_asset)),
                Asset::new(quote_amount, AssetId(quote_asset)),
            ),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `asset_update_feed_producers`: `issuer` replaces the accounts that publish price feeds for
/// `asset` with `producers`.
pub struct AssetUpdateFeedProducers {
    pub issuer: AccountId,
    pub asset: AssetId,
    pub producers: Vec<AccountId>,
}

impl AssetUpdateFeedProducers {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::asset_update_feed_producers(
            AssetUpdateFeedProducersOperation {
                fee: core_fee(),
                issuer: self.issuer,
                asset_to_update: self.asset,
                new_feed_producers: self.producers,
                extensions: vec![],
            },
        ))
    }
}

/// Builder for `asset_update_feed_producers`: set who may publish price feeds for an asset.
#[cfg(feature = "session")]
pub struct AssetUpdateFeedProducersRequest<'session> {
    session: &'session mut GrapheneSession,
    issuer: String,
    asset: String,
    producers: Vec<String>,
}

#[cfg(feature = "session")]
impl<'session> AssetUpdateFeedProducersRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        issuer: impl Into<String>,
        asset: impl Into<String>,
    ) -> Self {
        Self {
            session,
            issuer: issuer.into(),
            asset: asset.into(),
            producers: vec![],
        }
    }

    /// The set of accounts allowed to publish feeds.
    pub fn producers<I, S>(mut self, producers: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.producers = producers.into_iter().map(Into::into).collect();
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = AssetUpdateFeedProducers {
            issuer: AccountId(self.issuer),
            asset: AssetId(self.asset),
            producers: self.producers.into_iter().map(AccountId).collect(),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `asset_publish_feed`: `publisher` publishes a price feed for `asset`.
pub struct AssetPublishFeed {
    pub publisher: AccountId,
    pub asset: AssetId,
    pub feed: PriceFeed,
}

impl AssetPublishFeed {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::asset_publish_feed(AssetPublishFeedOperation {
            fee: core_fee(),
            publisher: self.publisher,
            asset_id: self.asset,
            feed: self.feed,
            extensions: AssetPublishFeedOperationExt {
                initial_collateral_ratio: None,
            },
        }))
    }
}

/// Builder for `asset_publish_feed`: a producer publishes a price feed for a market-pegged asset.
#[cfg(feature = "session")]
pub struct AssetPublishFeedRequest<'session> {
    session: &'session mut GrapheneSession,
    publisher: String,
    asset: String,
    settlement_price: Option<((i64, String), (i64, String))>,
    core_exchange_rate: Option<((i64, String), (i64, String))>,
    maintenance_collateral_ratio: u16,
    maximum_short_squeeze_ratio: u16,
}

#[cfg(feature = "session")]
impl<'session> AssetPublishFeedRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        publisher: impl Into<String>,
        asset: impl Into<String>,
    ) -> Self {
        Self {
            session,
            publisher: publisher.into(),
            asset: asset.into(),
            settlement_price: None,
            core_exchange_rate: None,
            maintenance_collateral_ratio: 1750,
            maximum_short_squeeze_ratio: 1500,
        }
    }

    /// The settlement price, `base` per `quote`, each `(amount, asset_id)`.
    pub fn settlement_price(
        mut self,
        base_amount: i64,
        base_asset: impl Into<String>,
        quote_amount: i64,
        quote_asset: impl Into<String>,
    ) -> Self {
        self.settlement_price = Some((
            (base_amount, base_asset.into()),
            (quote_amount, quote_asset.into()),
        ));
        self
    }

    /// The core exchange rate, `base` per `quote`, each `(amount, asset_id)`.
    pub fn core_exchange_rate(
        mut self,
        base_amount: i64,
        base_asset: impl Into<String>,
        quote_amount: i64,
        quote_asset: impl Into<String>,
    ) -> Self {
        self.core_exchange_rate = Some((
            (base_amount, base_asset.into()),
            (quote_amount, quote_asset.into()),
        ));
        self
    }

    /// Maintenance collateral ratio in tenths of a percent (default 1750 = 175%).
    pub fn maintenance_collateral_ratio(mut self, ratio: u16) -> Self {
        self.maintenance_collateral_ratio = ratio;
        self
    }

    /// Maximum short squeeze ratio in tenths of a percent (default 1500 = 150%).
    pub fn maximum_short_squeeze_ratio(mut self, ratio: u16) -> Self {
        self.maximum_short_squeeze_ratio = ratio;
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let to_price =
            |pair: Option<((i64, String), (i64, String))>, field| -> Result<Price, ChainApiError> {
                let ((base_amount, base_asset), (quote_amount, quote_asset)) =
                    pair.ok_or(ChainApiError::MissingTransferField { field })?;
                Ok(Price::new(
                    Asset::new(base_amount, AssetId(base_asset)),
                    Asset::new(quote_amount, AssetId(quote_asset)),
                ))
            };
        let settlement_price = to_price(self.settlement_price, "settlement_price")?;
        let core_exchange_rate = to_price(self.core_exchange_rate, "core_exchange_rate")?;

        let operation = AssetPublishFeed {
            publisher: AccountId(self.publisher),
            asset: AssetId(self.asset),
            feed: PriceFeed {
                settlement_price,
                maintenance_collateral_ratio: self.maintenance_collateral_ratio,
                maximum_short_squeeze_ratio: self.maximum_short_squeeze_ratio,
                core_exchange_rate,
            },
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `asset_update_bitasset`: `issuer` sets the market-pegged options of `asset`, backed by
/// `short_backing_asset`. The options' extensions are left unset.
pub struct AssetUpdateBitasset {
    pub issuer: AccountId,
    pub asset: AssetId,
    pub short_backing_asset: AssetId,
    pub feed_lifetime_sec: u32,
    pub minimum_feeds: u8,
    pub force_settlement_delay_sec: u32,
    pub force_settlement_offset_percent: u16,
    pub maximum_force_settlement_volume: u16,
}

impl AssetUpdateBitasset {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::asset_update_bitasset(
            AssetUpdateBitassetOperation {
                fee: core_fee(),
                issuer: self.issuer,
                asset_to_update: self.asset,
                new_options: BitassetOptions {
                    feed_lifetime_sec: self.feed_lifetime_sec,
                    minimum_feeds: self.minimum_feeds,
                    force_settlement_delay_sec: self.force_settlement_delay_sec,
                    force_settlement_offset_percent: self.force_settlement_offset_percent,
                    maximum_force_settlement_volume: self.maximum_force_settlement_volume,
                    short_backing_asset: self.short_backing_asset,
                    extensions: BitassetOptionsExt {
                        initial_collateral_ratio: None,
                        maintenance_collateral_ratio: None,
                        maximum_short_squeeze_ratio: None,
                        margin_call_fee_ratio: None,
                        force_settle_fee_percent: None,
                        black_swan_response_method: None,
                    },
                },
                extensions: vec![],
            },
        ))
    }
}

/// Builder for `asset_update_bitasset`: change a market-pegged asset's bitasset options.
#[cfg(feature = "session")]
pub struct AssetUpdateBitassetRequest<'session> {
    session: &'session mut GrapheneSession,
    issuer: String,
    asset: String,
    short_backing_asset: String,
    feed_lifetime_sec: u32,
    minimum_feeds: u8,
    force_settlement_delay_sec: u32,
    force_settlement_offset_percent: u16,
    maximum_force_settlement_volume: u16,
}

#[cfg(feature = "session")]
impl<'session> AssetUpdateBitassetRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        issuer: impl Into<String>,
        asset: impl Into<String>,
        short_backing_asset: impl Into<String>,
    ) -> Self {
        Self {
            session,
            issuer: issuer.into(),
            asset: asset.into(),
            short_backing_asset: short_backing_asset.into(),
            feed_lifetime_sec: 86_400,
            minimum_feeds: 1,
            force_settlement_delay_sec: 86_400,
            force_settlement_offset_percent: 0,
            maximum_force_settlement_volume: 2_000,
        }
    }

    /// How long a feed stays valid (seconds).
    pub fn feed_lifetime_sec(mut self, value: u32) -> Self {
        self.feed_lifetime_sec = value;
        self
    }

    /// Minimum number of feeds for a median.
    pub fn minimum_feeds(mut self, value: u8) -> Self {
        self.minimum_feeds = value;
        self
    }

    /// Delay before a forced settlement executes (seconds).
    pub fn force_settlement_delay_sec(mut self, value: u32) -> Self {
        self.force_settlement_delay_sec = value;
        self
    }

    /// Forced settlement price offset, in hundredths of a percent.
    pub fn force_settlement_offset_percent(mut self, value: u16) -> Self {
        self.force_settlement_offset_percent = value;
        self
    }

    /// Cap on forced settlement volume per maintenance interval, in hundredths of a percent.
    pub fn maximum_force_settlement_volume(mut self, value: u16) -> Self {
        self.maximum_force_settlement_volume = value;
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = AssetUpdateBitasset {
            issuer: AccountId(self.issuer),
            asset: AssetId(self.asset),
            short_backing_asset: AssetId(self.short_backing_asset),
            feed_lifetime_sec: self.feed_lifetime_sec,
            minimum_feeds: self.minimum_feeds,
            force_settlement_delay_sec: self.force_settlement_delay_sec,
            force_settlement_offset_percent: self.force_settlement_offset_percent,
            maximum_force_settlement_volume: self.maximum_force_settlement_volume,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `override_transfer`: the issuer moves `amount` of its asset from `from` to `to`.
///
/// `memo` is a memo the caller's vault has already sealed for `to`'s memo key; the library seals
/// nothing.
pub struct OverrideTransfer {
    pub issuer: AccountId,
    pub from: AccountId,
    pub to: AccountId,
    pub amount: Asset,
    pub memo: Option<MemoData>,
}

impl OverrideTransfer {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::override_transfer(OverrideTransferOperation {
            fee: core_fee(),
            issuer: self.issuer,
            from: self.from,
            to: self.to,
            amount: self.amount,
            memo: self.memo,
            extensions: vec![],
        }))
    }
}

/// Builder for `override_transfer`: the issuer of a user asset forcibly moves it between accounts.
///
/// Required: the `issuer`, the `from` holder, the `to` recipient, and the `.amount(..)`. Only works
/// for an asset whose `override_authority` permission is enabled (the issuer can claw back units).
#[cfg(feature = "session")]
pub struct OverrideTransferRequest<'session> {
    session: &'session mut GrapheneSession,
    issuer: String,
    from: String,
    to: String,
    amount: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> OverrideTransferRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        issuer: impl Into<String>,
        from: impl Into<String>,
        to: impl Into<String>,
    ) -> Self {
        Self {
            session,
            issuer: issuer.into(),
            from: from.into(),
            to: to.into(),
            amount: None,
        }
    }

    /// How much to move, in raw units of `asset` (the asset the issuer controls).
    pub fn amount(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.amount = Some((amount, asset.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset) = self
            .amount
            .ok_or(ChainApiError::MissingTransferField { field: "amount" })?;
        let operation = OverrideTransfer {
            issuer: AccountId(self.issuer),
            from: AccountId(self.from),
            to: AccountId(self.to),
            amount: Asset::new(amount, AssetId(asset)),
            memo: None,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
