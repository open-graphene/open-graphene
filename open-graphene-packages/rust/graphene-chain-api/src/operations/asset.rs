//! Ergonomic builders for the issuer-side asset operations: issue, reserve and update.
//!
//! Each operation has a pure step ([`AssetIssue`], [`AssetReserve`], [`AssetUpdate`]) and a session
//! builder (`AssetIssueRequest` and the others, feature `session`) that fills it and prices it.
//! `issue` mints new units of a user asset to an account, `reserve` burns units back out of
//! existence (only the holder can reserve their own), `update` changes the asset's options.

use bindings::generated::ids::{AccountId, AssetId};
use bindings::generated::operations::{
    AssetIssueOperation, AssetReserveOperation, AssetUpdateOperation,
};
use bindings::generated::static_variants::Operation;
use bindings::generated::types::{Asset, AssetUpdateOperationExt, MemoData};
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;

use crate::ChainApiError;
#[cfg(feature = "session")]
use crate::DatabaseApi;

use super::reads::{BuildError, NodeReads, read_asset};

#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, prepare_operation};

/// `asset_issue`: the asset's issuer mints `asset_to_issue` and sends it to `issue_to_account`.
///
/// `memo` is a memo the caller's vault has already sealed for the receiver: look up
/// `issue_to_account`'s memo key, seal, then build. The library seals nothing.
pub struct AssetIssue {
    pub issuer: AccountId,
    pub asset_to_issue: Asset,
    pub issue_to_account: AccountId,
    pub memo: Option<MemoData>,
}

impl AssetIssue {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::asset_issue(AssetIssueOperation {
            fee: Asset::new(0, AssetId("1.3.0".to_string())),
            issuer: self.issuer,
            asset_to_issue: self.asset_to_issue,
            issue_to_account: self.issue_to_account,
            memo: self.memo,
            extensions: vec![],
        }))
    }
}

/// Builder for `asset_issue`: the asset's issuer mints `amount` and sends it to an account.
#[cfg(feature = "session")]
pub struct AssetIssueRequest<'session> {
    session: &'session mut GrapheneSession,
    issuer: String,
    asset_to_issue: Option<(i64, String)>,
    issue_to_account: Option<String>,
}

#[cfg(feature = "session")]
impl<'session> AssetIssueRequest<'session> {
    pub(super) fn new(session: &'session mut GrapheneSession, issuer: impl Into<String>) -> Self {
        Self {
            session,
            issuer: issuer.into(),
            asset_to_issue: None,
            issue_to_account: None,
        }
    }

    /// How much to mint: raw `amount` of asset id `asset_id` (must be an asset you issue).
    pub fn issue(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.asset_to_issue = Some((amount, asset_id.into()));
        self
    }

    /// Who receives the freshly minted units.
    pub fn to(mut self, account_id: impl Into<String>) -> Self {
        self.issue_to_account = Some(account_id.into());
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset_id) = self
            .asset_to_issue
            .ok_or(ChainApiError::MissingTransferField { field: "issue" })?;
        let issue_to_account = self
            .issue_to_account
            .ok_or(ChainApiError::MissingTransferField { field: "to" })?;

        let operation = AssetIssue {
            issuer: AccountId(self.issuer),
            asset_to_issue: Asset::new(amount, AssetId(asset_id)),
            issue_to_account: AccountId(issue_to_account),
            memo: None,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `asset_reserve`: `payer` burns `amount_to_reserve` it holds back out of the supply.
pub struct AssetReserve {
    pub payer: AccountId,
    pub amount_to_reserve: Asset,
}

impl AssetReserve {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::asset_reserve(AssetReserveOperation {
            fee: Asset::new(0, AssetId("1.3.0".to_string())),
            payer: self.payer,
            amount_to_reserve: self.amount_to_reserve,
            extensions: vec![],
        }))
    }
}

