//! Builders for the account operations: update, create, upgrade, whitelist and transfer.
//!
//! Each operation has a pure step ([`AccountCreate`] and the others, in [`build`](crate::build))
//! and a session builder (`AccountCreateRequest`, feature `session`) whose `prepare()` fills the
//! pure step and prices its operation. `account_update` replaces the whole `account_options`
//! block, so its pure step reads the account's current options through [`NodeReads`] and
//! changes only the fields given.

use bindings::generated::ids::{AccountId, AssetId};
use bindings::generated::operations::{
    AccountCreateOperation, AccountTransferOperation, AccountUpdateOperation,
    AccountUpgradeOperation, AccountWhitelistOperation,
};
use bindings::generated::static_variants::Operation;
use bindings::generated::types::{
    AccountCreateOperationExt, AccountOptions, AccountUpdateOperationExt, Asset, Authority,
};
#[cfg(feature = "session")]
use open_graphene_transport::GrapheneSession;

use crate::ChainApiError;
#[cfg(feature = "session")]
use crate::DatabaseApi;

use super::reads::{BuildError, NodeReads, read_account};
#[cfg(feature = "session")]
use super::transaction::{PreparedTransaction, prepare_operation};

fn core_fee() -> Asset {
    Asset::new(0, AssetId("1.3.0".to_string()))
}

/// `account_update`: change an account's authorities or voting options in place.
///
/// The operation replaces the whole options block, so [`resolve`](Self::resolve) reads the
/// account's current options and changes only the fields set here. When only authorities change,
/// the options are left out of the operation and nothing is read. When nothing at all is set, the
/// current options are sent back unchanged, which the node refuses as a no-op.
///
/// Votes are REPLACED by `votes`: a caller that adds or removes one vote reads the account's votes
/// itself and passes the whole new list.
pub struct AccountUpdate {
    pub account: AccountId,
    /// The new owner authority; the transaction is then signed by the OWNER authority.
    pub owner: Option<Authority>,
    pub active: Option<Authority>,
    pub memo_key: Option<String>,
    /// The proxy the account's votes follow (`1.2.5` is "no proxy").
    pub voting_account: Option<AccountId>,
    pub num_witness: Option<u16>,
    pub num_committee: Option<u16>,
    /// Vote ids like `1:26`; the whole list the account votes for afterwards.
    pub votes: Option<Vec<String>>,
}

impl AccountUpdate {
    /// The operation, reading the account's current options when they change.
    pub async fn resolve<R: NodeReads>(
        self,
        reads: &mut R,
    ) -> Result<Operation, BuildError<R::Error>> {
        let has_option_changes = self.memo_key.is_some()
            || self.voting_account.is_some()
            || self.num_witness.is_some()
            || self.num_committee.is_some()
            || self.votes.is_some();
        let has_authority_changes = self.owner.is_some() || self.active.is_some();

        // Options round-trip only when they change (or nothing was set at all,
        // preserving the historical no-op-update behaviour of this builder).
        let new_options = if has_option_changes || !has_authority_changes {
            let mut options = read_account(reads, &self.account.0).await?.options;

            if let Some(memo_key) = self.memo_key {
                options.memo_key = memo_key;
            }
            if let Some(voting_account) = self.voting_account {
                options.voting_account = voting_account;
            }
            if let Some(num_witness) = self.num_witness {
                options.num_witness = num_witness;
            }
            if let Some(num_committee) = self.num_committee {
                options.num_committee = num_committee;
            }
            if let Some(votes) = self.votes {
                options.votes = votes;
            }
            Some(options)
        } else {
            None
        };

        Ok(Operation::account_update(AccountUpdateOperation {
            fee: core_fee(),
            account: self.account,
            owner: self.owner,
            active: self.active,
            new_options,
            extensions: AccountUpdateOperationExt {
                null_ext: None,
                owner_special_authority: None,
                active_special_authority: None,
            },
        }))
    }
}

