mod account;
#[cfg(feature = "session")]
mod api;
mod assert;
mod asset;
mod asset_admin;
mod balance_claim;
#[cfg(feature = "bitshares7")]
mod blind;
mod call_order;
#[cfg(feature = "bitshares7")]
mod credit_offer;
mod custom_authority;
mod governance;
mod htlc;
mod limit_order;
#[cfg(feature = "bitshares7")]
mod liquidity_pool;
#[cfg(test)]
mod parity;
mod proposal;
mod reads;
#[cfg(feature = "bitshares7")]
mod samet_fund;
#[cfg(feature = "session")]
mod sign_transfer;
mod ticket;
mod transaction;
mod transfer;
mod vesting;
mod withdraw_permission;

/// The pure step of every operation builder: an operation from values, without a session.
///
/// Each type names one chain operation and holds what that operation needs. A builder whose
/// values are all known gives its operation with `operation()`; the fee is left at zero in the
/// core asset (the sold asset for a limit order, the chosen fee asset for a transfer), and is
/// priced later by whoever prices the transaction ([`write_fees`](crate::write_fees)). A builder
/// that starts from a person's words (a name, a symbol, a decimal amount, a time counted from the
/// head block) gives its operation with `resolve(reads)`, asking the node through
/// [`NodeReads`](crate::NodeReads).
///
/// The same builders exist as fluent `*Request` types on a session (feature `session`), whose
/// `prepare()` fills these and prices the result.
pub mod build {
    pub use super::account::{
        AccountCreate, AccountTransfer, AccountUpdate, AccountUpgrade, AccountWhitelist,
    };
    pub use super::assert::Assert;
    pub use super::asset::{AssetIssue, AssetReserve, AssetUpdate};
    pub use super::asset_admin::{
        AssetClaimFees, AssetClaimPool, AssetCreate, AssetFundFeePool, AssetGlobalSettle,
        AssetPublishFeed, AssetSettle, AssetUpdateBitasset, AssetUpdateFeedProducers,
        AssetUpdateIssuer, OverrideTransfer,
    };
    pub use super::balance_claim::BalanceClaim;
    #[cfg(feature = "bitshares7")]
    pub use super::blind::{BlindTransfer, TransferFromBlind, TransferToBlind};
    #[cfg(feature = "bitshares7")]
    pub use super::call_order::BidCollateral;
    pub use super::call_order::CallOrderUpdate;
    #[cfg(feature = "bitshares7")]
    pub use super::credit_offer::{
        CreditDealRepay, CreditDealUpdate, CreditOfferAccept, CreditOfferCreate, CreditOfferDelete,
        CreditOfferUpdate,
    };
    pub use super::custom_authority::{
        CustomAuthorityCreate, CustomAuthorityDelete, CustomAuthorityUpdate,
    };
    pub use super::governance::{
        CommitteeMemberCreate, CommitteeMemberUpdate, CommitteeMemberUpdateGlobalParameters,
        Custom, WitnessCreate, WitnessUpdate, WorkerCreate,
    };
    pub use super::htlc::{HtlcCreate, HtlcExtend, HtlcRedeem};
    #[cfg(feature = "bitshares7")]
    pub use super::limit_order::LimitOrderUpdate;
    pub use super::limit_order::{LimitOrderCancel, LimitOrderCreate};
    #[cfg(feature = "bitshares7")]
    pub use super::liquidity_pool::{
        LiquidityPoolCreate, LiquidityPoolDelete, LiquidityPoolDeposit, LiquidityPoolExchange,
        LiquidityPoolUpdate, LiquidityPoolWithdraw,
    };
    pub use super::proposal::{ProposalCreate, ProposalDelete, ProposalUpdate};
    #[cfg(feature = "bitshares7")]
    pub use super::samet_fund::{
        SametFundBorrow, SametFundCreate, SametFundDelete, SametFundRepay, SametFundUpdate,
    };
    pub use super::ticket::{TicketCreate, TicketUpdate};
    pub use super::transfer::{ResolvedTransfer, Transfer, TransferAmount};
    pub use super::vesting::{VestingBalanceCreate, VestingBalanceWithdraw, VestingPolicy};
    pub use super::withdraw_permission::{
        WithdrawPermissionClaim, WithdrawPermissionCreate, WithdrawPermissionDelete,
        WithdrawPermissionUpdate,
    };
}

