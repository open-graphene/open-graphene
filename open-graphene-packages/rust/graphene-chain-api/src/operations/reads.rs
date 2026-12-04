//! The reads a builder asks of a node, and the error of a builder that asks.
//!
//! Most builders turn values the caller already holds into an operation. A few start from a
//! person's words instead (an account's name, an asset's symbol, a decimal amount, "an hour from
//! now"), and those ask the node through [`NodeReads`]. The library defines the reads; whoever
//! owns the network implements them: this crate for its own session (`DatabaseApi`, feature
//! `session`), and any caller with a network client of its own.

use bindings::generated::static_variants::Operation;
use bindings::generated::types::{
    AccountObject, Asset, AssetObject, DynamicGlobalPropertyObject, GlobalPropertyObject,
};
use thiserror::Error;

use crate::ChainApiError;

/// The node reads the builders need, each answered as the node's `database` API answers it.
///
/// The futures need not be `Send` and no runtime is assumed: a caller on one thread, in a
/// browser or behind its own executor implements this as it is. A read that finds nothing gives
/// `Ok(None)`; the builder decides what that refuses. A read that fails gives the caller's own
/// error, which the builder hands back untouched in [`BuildError::Read`].
// `async fn` in a public trait hides whether its futures are `Send`; here that is the point.
#[allow(async_fn_in_trait)]
pub trait NodeReads {
    /// Why a read failed: lost connection, cancellation, a refusal by the node.
    type Error;

    /// The account with this name or id (`1.2.x`), as `get_accounts` gives it.
    async fn account(
        &mut self,
        account_name_or_id: &str,
    ) -> Result<Option<AccountObject>, Self::Error>;

    /// The asset with this symbol or id (`1.3.x`), as `lookup_asset_symbols` or `get_assets`
    /// gives it.
    async fn asset(&mut self, asset_symbol_or_id: &str)
    -> Result<Option<AssetObject>, Self::Error>;

    /// The head block and the rest of `get_dynamic_global_properties`.
    async fn dynamic_global_properties(
        &mut self,
    ) -> Result<DynamicGlobalPropertyObject, Self::Error>;

    /// The chain parameters in force, from `get_global_properties`.
    async fn global_properties(&mut self) -> Result<GlobalPropertyObject, Self::Error>;

    /// What each operation costs in `fee_asset_id`, one fee per operation in order, from
    /// `get_required_fees`. For a proposal it is the proposal's own fee.
    async fn required_fees(
        &mut self,
        operations: &[Operation],
        fee_asset_id: &str,
    ) -> Result<Vec<Asset>, Self::Error>;
}

/// Why a builder that asks the node gave no operation.
#[derive(Debug, Error)]
pub enum BuildError<ReadError> {
    /// A read failed; the caller's own error, untouched.
    #[error("a node read failed")]
    Read(ReadError),

    /// The node answered and the builder refuses: an unknown account or asset, an amount with
    /// more decimals than the asset has, a missing or invalid value.
    #[error(transparent)]
    Refused(ChainApiError),
}

impl<ReadError> From<ChainApiError> for BuildError<ReadError> {
    fn from(error: ChainApiError) -> Self {
        Self::Refused(error)
    }
}

/// The session's reads fail with [`ChainApiError`] too, so its `prepare()` gives one error type.
impl From<BuildError<ChainApiError>> for ChainApiError {
    fn from(error: BuildError<ChainApiError>) -> Self {
        match error {
            BuildError::Read(error) => error,
            BuildError::Refused(error) => error,
        }
    }
}

/// The account `account_name_or_id` names, or the refusal `AccountNotFound`.
pub(crate) async fn read_account<R: NodeReads>(
    reads: &mut R,
    account_name_or_id: &str,
) -> Result<AccountObject, BuildError<R::Error>> {
    let account = reads
        .account(account_name_or_id)
        .await
        .map_err(BuildError::Read)?;

    // A node answers a name or an id with that account; anything else is not the account asked for.
    match account {
        Some(account)
            if account.id.0 == account_name_or_id || account.name == account_name_or_id =>
        {
            Ok(account)
        }
        _ => Err(BuildError::Refused(ChainApiError::AccountNotFound {
            account: account_name_or_id.to_string(),
        })),
    }
}