/// Builder for `account_update`: change an account's voting options in place.
///
/// Only the setters you call move; everything else is carried over from the account's current
/// options. Nothing set means no change, which the node will reject, so set at least one.
#[cfg(feature = "session")]
pub struct AccountUpdateRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    owner: Option<Authority>,
    active: Option<Authority>,
    memo_key: Option<String>,
    voting_account: Option<String>,
    num_witness: Option<u16>,
    num_committee: Option<u16>,
    votes: Option<Vec<String>>,
}

#[cfg(feature = "session")]
impl<'session> AccountUpdateRequest<'session> {
    pub(super) fn new(session: &'session mut GrapheneSession, account: impl Into<String>) -> Self {
        Self {
            session,
            account: account.into(),
            owner: None,
            active: None,
            memo_key: None,
            voting_account: None,
            num_witness: None,
            num_committee: None,
            votes: None,
        }
    }

    /// Replace the owner authority (weighted keys/accounts). The transaction must be
    /// signed with the account's OWNER authority, not active.
    pub fn owner(mut self, authority: Authority) -> Self {
        self.owner = Some(authority);
        self
    }

    /// Replace the active authority (weighted keys/accounts). Signable by the account's
    /// active or owner authority.
    pub fn active(mut self, authority: Authority) -> Self {
        self.active = Some(authority);
        self
    }

    /// Set the memo key (used to encrypt memos, not for spending or authority).
    pub fn memo_key(mut self, memo_key: impl Into<String>) -> Self {
        self.memo_key = Some(memo_key.into());
        self
    }

    /// Set the proxy account your votes follow (`1.2.5` is "no proxy", vote for yourself).
    pub fn voting_account(mut self, account_id: impl Into<String>) -> Self {
        self.voting_account = Some(account_id.into());
        self
    }

    /// How many witnesses your votes should elect.
    pub fn num_witness(mut self, num_witness: u16) -> Self {
        self.num_witness = Some(num_witness);
        self
    }

    /// How many committee members your votes should elect.
    pub fn num_committee(mut self, num_committee: u16) -> Self {
        self.num_committee = Some(num_committee);
        self
    }

    /// Replace the set of things you vote for (vote ids like `1:26`).
    pub fn votes<I, S>(mut self, votes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.votes = Some(votes.into_iter().map(Into::into).collect());
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let update = AccountUpdate {
            account: AccountId(self.account),
            owner: self.owner,
            active: self.active,
            memo_key: self.memo_key,
            voting_account: self.voting_account.map(AccountId),
            num_witness: self.num_witness,
            num_committee: self.num_committee,
            votes: self.votes,
        };
        let mut database = DatabaseApi {
            session: self.session,
        };
        let operation = update.resolve(&mut database).await?;

        prepare_operation(database.session, operation).await
    }
}

/// Build a single-key authority (one key, weight 1, threshold 1). Used for account creation and for
/// the owner of a blind output/input.
#[cfg(feature = "session")]
pub(super) fn single_key_authority(key: String) -> Authority {
    Authority {
        weight_threshold: 1,
        account_auths: vec![],
        key_auths: vec![(key, 1)],
        address_auths: vec![],
    }
}

/// `account_create`: `registrar` pays for a new account `name`.
///
/// The new account votes for nobody and follows the default proxy (`1.2.5`).
pub struct AccountCreate {
    pub registrar: AccountId,
    pub name: String,
    /// The referring account; the registrar when it has no other.
    pub referrer: AccountId,
    /// The referrer's cut in hundredths of a percent.
    pub referrer_percent: u16,
    pub owner: Authority,
    pub active: Authority,
    pub memo_key: String,
}

impl AccountCreate {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::account_create(AccountCreateOperation {
            fee: core_fee(),
            registrar: self.registrar,
            referrer: self.referrer,
            referrer_percent: self.referrer_percent,
            name: self.name,
            owner: self.owner,
            active: self.active,
            options: AccountOptions {
                memo_key: self.memo_key,
                voting_account: AccountId("1.2.5".to_string()),
                num_witness: 0,
                num_committee: 0,
                votes: vec![],
                extensions: vec![],
            },
            extensions: AccountCreateOperationExt {
                null_ext: None,
                owner_special_authority: None,
                active_special_authority: None,
                buyback_options: None,
            },
        }))
    }
}

