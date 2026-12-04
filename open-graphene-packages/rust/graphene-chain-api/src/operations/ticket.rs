//! Ergonomic builders for stake tickets: lock funds into a voting-power tier, or move an existing
//! ticket to a different tier.
//!
//! The pure steps are [`TicketCreate`] and [`TicketUpdate`]; the `*Request` builders (feature
//! `session`) fill them and price them. `target_type` selects the tier (0 liquid, 1 lock 180
//! days, 2 lock 360 days, 3 lock 720 days).

use bindings::generated::ids::{AccountId, AssetId, TicketId};
use bindings::generated::operations::{TicketCreateOperation, TicketUpdateOperation};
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

/// `ticket_create`: `account` locks `amount` into the `target_type` tier.
pub struct TicketCreate {
    pub account: AccountId,
    pub target_type: u32,
    pub amount: Asset,
}

impl TicketCreate {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::ticket_create(TicketCreateOperation {
            fee: core_fee(),
            account: self.account,
            target_type: u64::from(self.target_type),
            amount: self.amount,
            extensions: vec![],
        }))
    }
}

/// Builder for `ticket_create`: lock `amount` into the `target_type` tier.
///
/// Required: the `account`, the `target_type` tier and the `.amount(..)` to lock.
#[cfg(feature = "session")]
pub struct TicketCreateRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    target_type: u32,
    amount: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> TicketCreateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        target_type: u32,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            target_type,
            amount: None,
        }
    }

    /// How much to lock into the ticket, in raw units of `asset`.
    pub fn amount(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.amount = Some((amount, asset.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset) = self
            .amount
            .ok_or(ChainApiError::MissingTransferField { field: "amount" })?;
        let operation = TicketCreate {
            account: AccountId(self.account),
            target_type: self.target_type,
            amount: Asset::new(amount, AssetId(asset)),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `ticket_update`: `account` moves `ticket` to the `target_type` tier, only
/// `amount_for_new_target` of it when set, the whole ticket otherwise.
pub struct TicketUpdate {
    pub ticket: TicketId,
    pub account: AccountId,
    pub target_type: u32,
    pub amount_for_new_target: Option<Asset>,
}

impl TicketUpdate {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::ticket_update(TicketUpdateOperation {
            fee: core_fee(),
            ticket: self.ticket,
            account: self.account,
            target_type: u64::from(self.target_type),
            amount_for_new_target: self.amount_for_new_target,
            extensions: vec![],
        }))
    }
}

/// Builder for `ticket_update`: move a ticket to a different tier.
///
/// Required: the `ticket` id, the `account` and the new `target_type`. Set `.amount(..)` to move only
/// part of the ticket into the new tier; omit it to move the whole ticket.
#[cfg(feature = "session")]
pub struct TicketUpdateRequest<'session> {
    session: &'session mut GrapheneSession,
    ticket: String,
    account: String,
    target_type: u32,
    amount_for_new_target: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> TicketUpdateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        ticket: impl Into<String>,
        account: impl Into<String>,
        target_type: u32,
    ) -> Self {
        Self {
            session,
            ticket: ticket.into(),
            account: account.into(),
            target_type,
            amount_for_new_target: None,
        }
    }

    /// Move only this much into the new tier, in raw units of `asset` (omit to move the whole ticket).
    pub fn amount(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.amount_for_new_target = Some((amount, asset.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = TicketUpdate {
            ticket: TicketId(self.ticket),
            account: AccountId(self.account),
            target_type: self.target_type,
            amount_for_new_target: self
                .amount_for_new_target
                .map(|(amount, asset)| Asset::new(amount, AssetId(asset))),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
