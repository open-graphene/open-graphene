# Protocol reference vectors

`protocol-vectors.json` is shared by Rust integration tests and TypeScript tests.
All private key material here is deliberately public test data (`01` repeated 32
times), unrelated to an account or environment secret. Tests never load `.env`.

Sources and resolutions:

- Generic object ID: Graphene `libraries/protocol/include/graphene/protocol/object_id.hpp`
  (mirrornet-core, BitShares), also BitShares `ObjectId.js`. The numeric packing and
  little-endian u64 give `1.2.345 -> 5901000000000201`. Typed account IDs use `d902`.
  This exposed and fixed the Rust generator's accidental instance-only encoding of
  generic IDs.
- Integer bytes follow fixed-width little-endian C++/Rust encoding. The decimal
  input strings deliberately retain values beyond JavaScript's safe number range.
- Transfer bytes: existing Rust `tests/fc.rs` and the historical offline
  bitsharesjs vector documented in `SIGNATURE-FORMAT.md`. The digest is SHA256 of
  the current chain ID followed by those bytes, checked independently in Rust
  and TypeScript. No new JS/C++ execution is claimed by extracting those vectors.
- Signature: existing public `[1; 32]` Rust signing fixture, with its own historical
  digest (not the digest of the current-chain transfer above). Verified by signing
  and recovering its public key without secrets. Nodes accept only signatures
  that pass `fc::ecc::public_key::is_canonical`
  (`libraries/fc/src/crypto/elliptic_common.cpp`). BitShares and R-Squared want no
  high bit in the first byte of r and s and minimal DER, the same rule as the
  original bitsharesjs `signature.js` (`graphene-legacy`). Mirrornet wants low-S only
  (`low-s`). This fixture signature passes both.

- Mirrornet operation vectors: `node scripts/fc-parity-vectors.mjs --mirrornet [--rich] --live
--node=ws://127.0.0.1:8090`, compared with the Rust FC oracle and with a local
  mirrornet-core node (the `sc14` branch, with the low-S rule, tabs whose payee takes a
  payout up to a cheque's total (RL-9), tab top-ups and close requests (RL-10, RL-11), fee grant
  budgets in several assets, the room guards and key room owner as plain fields, and fee grant
  trees: an account or a key as grantor and caller, `delegation_levels` (SC-14)), as no
  public Mirrornet node answers these calls. All 93
  nonvirtual operations, data rooms, fee grants and tabs included, matched natively; the rich
  vectors set every optional field (`expected_epoch`, `expected_revision`, `owner_key`, a budget
  per period, the payout of `tab_close`). The
  operations Mirrornet keeps unchanged from
  BitShares 7.0.4 are also checked against the natively confirmed BitShares vectors;
  `parity.test.mjs` lists the ones it adds or changes.

Unresolved IR types and unsupported FC values remain explicit capability gaps;
they must never be converted into successful serializers merely to compile TS.