pub use reads::{BuildError, NodeReads};
pub use transaction::{
    PreparedTransaction, SignedTransactionEnvelope, ensure_fees_within, transaction_from_header,
    transaction_header, transaction_id, write_fees,
};

#[cfg(feature = "session")]
pub use account::{
    AccountCreateRequest, AccountTransferRequest, AccountUpdateRequest, AccountUpgradeRequest,
    AccountWhitelistRequest,
};
#[cfg(feature = "session")]
pub use api::OperationsApi;
#[cfg(feature = "session")]
pub use assert::AssertRequest;
#[cfg(feature = "session")]
pub use asset::{AssetIssueRequest, AssetReserveRequest, AssetUpdateRequest};
#[cfg(feature = "session")]
pub use asset_admin::{
    AssetClaimFeesRequest, AssetClaimPoolRequest, AssetCreateRequest, AssetFundFeePoolRequest,
    AssetGlobalSettleRequest, AssetPublishFeedRequest, AssetSettleRequest,
    AssetUpdateBitassetRequest, AssetUpdateFeedProducersRequest, AssetUpdateIssuerRequest,
    OverrideTransferRequest,
};
#[cfg(feature = "session")]
pub use balance_claim::BalanceClaimRequest;
#[cfg(all(feature = "session", feature = "bitshares7"))]
pub use blind::{BlindTransferRequest, TransferFromBlindRequest, TransferToBlindRequest};
#[cfg(all(feature = "session", feature = "bitshares7"))]
pub use call_order::BidCollateralRequest;
#[cfg(feature = "session")]
pub use call_order::CallOrderUpdateRequest;
#[cfg(all(feature = "session", feature = "bitshares7"))]
pub use credit_offer::{
    CreditDealRepayRequest, CreditDealUpdateRequest, CreditOfferAcceptRequest,
    CreditOfferCreateRequest, CreditOfferDeleteRequest, CreditOfferUpdateRequest,
};
#[cfg(feature = "session")]
pub use custom_authority::{
    CustomAuthorityCreateRequest, CustomAuthorityDeleteRequest, CustomAuthorityUpdateRequest,
};
#[cfg(feature = "session")]
pub use governance::{
    CommitteeMemberCreateRequest, CommitteeMemberUpdateGlobalParametersRequest,
    CommitteeMemberUpdateRequest, CustomRequest, WitnessCreateRequest, WitnessUpdateRequest,
    WorkerCreateRequest,
};
#[cfg(feature = "session")]
pub use htlc::{HtlcCreateRequest, HtlcExtendRequest, HtlcRedeemRequest};
#[cfg(all(feature = "session", feature = "bitshares7"))]
pub use limit_order::LimitOrderUpdateRequest;
#[cfg(feature = "session")]
pub use limit_order::{LimitOrderCancelRequest, LimitOrderCreateRequest};
#[cfg(all(feature = "session", feature = "bitshares7"))]
pub use liquidity_pool::{
    LiquidityPoolCreateRequest, LiquidityPoolDeleteRequest, LiquidityPoolDepositRequest,
    LiquidityPoolExchangeRequest, LiquidityPoolUpdateRequest, LiquidityPoolWithdrawRequest,
};
#[cfg(feature = "session")]
pub use proposal::{ProposalCreateRequest, ProposalDeleteRequest, ProposalUpdateRequest};
#[cfg(all(feature = "session", feature = "bitshares7"))]
pub use samet_fund::{
    SametFundBorrowRequest, SametFundCreateRequest, SametFundDeleteRequest, SametFundRepayRequest,
    SametFundUpdateRequest,
};
#[cfg(feature = "session")]
pub use ticket::{TicketCreateRequest, TicketUpdateRequest};
#[cfg(feature = "session")]
pub use transaction::TransactionBuilder;
#[cfg(feature = "session")]
pub use transfer::{PreparedTransfer, SignedTransfer, TransferRequest};
#[cfg(feature = "session")]
pub use vesting::{VestingBalanceCreateRequest, VestingBalanceWithdrawRequest};
#[cfg(feature = "session")]
pub use withdraw_permission::{
    WithdrawPermissionClaimRequest, WithdrawPermissionCreateRequest,
    WithdrawPermissionDeleteRequest, WithdrawPermissionUpdateRequest,
};
