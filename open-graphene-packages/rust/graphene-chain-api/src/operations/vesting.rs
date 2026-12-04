//! Ergonomic builders for vesting balances: lock funds under a vesting policy, then withdraw the
//! vested portion.
//!
//! The pure steps are [`VestingBalanceCreate`] and [`VestingBalanceWithdraw`]; the `*Request`
//! builders (feature `session`) fill them and price them. The session builder's policy defaults to
//! instant vesting (immediately withdrawable); use `.linear(..)` or `.cdd(..)` for a real schedule.

use bindings::generated::ids::{AccountId, AssetId, VestingBalanceId};
use bindings::generated::operations::{
    VestingBalanceCreateOperation, VestingBalanceWithdrawOperation,
};
use bindings::generated::static_variants::{Operation, VestingPolicyInitializer};
use bindings::generated::types::{
    Asset, CddVestingPolicyInitializer, InstantVestingPolicyInitializer,
    LinearVestingPolicyInitializer,
};
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;

use crate::ChainApiError;
#[cfg(feature = "session")]
use crate::DatabaseApi;

use super::reads::{BuildError, NodeReads, read_head_time};

#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, prepare_operation};

const CORE_ASSET_ID: &str = "1.3.0";

fn core_fee() -> Asset {
    Asset::new(0, AssetId(CORE_ASSET_ID.to_string()))
}

/// How a vesting balance releases its funds. An unset start time is the head block's time.
pub enum VestingPolicy {
    Instant,
    Linear {
        begin_timestamp: Option<String>,
        cliff_seconds: u32,
        duration_seconds: u32,
    },
    Cdd {
        start_claim: Option<String>,
        vesting_seconds: u32,
    },
}

/// `vesting_balance_create`: `creator` locks `amount` for `owner` under `policy`.
/// [`resolve`](Self::resolve) reads the head block only for a policy without a start time.
pub struct VestingBalanceCreate {
    pub creator: AccountId,
    pub owner: AccountId,
    pub amount: Asset,
    pub policy: VestingPolicy,
}

impl VestingBalanceCreate {
    pub async fn resolve<R: NodeReads>(
        self,
        reads: &mut R,
    ) -> Result<Operation, BuildError<R::Error>> {
        let policy = build_policy(self.policy, reads).await?;

        Ok(Operation::vesting_balance_create(
            VestingBalanceCreateOperation {
                fee: core_fee(),
                creator: self.creator,
                owner: self.owner,
                amount: self.amount,
                policy,
            },
        ))
    }
}

/// Builder for `vesting_balance_create`: lock `amount` for `owner` under a vesting policy.
///
/// Required: `creator`, `owner` and the `.amount(..)`. The policy defaults to instant (immediately
/// withdrawable); call `.linear(..)` or `.cdd(..)` for a schedule.
#[cfg(feature = "session")]
pub struct VestingBalanceCreateRequest<'session> {
    session: &'session mut GrapheneSession,
    creator: String,
    owner: String,
    amount: Option<(i64, String)>,
    policy: VestingPolicy,
}

#[cfg(feature = "session")]
impl<'session> VestingBalanceCreateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        creator: impl Into<String>,
        owner: impl Into<String>,
    ) -> Self {
        Self {
            session,
            creator: creator.into(),
            owner: owner.into(),
            amount: None,
            policy: VestingPolicy::Instant,
        }
    }

    /// How much to lock, in raw units of `asset`.
    pub fn amount(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.amount = Some((amount, asset.into()));
        self
    }

    /// Linear vesting: nothing before `cliff_seconds`, then released evenly across
    /// `duration_seconds` from `begin_timestamp` (defaults to the head-block time).
    pub fn linear(mut self, cliff_seconds: u32, duration_seconds: u32) -> Self {
        self.policy = VestingPolicy::Linear {
            begin_timestamp: None,
            cliff_seconds,
            duration_seconds,
        };
        self
    }

    /// Coin-days-destroyed vesting over `vesting_seconds`, claimable from `start_claim`
    /// (defaults to the head-block time).
    pub fn cdd(mut self, vesting_seconds: u32) -> Self {
        self.policy = VestingPolicy::Cdd {
            start_claim: None,
            vesting_seconds,
        };
        self
    }

    /// Set the policy's start time explicitly (linear `begin_timestamp` or cdd `start_claim`).
    pub fn start_time(mut self, time: impl Into<String>) -> Self {
        let time = time.into();
        self.policy = match self.policy {
            VestingPolicy::Linear {
                cliff_seconds,
                duration_seconds,
                ..
            } => VestingPolicy::Linear {
                begin_timestamp: Some(time),
                cliff_seconds,
                duration_seconds,
            },
            VestingPolicy::Cdd {
                vesting_seconds, ..
            } => VestingPolicy::Cdd {
                start_claim: Some(time),
                vesting_seconds,
            },
            VestingPolicy::Instant => VestingPolicy::Instant,
        };
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset) = self
            .amount
            .ok_or(ChainApiError::MissingTransferField { field: "amount" })?;

        let vesting = VestingBalanceCreate {
            creator: AccountId(self.creator),
            owner: AccountId(self.owner),
            amount: Asset::new(amount, AssetId(asset)),
            policy: self.policy,
        };
        let mut database = DatabaseApi {
            session: self.session,
        };
        let operation = vesting.resolve(&mut database).await?;

        prepare_operation(database.session, operation).await
    }
}

