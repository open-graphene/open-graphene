//! Ergonomic builders for custom authorities: an account delegates the right to sign a specific
//! operation type to another authority, optionally constrained by argument restrictions.
//!
//! Each operation has a pure step ([`CustomAuthorityCreate`] and the others) and a session builder
//! (`CustomAuthorityCreateRequest` and the others, feature `session`) that fills it and prices it.
//! The common case (delegate an operation type to one key, unconstrained) needs only
//! `.auth_key(..)`. Field-level
//! constraints are advanced: build [`Restriction`]s yourself (with [`ArgumentType`]) and add them.

use bindings::generated::ids::{AccountId, AssetId, CustomAuthorityId};
use bindings::generated::operations::{
    CustomAuthorityCreateOperation, CustomAuthorityDeleteOperation, CustomAuthorityUpdateOperation,
};
use bindings::generated::static_variants::Operation;
use bindings::generated::types::{Asset, Authority, Restriction};
use open_graphene_core::expiration_from_head_time;
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;

use std::time::Duration;

use crate::ChainApiError;
#[cfg(feature = "session")]
use crate::DatabaseApi;

#[cfg(feature = "session")]
use super::account::single_key_authority;
use super::reads::{BuildError, NodeReads, read_head_time};
#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, prepare_operation};

const CORE_ASSET_ID: &str = "1.3.0";

/// How long a custom authority stays valid when the caller does not set a window.
///
/// Capped by the chain's own `max_custom_authority_lifetime_seconds` before use: the evaluator
/// rejects anything longer outright, so a fixed default would simply fail on every chain
/// configured below it rather than degrade.
const DEFAULT_VALID_AHEAD: Duration = Duration::from_secs(365 * 24 * 60 * 60);

fn core_fee() -> Asset {
    Asset::new(0, AssetId(CORE_ASSET_ID.to_string()))
}

/// `custom_authority_create`: `account` lets `auth` sign operations of `operation_type` (the
/// operation's number on this chain), within `restrictions`.
///
/// `valid_period` is when the authority holds, `(from, to)` as chain times. Unset,
/// [`resolve`](Self::resolve) reads the head block and the chain parameters and makes it hold from
/// the head block's time for a year or the chain's maximum lifetime, whichever is shorter.
pub struct CustomAuthorityCreate {
    pub account: AccountId,
    pub operation_type: u32,
    pub enabled: bool,
    pub valid_period: Option<(String, String)>,
    pub auth: Authority,
    pub restrictions: Vec<Restriction>,
}

impl CustomAuthorityCreate {
    pub async fn resolve<R: NodeReads>(
        self,
        reads: &mut R,
    ) -> Result<Operation, BuildError<R::Error>> {
        let (valid_from, valid_to) = match self.valid_period {
            Some(period) => period,
            None => {
                let head_time = read_head_time(reads).await?;
                let parameters = reads
                    .global_properties()
                    .await
                    .map_err(BuildError::Read)?
                    .parameters;
                let longest_lifetime = parameters
                    .extensions
                    .custom_authority_options
                    .map(|options| {
                        Duration::from_secs(u64::from(
                            options.max_custom_authority_lifetime_seconds,
                        ))
                    })
                    .unwrap_or(DEFAULT_VALID_AHEAD);
                let valid_to = expiration_from_head_time(
                    &head_time,
                    DEFAULT_VALID_AHEAD.min(longest_lifetime),
                )
                .map_err(ChainApiError::from)?;
                (head_time, valid_to)
            }
        };

        Ok(Operation::custom_authority_create(
            CustomAuthorityCreateOperation {
                fee: core_fee(),
                account: self.account,
                enabled: self.enabled,
                valid_from,
                valid_to,
                operation_type: u64::from(self.operation_type),
                auth: self.auth,
                restrictions: self.restrictions,
                extensions: vec![],
            },
        ))
    }
}

/// Builder for `custom_authority_create`: grant `operation_type` signing rights to an authority.
///
/// Required: the `account` granting the right, the `operation_type` (the numeric tag of the
/// operation being delegated) and the `.auth_key(..)` allowed to sign. The validity window defaults
/// to one year from the head block; add `.restriction(..)`s to constrain the operation's fields.
#[cfg(feature = "session")]
pub struct CustomAuthorityCreateRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    operation_type: u32,
    enabled: bool,
    valid_from: Option<String>,
    valid_to: Option<String>,
    auth: Option<Authority>,
    restrictions: Vec<Restriction>,
}

