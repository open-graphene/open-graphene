//! Chain addresses: the short `RIPEMD160(SHA512(public_key))` fingerprint of a public key.
//!
//! A verbatim port of bitsharesjs `PublicKey.toAddressString`. Addresses are rarely needed on
//! modern Graphene chains (authorities name keys, not addresses), but the type is here for parity
//! and for the legacy `address_auths` slot.

use ripemd::{Digest, Ripemd160};
use sha2::Sha512;

use crate::{FcSerializeError, PublicKey, Result, with_any_prefix};

/// A 20-byte chain address derived from a public key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address([u8; 20]);

impl Address {
    /// Derive the address of `public_key`: `RIPEMD160(SHA512(compressed_pubkey))`.
    pub fn from_public_key(public_key: &PublicKey) -> Self {
        let sha = Sha512::digest(public_key.as_bytes());
        let mut addy = [0u8; 20];
        addy.copy_from_slice(&Ripemd160::digest(sha));
        Self(addy)
    }

    /// Wrap 20 raw address bytes.
    pub fn from_bytes(bytes: [u8; 20]) -> Self {
        Self(bytes)
    }

    /// Parse a chain address string. Pass the chain `prefix` (e.g. `"BTS"`) to require it, or `None`
    /// to accept whatever prefix the string carries.
    pub fn from_string(value: &str, prefix: Option<&str>) -> Result<Self> {
        match prefix {
            Some(prefix) => {
                let body = value.strip_prefix(prefix).ok_or_else(|| {
                    invalid_address(value, Some(prefix), "address prefix mismatch")
                })?;

                decode_address_body(value, body, Some(prefix))
            }
            None => with_any_prefix(value, |body| decode_address_body(value, body, None)),
        }
    }

    /// Render as the chain address string (e.g. `BTSabc...`) under `prefix`.
    pub fn to_prefixed_string(&self, prefix: &str) -> String {
        let checksum = Ripemd160::digest(self.0);
        let mut payload = Vec::with_capacity(24);
        payload.extend_from_slice(&self.0);
        payload.extend_from_slice(&checksum[..4]);
        format!("{prefix}{}", bs58::encode(payload).into_string())
    }

    /// The raw 20 address bytes.
    pub fn as_bytes(&self) -> &[u8; 20] {
        &self.0
    }
}

/// Decodes `body`, the base58 part of the address `value` after its prefix: 20 address bytes and a
/// 4-byte RIPEMD160 checksum.
fn decode_address_body(value: &str, body: &str, prefix: Option<&str>) -> Result<Address> {
    let payload = bs58::decode(body)
        .into_vec()
        .map_err(|_| invalid_address(value, prefix, "address is not valid base58"))?;
    if payload.len() != 24 {
        return Err(invalid_address(
            value,
            prefix,
            "address has the wrong length",
        ));
    }

    let (addy, checksum) = payload.split_at(20);
    if Ripemd160::digest(addy)[..4] != checksum[..4] {
        return Err(invalid_address(
            value,
            prefix,
            "RIPEMD160 checksum mismatch",
        ));
    }

    let mut bytes = [0u8; 20];
    bytes.copy_from_slice(addy);

    Ok(Address(bytes))
}

fn invalid_address(value: &str, prefix: Option<&str>, reason: &'static str) -> FcSerializeError {
    FcSerializeError::InvalidPublicKey {
        value: value.to_string(),
        expected_prefix: prefix.map(str::to_string),
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The compressed secp256k1 generator point: any valid key does, and reading it needs no curve.
    fn sample_key() -> PublicKey {
        PublicKey::from_hex("0279be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798")
            .unwrap()
    }

    #[test]
    fn address_string_round_trips_under_prefix() {
        let address = Address::from_public_key(&sample_key());
        let text = address.to_prefixed_string("BTS");
        assert!(text.starts_with("BTS"));
        assert_eq!(Address::from_string(&text, Some("BTS")).unwrap(), address);
    }

    #[test]
    fn round_trips_without_an_explicit_prefix() {
        let address = Address::from_public_key(&sample_key());
        let text = address.to_prefixed_string("GPH");
        assert_eq!(Address::from_string(&text, None).unwrap(), address);
    }

    /// Base58 has letters, so a body may start with them, right after the prefix's letters: the
    /// parse without a prefix must not take them for part of the prefix.
    #[test]
    fn an_address_whose_body_starts_with_letters_parses_without_a_prefix() {
        let starts_with_a_letter = (0u8..=255)
            .map(|byte| Address::from_bytes([byte; 20]))
            .find(|address| {
                let text = address.to_prefixed_string("MBT");
                text[3..].starts_with(|character: char| character.is_ascii_alphabetic())
            })
            .expect("some address body starts with a letter");
        let text = starts_with_a_letter.to_prefixed_string("MBT");

        assert_eq!(
            Address::from_string(&text, None).unwrap(),
            starts_with_a_letter
        );
        assert_eq!(
            Address::from_string(&text, Some("MBT")).unwrap(),
            starts_with_a_letter
        );
    }

    #[test]
    fn rejects_a_wrong_prefix() {
        let text = Address::from_public_key(&sample_key()).to_prefixed_string("BTS");
        assert!(Address::from_string(&text, Some("GPH")).is_err());
    }

    #[test]
    fn rejects_a_corrupted_checksum() {
        let text = Address::from_public_key(&sample_key()).to_prefixed_string("BTS");
        let mut corrupted = text.into_bytes();
        let last = corrupted.len() - 1;
        corrupted[last] = if corrupted[last] == b'A' { b'B' } else { b'A' };
        let corrupted = String::from_utf8(corrupted).unwrap();
        assert!(Address::from_string(&corrupted, Some("BTS")).is_err());
    }

    #[test]
    fn derivation_is_deterministic_and_twenty_bytes() {
        let key = sample_key();
        assert_eq!(
            Address::from_public_key(&key),
            Address::from_public_key(&key)
        );
        assert_eq!(Address::from_public_key(&key).as_bytes().len(), 20);
    }
}