/// Resolve a [`VestingPolicy`] into a binding initializer, reading the head-block time for any
/// unset start time.
async fn build_policy<R: NodeReads>(
    policy: VestingPolicy,
    reads: &mut R,
) -> Result<VestingPolicyInitializer, BuildError<R::Error>> {
    Ok(match policy {
        VestingPolicy::Instant => VestingPolicyInitializer::InstantVestingPolicyInitializer(
            Box::new(InstantVestingPolicyInitializer {}),
        ),
        VestingPolicy::Linear {
            begin_timestamp,
            cliff_seconds,
            duration_seconds,
        } => {
            let begin_timestamp = match begin_timestamp {
                Some(time) => time,
                None => read_head_time(reads).await?,
            };
            VestingPolicyInitializer::LinearVestingPolicyInitializer(Box::new(
                LinearVestingPolicyInitializer {
                    begin_timestamp,
                    vesting_cliff_seconds: cliff_seconds,
                    vesting_duration_seconds: duration_seconds,
                },
            ))
        }
        VestingPolicy::Cdd {
            start_claim,
            vesting_seconds,
        } => {
            let start_claim = match start_claim {
                Some(time) => time,
                None => read_head_time(reads).await?,
            };
            VestingPolicyInitializer::CddVestingPolicyInitializer(Box::new(
                CddVestingPolicyInitializer {
                    start_claim,
                    vesting_seconds,
                },
            ))
        }
    })
}

/// `vesting_balance_withdraw`: `owner` takes `amount` (at most the vested part) out of
/// `vesting_balance`.
pub struct VestingBalanceWithdraw {
    pub vesting_balance: VestingBalanceId,
    pub owner: AccountId,
    pub amount: Asset,
}

impl VestingBalanceWithdraw {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::vesting_balance_withdraw(
            VestingBalanceWithdrawOperation {
                fee: core_fee(),
                vesting_balance: self.vesting_balance,
                owner: self.owner,
                amount: self.amount,
            },
        ))
    }
}

/// Builder for `vesting_balance_withdraw`: claim vested funds back to the `owner`.
///
/// Required: the `vesting_balance` id, the `owner` and the `.amount(..)` (at most the vested portion).
#[cfg(feature = "session")]
pub struct VestingBalanceWithdrawRequest<'session> {
    session: &'session mut GrapheneSession,
    vesting_balance: String,
    owner: String,
    amount: Option<(i64, String)>,
}

#[cfg(feature = "session")]
impl<'session> VestingBalanceWithdrawRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        vesting_balance: impl Into<String>,
        owner: impl Into<String>,
    ) -> Self {
        Self {
            session,
            vesting_balance: vesting_balance.into(),
            owner: owner.into(),
            amount: None,
        }
    }

    /// How much to withdraw, in raw units of `asset`.
    pub fn amount(mut self, amount: i64, asset: impl Into<String>) -> Self {
        self.amount = Some((amount, asset.into()));
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let (amount, asset) = self
            .amount
            .ok_or(ChainApiError::MissingTransferField { field: "amount" })?;
        let operation = VestingBalanceWithdraw {
            vesting_balance: VestingBalanceId(self.vesting_balance),
            owner: AccountId(self.owner),
            amount: Asset::new(amount, AssetId(asset)),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