#[cfg(feature = "session")]
impl<'session> CustomAuthorityCreateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        operation_type: u32,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            operation_type,
            enabled: true,
            valid_from: None,
            valid_to: None,
            auth: None,
            restrictions: vec![],
        }
    }

    /// Allow `key` (single-key authority) to sign the delegated operation.
    pub fn auth_key(mut self, key: impl Into<String>) -> Self {
        self.auth = Some(single_key_authority(key.into()));
        self
    }

    /// Set the full authority allowed to sign, instead of a single key.
    pub fn auth(mut self, auth: Authority) -> Self {
        self.auth = Some(auth);
        self
    }

    /// Whether the authority is active (default true).
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Validity window (defaults to head-block time .. one year later). Format: `YYYY-MM-DDThh:mm:ss`.
    pub fn valid_period(mut self, from: impl Into<String>, to: impl Into<String>) -> Self {
        self.valid_from = Some(from.into());
        self.valid_to = Some(to.into());
        self
    }

    /// Constrain a field of the delegated operation. Advanced; build the [`Restriction`] yourself.
    pub fn restriction(mut self, restriction: Restriction) -> Self {
        self.restrictions.push(restriction);
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let auth = self
            .auth
            .ok_or(ChainApiError::MissingTransferField { field: "auth" })?;
        let valid_period = match (self.valid_from, self.valid_to) {
            (Some(from), Some(to)) => Some((from, to)),
            _ => None,
        };
        let authority = CustomAuthorityCreate {
            account: AccountId(self.account),
            operation_type: self.operation_type,
            enabled: self.enabled,
            valid_period,
            auth,
            restrictions: self.restrictions,
        };
        let mut database = DatabaseApi {
            session: self.session,
        };
        let operation = authority.resolve(&mut database).await?;

        prepare_operation(database.session, operation).await
    }
}

/// `custom_authority_update`: `account` changes its custom authority `authority`; a field left
/// unset keeps its value. `restrictions_to_remove` are indexes into its current restrictions.
pub struct CustomAuthorityUpdate {
    pub account: AccountId,
    pub authority: CustomAuthorityId,
    pub new_enabled: Option<bool>,
    pub new_valid_from: Option<String>,
    pub new_valid_to: Option<String>,
    pub new_auth: Option<Authority>,
    pub restrictions_to_remove: Vec<u16>,
    pub restrictions_to_add: Vec<Restriction>,
}

impl CustomAuthorityUpdate {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::custom_authority_update(
            CustomAuthorityUpdateOperation {
                fee: core_fee(),
                account: self.account,
                authority_to_update: self.authority,
                new_enabled: self.new_enabled,
                new_valid_from: self.new_valid_from,
                new_valid_to: self.new_valid_to,
                new_auth: self.new_auth,
                restrictions_to_remove: self.restrictions_to_remove,
                restrictions_to_add: self.restrictions_to_add,
                extensions: vec![],
            },
        ))
    }
}

/// Builder for `custom_authority_update`: change a live custom authority in place.
///
/// Required: the `account` and the `authority` id. Every other field is a partial update; only the
/// setters you call are sent. `.add_restriction(..)`/`.remove_restriction(..)` edit the constraints.
#[cfg(feature = "session")]
pub struct CustomAuthorityUpdateRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    authority: String,
    new_enabled: Option<bool>,
    new_valid_from: Option<String>,
    new_valid_to: Option<String>,
    new_auth: Option<Authority>,
    restrictions_to_remove: Vec<u16>,
    restrictions_to_add: Vec<Restriction>,
}

#[cfg(feature = "session")]
impl<'session> CustomAuthorityUpdateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        authority: impl Into<String>,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            authority: authority.into(),
            new_enabled: None,
            new_valid_from: None,
            new_valid_to: None,
            new_auth: None,
            restrictions_to_remove: vec![],
            restrictions_to_add: vec![],
        }
    }

    /// Enable or disable the authority.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.new_enabled = Some(enabled);
        self
    }

    /// New validity window. Format: `YYYY-MM-DDThh:mm:ss`.
    pub fn valid_period(mut self, from: impl Into<String>, to: impl Into<String>) -> Self {
        self.new_valid_from = Some(from.into());
        self.new_valid_to = Some(to.into());
        self
    }

    /// Replace the authority allowed to sign with a single key.
    pub fn auth_key(mut self, key: impl Into<String>) -> Self {
        self.new_auth = Some(single_key_authority(key.into()));
        self
    }

    /// Replace the authority allowed to sign.
    pub fn auth(mut self, auth: Authority) -> Self {
        self.new_auth = Some(auth);
        self
    }

    /// Remove an existing restriction by its index.
    pub fn remove_restriction(mut self, index: u16) -> Self {
        self.restrictions_to_remove.push(index);
        self
    }

    /// Add a restriction. Advanced; build the [`Restriction`] yourself.
    pub fn add_restriction(mut self, restriction: Restriction) -> Self {
        self.restrictions_to_add.push(restriction);
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = CustomAuthorityUpdate {
            account: AccountId(self.account),
            authority: CustomAuthorityId(self.authority),
            new_enabled: self.new_enabled,
            new_valid_from: self.new_valid_from,
            new_valid_to: self.new_valid_to,
            new_auth: self.new_auth,
            restrictions_to_remove: self.restrictions_to_remove,
            restrictions_to_add: self.restrictions_to_add,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `custom_authority_delete`: `account` removes its custom authority `authority`.
pub struct CustomAuthorityDelete {
    pub account: AccountId,
    pub authority: CustomAuthorityId,
}

impl CustomAuthorityDelete {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::custom_authority_delete(
            CustomAuthorityDeleteOperation {
                fee: core_fee(),
                account: self.account,
                authority_to_delete: self.authority,
                extensions: vec![],
            },
        ))
    }
}

/// Builder for `custom_authority_delete`: drop a custom authority.
#[cfg(feature = "session")]
pub struct CustomAuthorityDeleteRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    authority: String,
}

#[cfg(feature = "session")]
impl<'session> CustomAuthorityDeleteRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        authority: impl Into<String>,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            authority: authority.into(),
        }
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = CustomAuthorityDelete {
            account: AccountId(self.account),
            authority: CustomAuthorityId(self.authority),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