/// Builder for `account_create`: register a new account with single-key owner/active authorities.
///
/// `.keys(k)` sets owner, active and memo to the one public key; override any with the matching
/// setter. The new account votes for nobody and follows the default proxy.
#[cfg(feature = "session")]
pub struct AccountCreateRequest<'session> {
    session: &'session mut GrapheneSession,
    registrar: String,
    name: String,
    owner_key: Option<String>,
    active_key: Option<String>,
    owner_authority: Option<Authority>,
    active_authority: Option<Authority>,
    memo_key: Option<String>,
    referrer: Option<String>,
    referrer_percent: u16,
}

#[cfg(feature = "session")]
impl<'session> AccountCreateRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        registrar: impl Into<String>,
        name: impl Into<String>,
    ) -> Self {
        Self {
            session,
            registrar: registrar.into(),
            name: name.into(),
            owner_key: None,
            active_key: None,
            owner_authority: None,
            active_authority: None,
            memo_key: None,
            referrer: None,
            referrer_percent: 0,
        }
    }

    /// Set a full weighted owner authority (accounts and/or keys). Takes precedence
    /// over `owner_key`/`keys`. With account-based authorities remember to also set
    /// `memo_key` explicitly — there is no key to default it from.
    pub fn owner_authority(mut self, authority: Authority) -> Self {
        self.owner_authority = Some(authority);
        self
    }

    /// Set a full weighted active authority (accounts and/or keys). Takes precedence
    /// over `active_key`/`keys`.
    pub fn active_authority(mut self, authority: Authority) -> Self {
        self.active_authority = Some(authority);
        self
    }

    /// Set owner and active (and, unless overridden, memo) to this one public key.
    pub fn keys(mut self, key: impl Into<String>) -> Self {
        let key = key.into();
        self.owner_key = Some(key.clone());
        self.active_key = Some(key);
        self
    }

    /// Override the owner key.
    pub fn owner_key(mut self, key: impl Into<String>) -> Self {
        self.owner_key = Some(key.into());
        self
    }

    /// Override the active key.
    pub fn active_key(mut self, key: impl Into<String>) -> Self {
        self.active_key = Some(key.into());
        self
    }

    /// Override the memo key (defaults to the active key).
    pub fn memo_key(mut self, key: impl Into<String>) -> Self {
        self.memo_key = Some(key.into());
        self
    }

    /// The referring account and its cut in hundredths of a percent (defaults to the registrar, 0%).
    pub fn referrer(mut self, referrer: impl Into<String>, percent: u16) -> Self {
        self.referrer = Some(referrer.into());
        self.referrer_percent = percent;
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let owner = match self.owner_authority {
            Some(authority) => authority,
            None => single_key_authority(
                self.owner_key
                    .ok_or(ChainApiError::MissingTransferField { field: "owner_key" })?,
            ),
        };
        let active = match self.active_authority {
            Some(authority) => authority,
            None => single_key_authority(self.active_key.clone().ok_or(
                ChainApiError::MissingTransferField {
                    field: "active_key",
                },
            )?),
        };
        let memo_key = self
            .memo_key
            .or(self.active_key)
            .ok_or(ChainApiError::MissingTransferField { field: "memo_key" })?;
        let referrer = self.referrer.unwrap_or_else(|| self.registrar.clone());

        let operation = AccountCreate {
            registrar: AccountId(self.registrar),
            name: self.name,
            referrer: AccountId(referrer),
            referrer_percent: self.referrer_percent,
            owner,
            active,
            memo_key,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `account_upgrade`: turn an account into a lifetime member.
pub struct AccountUpgrade {
    pub account: AccountId,
    pub upgrade_to_lifetime_member: bool,
}

impl AccountUpgrade {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::account_upgrade(AccountUpgradeOperation {
            fee: core_fee(),
            account_to_upgrade: self.account,
            upgrade_to_lifetime_member: self.upgrade_to_lifetime_member,
            extensions: vec![],
        }))
    }
}

