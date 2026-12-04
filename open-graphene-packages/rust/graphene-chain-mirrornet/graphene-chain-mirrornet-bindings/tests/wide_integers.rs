//! Mirrornet's 64-bit integers as the generator's rule writes them in JSON
//! (`open-graphene-gen-bindings-rs`, `wide_integers.rs`): an amount (`share_type`) as a number
//! within ±(2^53 − 1), every other one as a decimal string.
//!
//! These tests read the spec the bindings come from. They fail when the spec gains a signed
//! 64-bit integer that is no `share_type`, or when the chain's cap on amounts no longer fits
//! 2^53: either would change how a value reaches the node and every client, so it is a decision
//! to take, not something to regenerate past.

use std::path::Path;

use serde_json::Value;

/// The largest integer every JSON client reads exactly: 2^53 − 1.
const LARGEST_SAFE_INTEGER: i64 = (1 << 53) - 1;

/// Every signed 64-bit integer of the spec that is no `share_type`, by where it lies, in sorted
/// order. Each is written as a decimal string.
///
/// - The three arguments of a custom authority's restriction (`argument_type`), which compare a
///   value of an operation: a bare number, a set of them and a variant's tag.
/// - The `excess` parameter of the crypto API's `verify_sum`; an RPC parameter keeps its Rust
///   integer and goes to the node as a number.
/// - A witness's count of missed blocks (`witness_object.total_missed`), read with the witness
///   (`get_witnesses`, the wallet's `get_witness`); the node only ever sends it.
const PLAIN_SIGNED_INTEGERS: [&str; 5] = [
    "/rpcMethods/verify_sum/params/excess",
    "/staticVariants/argument_type/variants/flat_set<int64_t>/inner",
    "/staticVariants/argument_type/variants/int64_t",
    "/staticVariants/argument_type/variants/variant_assert_argument_type/first",
    "/structs/witness_object/fields/total_missed",
];

fn spec() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../graphene-chain-mirrornet-spec/dist/mirrornet.open-graphene.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} cannot be read: {error}", path.display()));

    serde_json::from_str(&text).unwrap()
}

/// Every `int64` of `value` that is no `share_type`, by the keys and names on the way to it: an
/// item of a list is named by its `name`, and a field's `type` adds no step.
fn plain_signed_integers(value: &Value, path: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(fields) => {
            let is_int64 = fields.get("kind").and_then(Value::as_str) == Some("int64");
            let is_share_type = fields.get("shareType").and_then(Value::as_bool) == Some(true);
            if is_int64 && !is_share_type {
                found.push(path.to_owned());
            }

            for (key, inner) in fields {
                let inner_path = match key.as_str() {
                    "type" => path.to_owned(),
                    _ => format!("{path}/{key}"),
                };

                plain_signed_integers(inner, &inner_path, found);
            }
        }
        Value::Array(items) => {
            for item in items {
                let item_path = match item.get("name").and_then(Value::as_str) {
                    Some(name) => format!("{path}/{name}"),
                    None => path.to_owned(),
                };

                plain_signed_integers(item, &item_path, found);
            }
        }
        _ => {}
    }
}

#[test]
fn the_chains_cap_on_amounts_fits_a_json_number_every_client_reads_exactly() {
    let spec = spec();

    let cap = spec["chain"]["maxShareSupply"]
        .as_i64()
        .expect("the spec gives the chain's maxShareSupply");

    assert!(cap <= LARGEST_SAFE_INTEGER, "{cap} is beyond 2^53 - 1");
}

#[test]
fn every_signed_64_bit_integer_is_an_amount_but_the_known_plain_ones() {
    let spec = spec();
    let mut found = Vec::new();

    plain_signed_integers(&spec, "", &mut found);
    found.sort();

    assert_eq!(found, PLAIN_SIGNED_INTEGERS);
}
