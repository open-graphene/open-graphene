//! Ergonomic builder for `proposal_create`: wrap one or more operations in a proposal.
//!
//! This is the Rust take on bitsharesjs `propose`. You hand it operations built the usual way (via
//! the binding types or the pure steps in [`build`](crate::build)), it prices each one through
//! [`NodeReads`], wraps them, and builds the proposal. Approving the proposal later executes the
//! wrapped ops under the required authorities. The pure steps are [`ProposalCreate`],
//! [`ProposalUpdate`] and [`ProposalDelete`]; the `*Request` builders (feature `session`) fill them
//! and price them.

use std::time::Duration;

use bindings::generated::ids::{AccountId, AssetId, ProposalId};
use bindings::generated::operations::{
    ProposalCreateOperation, ProposalDeleteOperation, ProposalUpdateOperation,
};
use bindings::generated::static_variants::Operation;
use bindings::generated::types::{Asset, OpWrapper};
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;

use crate::ChainApiError;
#[cfg(feature = "session")]
use crate::DatabaseApi;

use super::reads::{BuildError, NodeReads, read_account};
#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, TransactionBuilder, prepare_operation};
use super::transaction::{set_operation_fee, transaction_header};

/// How long the proposal stays open for approval if not set.
#[cfg(feature = "session")]
const DEFAULT_PROPOSAL_EXPIRATION: Duration = Duration::from_secs(3600);
const FEE_ASSET_ID: &str = "1.3.0";

fn core_fee() -> Asset {
    Asset::new(0, AssetId(FEE_ASSET_ID.to_string()))
}

/// `proposal_create`: `fee_paying_account` proposes the `proposed` operations (at least one, each
/// with its fee left at zero), open for approval `expiration` after the head block, with an
/// optional `review_period` in which approvals can still be withdrawn.
///
/// [`resolve`](Self::resolve) prices the proposed operations in the core asset (the proposal
/// carries each with its fee) and reads the head block. It gives the `companions` first, then the
/// proposal: operations executed at once in the SAME transaction, e.g. a content card notarizing
/// the proposal's justification. Price the whole list as one transaction.
pub struct ProposalCreate {
    pub fee_paying_account: AccountId,
    pub proposed: Vec<Operation>,
    pub companions: Vec<Operation>,
    pub expiration: Duration,
    pub review_period: Option<Duration>,
}

impl ProposalCreate {
    /// The companions, then the proposal.
    pub async fn resolve<R: NodeReads>(
        self,
        reads: &mut R,
    ) -> Result<Vec<Operation>, BuildError<R::Error>> {
        if self.proposed.is_empty() {
            return Err(BuildError::Refused(ChainApiError::InvalidTransfer {
                message: "proposal has no operations".to_string(),
            }));
        }

        // Price the wrapped operations: the proposal carries each op with its own fee set.
        let mut proposed = self.proposed;
        let fees = reads
            .required_fees(&proposed, FEE_ASSET_ID)
            .await
            .map_err(BuildError::Read)?;
        for (operation, fee) in proposed.iter_mut().zip(fees) {
            set_operation_fee(operation, fee)?;
        }

        let properties = reads
            .dynamic_global_properties()
            .await
            .map_err(BuildError::Read)?;
        let expiration_time = transaction_header(&properties, self.expiration)?.expiration;

        let proposed_ops = proposed.into_iter().map(|op| OpWrapper { op }).collect();
        let proposal = Operation::proposal_create(ProposalCreateOperation {
            fee: Asset::new(0, AssetId(FEE_ASSET_ID.to_string())),
            fee_paying_account: self.fee_paying_account,
            expiration_time,
            proposed_ops,
            review_period_seconds: self.review_period.map(|period| period.as_secs() as u32),
            extensions: vec![],
        });

        let mut operations = self.companions;
        operations.push(proposal);
        Ok(operations)
    }
}

/// Builder for `proposal_create`: `fee_paying_account` proposes the wrapped operations.
#[cfg(feature = "session")]
pub struct ProposalCreateRequest<'session> {
    session: &'session mut GrapheneSession,
    fee_paying_account: String,
    proposed: Vec<Operation>,
    companions: Vec<Operation>,
    expiration: Duration,
    review_period: Option<Duration>,
}