/// Builder for `asset_reserve`: burn `amount` you hold back out of the supply.
#[cfg(feature = "session")]
pub struct AssetReserveRequest<'session> {
    session: &'session mut GrapheneSession,
    payer: String,
    amount_to_reserve: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> AssetReserveRequest<'session> {
    pub(super) fn new(session: &'session mut GrapheneSession, payer: impl Into<String>) -> Self {
        Self {
            session,
            payer: payer.into(),
            amount_to_reserve: None,
        }
    }

    /// How much to burn: raw `amount` of asset id `asset_id` from the payer's balance.
    pub fn amount(mut self, amount: i64, asset_id: impl Into<String>) -> Self {
        self.amount_to_reserve = Some((amount, asset_id.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset_id) = self
            .amount_to_reserve
            .ok_or(ChainApiError::MissingTransferField { field: "amount" })?;

        let operation = AssetReserve {
            payer: AccountId(self.payer),
            amount_to_reserve: Asset::new(amount, AssetId(asset_id)),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `asset_update`: the issuer changes a user asset's options in place.
///
/// The operation replaces the whole options block, so [`resolve`](Self::resolve) reads the
/// asset's current options and changes only the fields set here. Bitasset-specific settings are
/// out of scope.
pub struct AssetUpdate {
    pub issuer: AccountId,
    pub asset: AssetId,
    /// Hand the asset to this account.
    pub new_issuer: Option<AccountId>,
    pub description: Option<String>,
    /// Cap on the total supply, in raw units.
    pub max_supply: Option<i64>,
    /// Market fee in hundredths of a percent (`100` is 1%).
    pub market_fee_percent: Option<u16>,
    /// Cap on the market fee, in raw units.
    pub max_market_fee: Option<i64>,
    /// The asset permission and behaviour flag bits.
    pub flags: Option<u16>,
}

impl AssetUpdate {
    /// The operation, from the asset's current options with the fields set here changed.
    pub async fn resolve<R: NodeReads>(
        self,
        reads: &mut R,
    ) -> Result<Operation, BuildError<R::Error>> {
        let mut options = read_asset(reads, &self.asset.0).await?.options;

        if let Some(description) = self.description {
            options.description = description;
        }
        if let Some(max_supply) = self.max_supply {
            options.max_supply = max_supply;
        }
        if let Some(market_fee_percent) = self.market_fee_percent {
            options.market_fee_percent = market_fee_percent;
        }
        if let Some(max_market_fee) = self.max_market_fee {
            options.max_market_fee = max_market_fee;
        }
        if let Some(flags) = self.flags {
            options.flags = flags;
        }

        Ok(Operation::asset_update(AssetUpdateOperation {
            fee: Asset::new(0, AssetId("1.3.0".to_string())),
            issuer: self.issuer,
            asset_to_update: self.asset,
            new_issuer: self.new_issuer,
            new_options: options,
            extensions: AssetUpdateOperationExt {
                new_precision: None,
                skip_core_exchange_rate: None,
            },
        }))
    }
}

/// Builder for `asset_update`: the issuer changes a user asset's options in place.
///
/// The chain op replaces the whole options block, so this fetches the asset's current options
/// and applies only the fields you set, carrying the rest over. Use `.new_issuer(..)` to hand the
/// asset to another account. Bitasset-specific settings are out of scope here.
#[cfg(feature = "session")]
pub struct AssetUpdateRequest<'session> {
    session: &'session mut GrapheneSession,
    issuer: String,
    asset: String,
    new_issuer: Option<String>,
    description: Option<String>,
    max_supply: Option<i64>,
    market_fee_percent: Option<u16>,
    max_market_fee: Option<i64>,
    flags: Option<u16>,
}

#[cfg(feature = "session")]
impl<'session> AssetUpdateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        issuer: impl Into<String>,
        asset: impl Into<String>,
    ) -> Self {
        Self {
            session,
            issuer: issuer.into(),
            asset: asset.into(),
            new_issuer: None,
            description: None,
            max_supply: None,
            market_fee_percent: None,
            max_market_fee: None,
            flags: None,
        }
    }

    /// Hand the asset over to another account (its new issuer).
    pub fn new_issuer(mut self, account_id: impl Into<String>) -> Self {
        self.new_issuer = Some(account_id.into());
        self
    }

    /// Free-text description carried in the asset's options.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Cap on the total supply, in raw units.
    pub fn max_supply(mut self, max_supply: i64) -> Self {
        self.max_supply = Some(max_supply);
        self
    }

    /// Market fee taken on trades, in hundredths of a percent (e.g. `100` is 1%).
    pub fn market_fee_percent(mut self, market_fee_percent: u16) -> Self {
        self.market_fee_percent = Some(market_fee_percent);
        self
    }

    /// Cap on the market fee, in raw units.
    pub fn max_market_fee(mut self, max_market_fee: i64) -> Self {
        self.max_market_fee = Some(max_market_fee);
        self
    }

    /// The asset permission/behaviour flag bits.
    pub fn flags(mut self, flags: u16) -> Self {
        self.flags = Some(flags);
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let update = AssetUpdate {
            issuer: AccountId(self.issuer),
            asset: AssetId(self.asset),
            new_issuer: self.new_issuer.map(AccountId),
            description: self.description,
            max_supply: self.max_supply,
            market_fee_percent: self.market_fee_percent,
            max_market_fee: self.max_market_fee,
            flags: self.flags,
        };
        let mut database = DatabaseApi {
            session: self.session,
        };
        let operation = update.resolve(&mut database).await?;

        prepare_operation(database.session, operation).await
    }
}