/// Builder for `account_upgrade`: turn an account into a lifetime member.
#[cfg(feature = "session")]
pub struct AccountUpgradeRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    upgrade_to_lifetime_member: bool,
}

#[cfg(feature = "session")]
impl<'session> AccountUpgradeRequest<'session> {
    pub(super) fn new(session: &'session mut GrapheneSession, account: impl Into<String>) -> Self {
        Self {
            session,
            account: account.into(),
            upgrade_to_lifetime_member: true,
        }
    }

    /// Whether to upgrade to lifetime membership (default true).
    pub fn lifetime_member(mut self, upgrade: bool) -> Self {
        self.upgrade_to_lifetime_member = upgrade;
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = AccountUpgrade {
            account: AccountId(self.account),
            upgrade_to_lifetime_member: self.upgrade_to_lifetime_member,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `account_whitelist`: `authorizing_account` lists `account_to_list`.
///
/// `new_listing` is a bitfield: `0` no listing, `1` white-listed, `2` black-listed.
pub struct AccountWhitelist {
    pub authorizing_account: AccountId,
    pub account_to_list: AccountId,
    pub new_listing: u8,
}

impl AccountWhitelist {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::account_whitelist(AccountWhitelistOperation {
            fee: core_fee(),
            authorizing_account: self.authorizing_account,
            account_to_list: self.account_to_list,
            new_listing: self.new_listing,
            extensions: vec![],
        }))
    }
}

/// Builder for `account_whitelist`: `authorizing_account` lists `account_to_list`.
///
/// The listing flag is a bitfield: `0` no listing, `1` white-listed, `2` black-listed.
#[cfg(feature = "session")]
pub struct AccountWhitelistRequest<'session> {
    session: &'session mut GrapheneSession,
    authorizing_account: String,
    account_to_list: String,
    new_listing: u8,
}

#[cfg(feature = "session")]
impl<'session> AccountWhitelistRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        authorizing_account: impl Into<String>,
        account_to_list: impl Into<String>,
    ) -> Self {
        Self {
            session,
            authorizing_account: authorizing_account.into(),
            account_to_list: account_to_list.into(),
            new_listing: 0,
        }
    }

    /// Set the raw listing bitfield (0 none, 1 white, 2 black).
    pub fn listing(mut self, new_listing: u8) -> Self {
        self.new_listing = new_listing;
        self
    }

    /// White-list the account.
    pub fn white_listed(mut self) -> Self {
        self.new_listing = 1;
        self
    }

    /// Black-list the account.
    pub fn black_listed(mut self) -> Self {
        self.new_listing = 2;
        self
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = AccountWhitelist {
            authorizing_account: AccountId(self.authorizing_account),
            account_to_list: AccountId(self.account_to_list),
            new_listing: self.new_listing,
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}

/// `account_transfer`: hand an account over to a new owner account. This gives away control of
/// the account.
pub struct AccountTransfer {
    pub account: AccountId,
    pub new_owner: AccountId,
}

impl AccountTransfer {
    pub fn operation(self) -> Result<Operation, ChainApiError> {
        Ok(Operation::account_transfer(AccountTransferOperation {
            fee: core_fee(),
            account_id: self.account,
            new_owner: self.new_owner,
            extensions: vec![],
        }))
    }
}

/// Builder for `account_transfer`: hand an account over to a new owner account.
///
/// This gives away control of the account; use with care.
#[cfg(feature = "session")]
pub struct AccountTransferRequest<'session> {
    session: &'session mut GrapheneSession,
    account: String,
    new_owner: String,
}

#[cfg(feature = "session")]
impl<'session> AccountTransferRequest<'session> {
    pub(super) fn new(
        session: &'session mut GrapheneSession,
        account: impl Into<String>,
        new_owner: impl Into<String>,
    ) -> Self {
        Self {
            session,
            account: account.into(),
            new_owner: new_owner.into(),
        }
    }

    pub async fn prepare(self) -> Result<PreparedTransaction, ChainApiError> {
        let operation = AccountTransfer {
            account: AccountId(self.account),
            new_owner: AccountId(self.new_owner),
        }
        .operation()?;

        prepare_operation(self.session, operation).await
    }
}
