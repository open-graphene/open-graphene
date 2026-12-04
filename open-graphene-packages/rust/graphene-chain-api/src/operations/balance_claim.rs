//! Ergonomic builder for `balance_claim`: claim a genesis/imported balance into an account.
//!
//! The pure step is [`BalanceClaim`]; `BalanceClaimRequest` (feature `session`) fills it and
//! prices it. Finding the balances a key owns is the caller's: `get_balance_objects` by address.

use bindings::generated::ids::{AccountId, AssetId, BalanceId};
use bindings::generated::operations::BalanceClaimOperation;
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

/// `balance_claim`: move the claimable balance object `balance` into `deposit_to`.
///
/// `owner_key` is the public key that controls the balance (it signs too) and `total_claimed`
/// must equal the balance's value.
pub struct BalanceClaim {
    pub deposit_to: AccountId,
    pub balance: BalanceId,
    pub owner_key: String,
    pub total_claimed: Asset,
}

impl BalanceClaim {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::balance_claim(BalanceClaimOperation {
            fee: core_fee(),
            deposit_to_account: self.deposit_to,
            balance_to_claim: self.balance,
            balance_owner_key: self.owner_key,
            total_claimed: self.total_claimed,
        }))
    }
}

/// Builder for `balance_claim`: move a claimable balance object into `deposit_to`.
///
/// Required: the `deposit_to` account, the `balance` object id, the `owner_key` that controls the
/// balance (a public key string) and the `.amount(..)` claimed (must equal the balance's value).
#[cfg(feature = "session")]
pub struct BalanceClaimRequest<'session> {
    session: &'session mut GrapheneSession,
    deposit_to: String,
    balance: String,
    owner_key: String,
    amount: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> BalanceClaimRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        deposit_to: impl Into<String>,
        balance: impl Into<String>,
        owner_key: impl Into<String>,
    ) -> Self {
        Self {
            session,
            deposit_to: deposit_to.into(),
            balance: balance.into(),
            owner_key: owner_key.into(),
            amount: None,
        }
    }

    /// How much to claim, in raw units of `asset` (must match the balance object's amount).
    pub fn amount(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.amount = Some((amount, asset.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset) = self
            .amount
            .ok_or(ChainApiError::MissingTransferField { field: "amount" })?;
        let operation = BalanceClaim {
            deposit_to: AccountId(self.deposit_to),
            balance: BalanceId(self.balance),
            owner_key: self.owner_key,
            total_claimed: Asset::new(amount, AssetId(asset)),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