/// The asset `asset_symbol_or_id` names, or the refusal `AssetNotFound`.
pub(crate) async fn read_asset<R: NodeReads>(
    reads: &mut R,
    asset_symbol_or_id: &str,
) -> Result<AssetObject, BuildError<R::Error>> {
    let asset = reads
        .asset(asset_symbol_or_id)
        .await
        .map_err(BuildError::Read)?;

    // `lookup_asset_symbols` answers an unknown symbol with whatever asset it finds nearest.
    match asset {
        Some(asset) if asset.id.0 == asset_symbol_or_id || asset.symbol == asset_symbol_or_id => {
            Ok(asset)
        }
        _ => Err(BuildError::Refused(ChainApiError::AssetNotFound {
            asset: asset_symbol_or_id.to_string(),
        })),
    }
}

/// The head block's time.
pub(crate) async fn read_head_time<R: NodeReads>(
    reads: &mut R,
) -> Result<String, BuildError<R::Error>> {
    let properties = reads
        .dynamic_global_properties()
        .await
        .map_err(BuildError::Read)?;

    Ok(properties.time)
}

#[cfg(feature = "session")]
mod session {
    use super::*;
    use crate::DatabaseApi;

    /// The session reads through the same calls its own `DatabaseApi` methods make.
    impl NodeReads for DatabaseApi<'_> {
        type Error = ChainApiError;

        async fn account(
            &mut self,
            account_name_or_id: &str,
        ) -> Result<Option<AccountObject>, ChainApiError> {
            let account = if account_name_or_id.starts_with("1.2.") {
                self.get_account_by_id(account_name_or_id).await
            } else {
                self.get_account_by_name(account_name_or_id).await
            };
            found_or_none(account)
        }

        async fn asset(
            &mut self,
            asset_symbol_or_id: &str,
        ) -> Result<Option<AssetObject>, ChainApiError> {
            let asset = if asset_symbol_or_id.starts_with("1.3.") {
                self.get_asset_by_id(asset_symbol_or_id).await
            } else {
                self.get_asset_by_symbol(asset_symbol_or_id).await
            };
            found_or_none(asset)
        }

        async fn dynamic_global_properties(
            &mut self,
        ) -> Result<DynamicGlobalPropertyObject, ChainApiError> {
            self.get_dynamic_global_properties().await
        }

        async fn global_properties(&mut self) -> Result<GlobalPropertyObject, ChainApiError> {
            self.get_global_properties().await
        }