#[cfg(feature = "session")]
impl<'session> ProposalCreateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        fee_paying_account: impl Into<String>,
    ) -> Self {
        Self {
            session,
            fee_paying_account: fee_paying_account.into(),
            proposed: Vec::new(),
            companions: Vec::new(),
            expiration: DEFAULT_PROPOSAL_EXPIRATION,
            review_period: None,
        }
    }

    /// Add a top-level companion operation to the SAME transaction, executed
    /// immediately (not wrapped in the proposal) — e.g. a content card
    /// notarizing the proposal's justification atomically with it. Priced and
    /// signed together with the proposal_create.
    pub fn companion(mut self, operation: Operation) -> Self {
        self.companions.push(operation);
        self
    }

    /// Add an operation to the proposal. Call more than once to propose several at once. Build the
    /// operation from the binding types, e.g. `Operation::transfer(..)`, with its fee left at zero.
    pub fn propose(mut self, operation: Operation) -> Self {
        self.proposed.push(operation);
        self
    }

    /// How long the proposal stays open for approval, from the head block (default one hour).
    pub fn expiration(mut self, expiration: Duration) -> Self {
        self.expiration = expiration;
        self
    }

    /// Require a review window (in which approvals can still be withdrawn) before execution.
    pub fn review_period(mut self, review_period: Duration) -> Self {
        self.review_period = Some(review_period);
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let proposal = ProposalCreate {
            fee_paying_account: AccountId(self.fee_paying_account),
            proposed: self.proposed,
            companions: self.companions,
            expiration: self.expiration,
            review_period: self.review_period,
        };
        let mut database = DatabaseApi {
            session: self.session,
        };
        let operations = proposal.resolve(&mut database).await?;

        let mut builder = TransactionBuilder::new(database.session);
        for operation in operations {
            builder = builder.add_operation(operation);
        }
        builder.prepare().await
    }
}

/// `proposal_update`: `fee_paying_account` adds or withdraws approvals on `proposal`.
///
/// The account approvals take names or ids (`1.2.x`); [`resolve`](Self::resolve) looks names up
/// and refuses an unknown one. Key approvals are public keys.
pub struct ProposalUpdate {
    pub fee_paying_account: AccountId,
    pub proposal: ProposalId,
    pub active_approvals_to_add: Vec<String>,
    pub active_approvals_to_remove: Vec<String>,
    pub owner_approvals_to_add: Vec<String>,
    pub owner_approvals_to_remove: Vec<String>,
    pub key_approvals_to_add: Vec<String>,
    pub key_approvals_to_remove: Vec<String>,
}

impl ProposalUpdate {
    pub async fn resolve<R: NodeReads>(
        self,
        reads: &mut R,
    ) -> Result<Operation, BuildError<R::Error>> {
        let active_approvals_to_add =
            resolve_approval_accounts(reads, self.active_approvals_to_add).await?;
        let active_approvals_to_remove =
            resolve_approval_accounts(reads, self.active_approvals_to_remove).await?;
        let owner_approvals_to_add =
            resolve_approval_accounts(reads, self.owner_approvals_to_add).await?;
        let owner_approvals_to_remove =
            resolve_approval_accounts(reads, self.owner_approvals_to_remove).await?;

        Ok(Operation::proposal_update(ProposalUpdateOperation {
            fee: core_fee(),
            fee_paying_account: self.fee_paying_account,
            proposal: self.proposal,
            active_approvals_to_add,
            active_approvals_to_remove,
            owner_approvals_to_add,
            owner_approvals_to_remove,
            key_approvals_to_add: self.key_approvals_to_add,
            key_approvals_to_remove: self.key_approvals_to_remove,
            extensions: vec![],
        }))
    }
}

/// Builder for `proposal_update`: add or remove approvals on a live proposal.
///
/// Required: the `fee_paying_account` and the `proposal` id. Use the setters to add or remove active,
/// owner or key approvals. This is how a party signs off on (or revokes) a multisig proposal.
#[cfg(feature = "session")]
pub struct ProposalUpdateRequest<'session> {
    session: &'session mut GrapheneSession,
    fee_paying_account: String,
    proposal: String,
    active_to_add: Vec<String>,
    active_to_remove: Vec<String>,
    owner_to_add: Vec<String>,
    owner_to_remove: Vec<String>,
    key_to_add: Vec<String>,
    key_to_remove: Vec<String>,
}

