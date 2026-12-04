# graphene-chain-api

The high-level Rust API of Open Graphene, shared by every chain, in two parts:

- **the pure part**, always compiled: the operation builders' pure steps (`build`), the reads a
  builder asks of a node (`NodeReads`) and the transaction pieces (header, fees, id, digest,
  signatures). It knows the chain and nothing else: no network, no clock, no runtime. It builds
  natively and for `wasm32-unknown-unknown`. This is where a new caller starts.
- **the session** (feature `session`, on by default): the node client on `GrapheneSession`, i.e.
  database, history, orders and crypto queries, live subscriptions, broadcast, and the fluent
  `*Request` builders whose `prepare()` runs the pure part against the session. It is kept for
  the callers who use it today (servers, cells, `mirrornet-sdk`) and is not where new callers
  start; see [Direction](#direction).

This directory is not a crate of its own. Each chain has a thin crate that builds this source
against its generated bindings:

| Crate | Bindings | Default features | Pure set |
|---|---|---|---|
| `graphene-chain-mirrornet-api` | `graphene-chain-mirrornet-bindings` | `bitshares7`, `low-s`, `session` | `--no-default-features --features bitshares7,low-s` |
| `graphene-chain-bitshares-api` | `graphene-chain-bitshares-bindings` | `bitshares7`, `session` | `--no-default-features --features bitshares7` |
| `graphene-chain-rsquared-api` | `graphene-chain-rsquared-bindings` | `session` | `--no-default-features` |

A chain crate points its `[lib] path` at `src/lib.rs` here and depends on its bindings under the
name `bindings`:

```toml
[lib]
path = "../../graphene-chain-api/src/lib.rs"

[dependencies]
bindings = { package = "graphene-chain-mirrornet-bindings", path = "../graphene-chain-mirrornet-bindings" }
```

The generated types have the same names on every Graphene chain, but they are distinct types in
each bindings crate, so the source is compiled once per chain rather than made generic over them.

## The `bitshares7` feature

Turns on what BitShares 7 has and older Graphene chains such as R-Squared lack: blind transfers,
collateral bids and call order options, credit offers and deals, limit order updates and options,
liquidity pools, samet funds, and the witness signature in `get_block_header`. A chain crate
enables it when its bindings have these operations.

Chain constants come from the bindings: `CHAIN_NAME`, `CHAIN_ID` (the genesis hash) and
`PUBLIC_KEY_PREFIX`. Code and tests in this source must not assume one chain's prefix, operation
numbering or chain id.

## Networks

One chain has several networks (mainnet, testnet, a local node), each with its own genesis and so
its own chain id. `CHAIN_ID` is only the network the bindings were generated against. A prepared
transaction or transfer signs for the chain id the node reported when it was prepared
(`PreparedTransaction::chain_id`), so the same code signs correctly on every network; pass
`expected_chain_id` to `connect` to refuse the wrong one.

Signers that hold their keys elsewhere (a vault, a hardware key) sign
`PreparedTransaction::digest` and hand the signatures back through `with_signatures`.

Methods of a chain's own `database` API that have no typed request here are reachable through
`DatabaseApi::call`, with the generated `rpc::database::<method>` parameters and parser.

## Sending without holding the session

`NetworkBroadcastApi::submit_transaction_with_callback` waits only until the node accepts or
refuses a transaction. `poll_broadcast_confirmation` then waits a bounded time for its
confirmation, which carries the operation results (blocks do not). Between polls the session
serves other calls; notices that arrive meanwhile are buffered.

A transaction has an id before it is sent (`PreparedTransaction::id`, `transaction_id`), and
`PreparedTransaction::head_block_number` is the block a search for it starts after.
`DatabaseApi::wait_for_inclusion` and `find_transaction_in_block` look for it without sending it
again, e.g. after a crash, from a signed transaction kept as JSON
(`SignedTransactionEnvelope::from_signed_transaction`). `TransactionBuilder::max_fee` refuses a
transaction the node prices above a limit.

## The pure part and the session

| Feature | What it adds | What it pulls in |
|---|---|---|
| (none) | `build`, `NodeReads`, `BuildError`, `transaction_header`, `transaction_from_header`, `write_fees`, `ensure_fees_within`, `transaction_id`, `PreparedTransaction` (`new`, `id`, `digest`, `with_signatures`), `SignedTransactionEnvelope`, `is_accepted_signature` | the bindings, `open-graphene-core`, `open-graphene-fc` without `signing`, serde, sha2 |
| `signing` | `sign_with_wif`, `sign_with_wifs`, the checks of which key made a signature | the C `secp256k1` (needs a C toolchain for the target) |
| `session` | `ChainApi`, `GrapheneSession`, every query API, live subscriptions, broadcast, `OperationsApi` and the `*Request` builders, `TransactionBuilder`, `NodeReads` for `DatabaseApi` | `signing`, `open-graphene-transport`, tokio, tokio-tungstenite with native TLS |

What the pure part MAY contain: the chain's knowledge, as functions of values. Operations and
their serialization, the rules of each builder (defaults, validation, names and decimals turned
into ids and raw amounts), the transaction's header, id and digest, writing fees, checking a
signature's shape. A trait the library defines and a caller implements (`NodeReads`) is fine.

What it MUST NOT contain: a network client or sockets, a runtime (tokio or any other), the system
clock (`SystemTime`, `Instant::now`), sleeping, threads, OS randomness, global mutable state
(`static mut`, `OnceLock`, `thread_local!`, a `Mutex` in a static), the environment or files, and
the C curve. The time a builder needs comes from the head block the node reports; randomness
(the memo nonce) comes from the caller (`open_graphene_fc::memo_nonce_from`).

### Builders

Every operation builder has a pure step in `build`, named after its operation
(`build::TicketCreate`, `build::Transfer`, ...), with public fields:

- 59 build from values alone: `operation(self) -> Result<Operation, ChainApiError>`. The fee is
  left at zero in the core asset (the sold asset for a limit order).
- 12 start from a person's words and ask the node through `NodeReads`:
  `resolve(self, &mut reads)`. They are `Transfer` (names, symbols, a decimal amount),
  `AccountUpdate` and `AssetUpdate` (they replace a whole options block, so they read the current
  one), `ProposalCreate` (prices the proposed operations, reads the head block),
  `ProposalUpdate` (approver names), and `LimitOrderCreate`, `LimitOrderUpdate`,
  `CreditOfferCreate`, `CustomAuthorityCreate`, `VestingBalanceCreate`,
  `WithdrawPermissionCreate` and `WithdrawPermissionUpdate`, which read the head block (and the
  custom authority's lifetime cap) only when the caller leaves a time to its default.

`NodeReads` has five reads: `account` (name or id), `asset` (symbol or id),
`dynamic_global_properties`, `global_properties` and `required_fees`. Its methods are `async fn`
without a `Send` bound and assume no runtime, so a caller on one thread or in a browser implements
it as it is. A read that finds nothing gives `Ok(None)` and the builder refuses
(`AccountNotFound`, `AssetNotFound`); a read that fails gives the caller's own error back in
`BuildError::Read`, untouched. A refusal of the builder is `BuildError::Refused`.

The session's `*Request::prepare()` fills the same pure step and prices the result, so the two
paths cannot drift apart: `operations/parity.rs` checks both against the operations the session
path built before the split (`goldens/`).

### A caller with its own network client: the transfer

The order is: resolve, seal the memo in the vault, attach it, price (the fee depends on the
memo's size), build the transaction, sign in the vault, send.

```rust,ignore
use graphene_chain_mirrornet_api::build::{Transfer, TransferAmount};
use graphene_chain_mirrornet_api::{
    PreparedTransaction, ensure_fees_within, transaction_from_header, transaction_header,
    write_fees,
};

// `port` is the caller's network client; it implements `NodeReads`.
let resolved = Transfer {
    from: "alice".to_string(),
    to: "bob".to_string(),
    amount: TransferAmount::Decimal {
        amount: "1.25".to_string(),
        asset: "MBT".to_string(),
    },
    fee_asset: None,
    memo: None,
}
.resolve(&mut port)
.await?;

// The vault seals the memo from `resolved.from_memo_key` for `resolved.to_memo_key`; the library
// checks only that the memo names those two keys.
let memo = vault.seal_memo(&resolved.from_memo_key, &resolved.to_memo_key, "rent")?;
let resolved = resolved.with_memo(memo)?;

let mut operations = vec![resolved.operation()];
let fees = port.required_fees(&operations, &resolved.fee_asset_id).await?;
ensure_fees_within(&fees, max_fee)?;
write_fees(&mut operations, fees)?;

let head = port.dynamic_global_properties().await?;
let header = transaction_header(&head, Duration::from_secs(60))?;
let prepared = PreparedTransaction::new(
    transaction_from_header(header, operations),
    port.chain_id(),
    u64::from(head.head_block_number),
);

// The vault signs `prepared.digest()` (or the whole transaction) and hands back 65-byte
// compact signatures; `with_signatures` refuses one the chain's nodes would refuse.
let signed = prepared.with_signatures(vault.sign(&prepared)?)?;
port.send(signed.transaction_json()?).await?;
```

`prepared.id()` is known before sending, and `head_block_number` is where a search for the
transaction starts after a lost answer. A sender's balance check (`TransferRequest::prepare` does
one) is `open_graphene_core::ensure_sufficient_balance` once the fee is known.

### What the partial builders leave to the caller

- `AccountUpdate`: `votes` REPLACES the account's vote list. Adding or removing one vote (the old
  wallet's `vote_for_witness`, `vote_for_committee_member`, `set_voting_proxy`) means reading the
  account's options and passing the whole new list.
- `ProposalCreate`: the proposed operations come built (from other pure steps); proposing a change
  of chain parameters or fees means reading the current parameters and merging the change into
  `CommitteeMemberUpdateGlobalParameters::new_parameters`, which takes the WHOLE set.
- `AssetIssue`, `OverrideTransfer`, `HtlcCreate`, `WithdrawPermissionClaim`: they take a memo the
  caller sealed; these builders take account ids, so the caller reads the receiver's memo key
  itself. Only `Transfer` reads the memo keys for the caller.
- `HtlcCreate` takes the preimage's hash and size; hashing a secret is the caller's (the session
  builder hashes with SHA-256).
- `BalanceClaim`: finding the balances a key owns and choosing the key are the caller's.
- `Custom`: the encoding of `data` (e.g. account storage) is the caller's.
- The blind transfers: commitments, range proofs and blinding factors are the caller's.

### How the rule is kept

`.github/workflows/ci.yml` runs `.github/scripts/pure-part.sh` on every push: for each chain, the
pure set is linted, tested and built natively and for `wasm32-unknown-unknown`; `cargo tree` of
the pure set (native and wasm32) must hold none of tokio, tokio-tungstenite, tungstenite, mio,
socket2, hyper, reqwest, native-tls, openssl, rustls, ring, secp256k1, getrandom, rand,
async-std, smol, js-sys, web-sys or wasm-bindgen; and `check_pure_source.py` reads the source the
pure set compiles (following `mod` lines, skipping modules gated behind `session`, `signing` or
`test`) and refuses the clock, sleeping, threads, sockets, runtimes, OS randomness, global
mutable state, the environment and files.

How it can be fooled: the source check is textual. It does not see what a macro from a dependency
expands to, nor the source of dependencies (only their names in the tree), so a crate not on the
list that does the same (another runtime, another TLS library) passes until it is added. A test
module must sit at the end of its file: everything after its `#[cfg(test)]` line is skipped, so
code put after a test module escapes the check. An item gated `#[cfg(feature = "session")]` inside
a pure file is still checked (stricter than needed), but a whole module is skipped as soon as its
`mod` line is gated, so the gate on the `mod` line is what to review.

### Direction

The session-based client is kept for the callers who use it today (servers, cells, the provider,
`mirrornet-sdk`) and retires over time. A new caller brings its own network client (its ports),
implements `NodeReads` and uses the pure part. Mirrornet's own operations (rooms, members, cards,
fee grants, tabs) get pure builders here when their wallet methods are built, so the SDK's logic
moves into the library as well.