        async fn required_fees(
            &mut self,
            operations: &[Operation],
            fee_asset_id: &str,
        ) -> Result<Vec<Asset>, ChainApiError> {
            super::super::transaction::required_fees(self.session, operations, fee_asset_id).await
        }
    }

    /// The `get_*` calls refuse a missing object; a read reports it as `None`.
    fn found_or_none<T>(found: Result<T, ChainApiError>) -> Result<Option<T>, ChainApiError> {
        match found {
            Ok(object) => Ok(Some(object)),
            Err(ChainApiError::AccountNotFound { .. } | ChainApiError::AssetNotFound { .. }) => {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

/// What the builders that ask the node refuse, and that the session's builders stay `Send`.
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bindings::generated::ids::{AccountId, AssetId, ProposalId};

    use super::super::build::{
        AccountUpdate, AssetUpdate, LimitOrderCreate, ProposalCreate, ProposalUpdate,
    };
    use super::super::parity::{ALICE, CORE, FakeNode, NodeUnreachable, USD};
    use super::*;

    fn account_update_of(account: &str) -> AccountUpdate {
        AccountUpdate {
            account: AccountId(account.to_string()),
            owner: None,
            active: None,
            memo_key: None,
            voting_account: None,
            num_witness: Some(3),
            num_committee: None,
            votes: None,
        }
    }

    #[tokio::test]
    async fn an_account_update_refuses_an_unknown_account() {
        let mut node = FakeNode::default();

        let refused = account_update_of("1.2.999")
            .resolve(&mut node)
            .await
            .unwrap_err();

        assert!(matches!(
            refused,
            BuildError::Refused(ChainApiError::AccountNotFound { .. })
        ));
    }

    #[tokio::test]
    async fn an_asset_update_refuses_an_unknown_asset() {
        let mut node = FakeNode::default();
        let update = AssetUpdate {
            issuer: AccountId(ALICE.to_string()),
            asset: AssetId("1.3.999".to_string()),
            new_issuer: None,
            description: Some("new".to_string()),
            max_supply: None,
            market_fee_percent: None,
            max_market_fee: None,
            flags: None,
        };

        let refused = update.resolve(&mut node).await.unwrap_err();

        assert!(matches!(
            refused,
            BuildError::Refused(ChainApiError::AssetNotFound { .. })
        ));
    }

    #[tokio::test]
    async fn a_proposal_update_refuses_an_unknown_approver() {
        let mut node = FakeNode::default();
        let update = ProposalUpdate {
            fee_paying_account: AccountId(ALICE.to_string()),
            proposal: ProposalId("1.10.5".to_string()),
            active_approvals_to_add: vec!["nobody".to_string()],
            active_approvals_to_remove: vec![],
            owner_approvals_to_add: vec![],
            owner_approvals_to_remove: vec![],
            key_approvals_to_add: vec![],
            key_approvals_to_remove: vec![],
        };

        let refused = update.resolve(&mut node).await.unwrap_err();

        assert!(matches!(
            refused,
            BuildError::Refused(ChainApiError::AccountNotFound { account }) if account == "nobody"
        ));
    }

    #[tokio::test]
    async fn a_proposal_with_nothing_proposed_is_refused_before_any_read() {
        let mut node = FakeNode {
            unreachable: true,
            ..FakeNode::default()
        };
        let proposal = ProposalCreate {
            fee_paying_account: AccountId(ALICE.to_string()),
            proposed: vec![],
            companions: vec![],
            expiration: Duration::from_secs(3600),
            review_period: None,
        };

        let refused = proposal.resolve(&mut node).await.unwrap_err();

        assert!(matches!(refused, BuildError::Refused(_)));
    }

    #[tokio::test]
    async fn a_failed_head_read_comes_back_as_the_callers_error() {
        let mut node = FakeNode {
            unreachable: true,
            ..FakeNode::default()
        };
        let order = LimitOrderCreate {
            seller: AccountId(ALICE.to_string()),
            amount_to_sell: Asset::new(10, AssetId(CORE.to_string())),
            min_to_receive: Asset::new(1, AssetId(USD.to_string())),
            fill_or_kill: false,
            order_duration: Duration::from_secs(60),
        };

        let failed = order.resolve(&mut node).await.unwrap_err();

        assert!(matches!(failed, BuildError::Read(NodeUnreachable)));
    }

    /// Servers spawn the session's builders on a multi-threaded runtime: going through the reads
    /// trait must leave their `prepare()` futures `Send`.
    #[cfg(feature = "session")]
    #[allow(dead_code)]
    fn session_builders_stay_send(api: crate::OperationsApi<'static>) {
        fn assert_send<T: Send>(_: T) {}

        assert_send(api.transfer().prepare());
    }

    #[cfg(feature = "session")]
    #[allow(dead_code)]
    fn session_builders_that_read_stay_send(
        update: crate::AccountUpdateRequest<'static>,
        proposal: crate::ProposalCreateRequest<'static>,
        order: crate::LimitOrderCreateRequest<'static>,
    ) {
        fn assert_send<T: Send>(_: T) {}

        assert_send(update.prepare());
        assert_send(proposal.prepare());
        assert_send(order.prepare());
    }
}