#[cfg(feature = "session")]
impl<'session> ProposalUpdateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        fee_paying_account: impl Into<String>,
        proposal: impl Into<String>,
    ) -> Self {
        Self {
            session,
            fee_paying_account: fee_paying_account.into(),
            proposal: proposal.into(),
            active_to_add: vec![],
            active_to_remove: vec![],
            owner_to_add: vec![],
            owner_to_remove: vec![],
            key_to_add: vec![],
            key_to_remove: vec![],
        }
    }

    /// Add an account's active-authority approval.
    pub fn approve_active(mut self, account: impl Into<String>) -> Self {
        self.active_to_add.push(account.into());
        self
    }

    /// Withdraw an account's active-authority approval.
    pub fn unapprove_active(mut self, account: impl Into<String>) -> Self {
        self.active_to_remove.push(account.into());
        self
    }

    /// Add an account's owner-authority approval.
    pub fn approve_owner(mut self, account: impl Into<String>) -> Self {
        self.owner_to_add.push(account.into());
        self
    }

    /// Withdraw an account's owner-authority approval.
    pub fn unapprove_owner(mut self, account: impl Into<String>) -> Self {
        self.owner_to_remove.push(account.into());
        self
    }

    /// Add a key approval (for an authority that names a key directly).
    pub fn approve_key(mut self, key: impl Into<String>) -> Self {
        self.key_to_add.push(key.into());
        self
    }

    /// Withdraw a key approval.
    pub fn unapprove_key(mut self, key: impl Into<String>) -> Self {
        self.key_to_remove.push(key.into());
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let update = ProposalUpdate {
            fee_paying_account: AccountId(self.fee_paying_account),
            proposal: ProposalId(self.proposal),
            active_approvals_to_add: self.active_to_add,
            active_approvals_to_remove: self.active_to_remove,
            owner_approvals_to_add: self.owner_to_add,
            owner_approvals_to_remove: self.owner_to_remove,
            key_approvals_to_add: self.key_to_add,
            key_approvals_to_remove: self.key_to_remove,
        };
        let mut database = DatabaseApi {
            session: self.session,
        };
        let operation = update.resolve(&mut database).await?;

        prepare_operation(database.session, operation).await
    }
}

/// The wire type wants `1.2.x` ids; approvals routinely arrive as account
/// names, so anything without the id prefix is looked up on the node.
async fn resolve_approval_accounts<R: NodeReads>(
    reads: &mut R,
    accounts: Vec<String>,
) -> Result<Vec<AccountId>, BuildError<R::Error>> {
    let mut ids = Vec::with_capacity(accounts.len());
    for account in accounts {
        if account.starts_with("1.2.") {
            ids.push(AccountId(account));
        } else {
            ids.push(read_account(reads, &account).await?.id);
        }
    }
    Ok(ids)
}

/// `proposal_delete`: `fee_paying_account` drops `proposal` before it executes, with its owner
/// authority when `using_owner_authority`.
pub struct ProposalDelete {
    pub fee_paying_account: AccountId,
    pub proposal: ProposalId,
    pub using_owner_authority: bool,
}

impl ProposalDelete {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::proposal_delete(ProposalDeleteOperation {
            fee: core_fee(),
            fee_paying_account: self.fee_paying_account,
            using_owner_authority: self.using_owner_authority,
            proposal: self.proposal,
            extensions: vec![],
        }))
    }
}

/// Builder for `proposal_delete`: drop a proposal before it executes.
///
/// Required: the `fee_paying_account` and the `proposal` id. Pass `.using_owner_authority(true)` when
/// deleting via owner rather than active authority.
#[cfg(feature = "session")]
pub struct ProposalDeleteRequest<'session> {
    session: &'session mut GrapheneSession,
    fee_paying_account: String,
    proposal: String,
    using_owner_authority: bool,
}

#[cfg(feature = "session")]
impl<'session> ProposalDeleteRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        fee_paying_account: impl Into<String>,
        proposal: impl Into<String>,
    ) -> Self {
        Self {
            session,
            fee_paying_account: fee_paying_account.into(),
            proposal: proposal.into(),
            using_owner_authority: false,
        }
    }

    /// Delete using the owner authority instead of the active authority.
    pub fn using_owner_authority(mut self, using_owner_authority: bool) -> Self {
        self.using_owner_authority = using_owner_authority;
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = ProposalDelete {
            fee_paying_account: AccountId(self.fee_paying_account),
            proposal: ProposalId(self.proposal),
            using_owner_authority: self.using_owner_authority,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
