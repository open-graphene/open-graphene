use ripemd::Digest;
#[cfg(feature = "signing")]
use secp256k1::ecdsa::{RecoverableSignature, RecoveryId};
#[cfg(feature = "signing")]
use secp256k1::{Message, Secp256k1, SecretKey};
use sha2::Sha256;
#[cfg(feature = "signing")]
use zeroize::Zeroize;

pub mod address;
#[cfg(feature = "signing")]
pub mod brainkey;
pub mod hash;
pub mod keys;
#[cfg(feature = "signing")]
pub mod login;
#[cfg(feature = "signing")]
pub mod memo;
pub mod memo_nonce;
#[cfg(feature = "signing")]
pub mod signature;
pub mod void;
pub use address::Address;
#[cfg(feature = "signing")]
pub use brainkey::{BrainKey, SUGGESTED_BRAIN_KEY_WORDS};
#[cfg(feature = "signing")]
pub use keys::PrivateKey;
pub use keys::PublicKey;
#[cfg(feature = "signing")]
pub use login::{AccountKeys, account_role_key};
#[cfg(feature = "signing")]
pub use memo::{decrypt_with_checksum, encrypt_with_checksum, unique_nonce};
pub use memo_nonce::memo_nonce_from;
#[cfg(feature = "signing")]
pub use signature::Signature;
pub use void::VoidT;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FcSerializeError {
    InvalidProtocolObjectId {
        value: String,
        expected_space: Option<u32>,
        expected_type: Option<u32>,
    },
    InvalidPublicKey {
        value: String,
        expected_prefix: Option<String>,
        reason: &'static str,
    },
    InvalidTimePointSec {
        value: String,
        reason: &'static str,
    },
    InvalidVoteId {
        value: String,
        reason: &'static str,
    },
    InvalidFixedBytes {
        type_name: &'static str,
        expected_len: usize,
        actual_len: usize,
    },
    InvalidChainId {
        value: String,
        reason: &'static str,
    },
    InvalidPrivateKey {
        reason: &'static str,
    },
    SigningFailed {
        reason: &'static str,
    },
    MemoDecryptFailed {
        reason: &'static str,
    },
    UnsupportedVariant {
        variant: &'static str,
    },
    UnsupportedValue {
        type_name: &'static str,
        reason: &'static str,
    },
}

impl std::fmt::Display for FcSerializeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidProtocolObjectId {
                value,
                expected_space,
                expected_type,
            } => write!(
                f,
                "invalid protocol object id `{value}` for expected space {expected_space:?} and type {expected_type:?}"
            ),
            Self::InvalidPublicKey {
                value,
                expected_prefix,
                reason,
            } => write!(
                f,
                "invalid public key `{value}` for expected prefix {expected_prefix:?}: {reason}"
            ),
            Self::InvalidTimePointSec { value, reason } => {
                write!(f, "invalid time_point_sec `{value}`: {reason}")
            }
            Self::InvalidVoteId { value, reason } => {
                write!(f, "invalid vote id `{value}`: {reason}")
            }
            Self::InvalidFixedBytes {
                type_name,
                expected_len,
                actual_len,
            } => write!(
                f,
                "invalid fixed bytes `{type_name}`: expected {expected_len} bytes, got {actual_len}"
            ),
            Self::InvalidChainId { value, reason } => {
                write!(f, "invalid chain id `{value}`: {reason}")
            }
            Self::InvalidPrivateKey { reason } => write!(f, "invalid private key: {reason}"),
            Self::SigningFailed { reason } => write!(f, "signing failed: {reason}"),
            Self::MemoDecryptFailed { reason } => write!(f, "memo decrypt failed: {reason}"),
            Self::UnsupportedVariant { variant } => {
                write!(
                    f,
                    "FC serialization is not implemented for variant `{variant}`"
                )
            }
            Self::UnsupportedValue { type_name, reason } => {
                write!(
                    f,
                    "FC serialization is not implemented for `{type_name}`: {reason}"
                )
            }
        }
    }
}

impl std::error::Error for FcSerializeError {}

pub type Result<T> = std::result::Result<T, FcSerializeError>;

pub trait FcSerialize {
    fn fc_serialize(&self, out: &mut Vec<u8>) -> Result<()>;

    fn to_fc_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.fc_serialize(&mut out)?;
        Ok(out)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtocolObjectIdParts {
    pub space: u32,
    pub type_id: u32,
    pub instance: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoteIdParts {
    pub type_id: u8,
    pub instance: u32,
    pub content: u32,
}

pub fn write_varint(mut value: u64, out: &mut Vec<u8>) {
    while value >= 0x80 {
        out.push(((value as u8) & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

pub fn parse_protocol_object_id(
    value: &str,
    expected_space: Option<u32>,
    expected_type: Option<u32>,
) -> Result<ProtocolObjectIdParts> {
    let parts = value.split('.').collect::<Vec<_>>();
    if parts.len() != 3
        || parts
            .iter()
            .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(invalid_protocol_object_id(
            value,
            expected_space,
            expected_type,
        ));
    }

    let space = parts[0]
        .parse::<u32>()
        .map_err(|_| invalid_protocol_object_id(value, expected_space, expected_type))?;
    let type_id = parts[1]
        .parse::<u32>()
        .map_err(|_| invalid_protocol_object_id(value, expected_space, expected_type))?;
    let instance = parts[2]
        .parse::<u64>()
        .map_err(|_| invalid_protocol_object_id(value, expected_space, expected_type))?;

    if space > u8::MAX.into()
        || type_id > u8::MAX.into()
        || instance > 0x0000_ffff_ffff_ffff
        || expected_space.is_some_and(|expected| expected != space)
        || expected_type.is_some_and(|expected| expected != type_id)
    {
        return Err(invalid_protocol_object_id(
            value,
            expected_space,
            expected_type,
        ));
    }

    Ok(ProtocolObjectIdParts {
        space,
        type_id,
        instance,
    })
}

pub fn write_protocol_object_id(
    value: &str,
    expected_space: Option<u32>,
    expected_type: Option<u32>,
    out: &mut Vec<u8>,
) -> Result<()> {
    let parts = parse_protocol_object_id(value, expected_space, expected_type)?;
    write_varint(parts.instance, out);
    Ok(())
}

/// Generic `graphene::db::object_id_type` stores the full packed u64, unlike
/// `object_id<Space, Type>`, which serializes only its varint instance.
pub fn write_object_id(value: &str, out: &mut Vec<u8>) -> Result<()> {
    let parts = parse_protocol_object_id(value, None, None)?;
    let packed = (u64::from(parts.space) << 56) | (u64::from(parts.type_id) << 48) | parts.instance;
    out.extend_from_slice(&packed.to_le_bytes());
    Ok(())
}

/// Decodes a chain public-key string. With `expected_prefix` the string must start with it; with
/// `None` it may start with any chain prefix, e.g. `BTS` or `MBT`, or none.
pub fn decode_public_key(value: &str, expected_prefix: Option<&str>) -> Result<[u8; 33]> {
    match expected_prefix {
        Some(prefix) => {
            let payload = value.strip_prefix(prefix).ok_or_else(|| {
                invalid_public_key(value, expected_prefix, "missing expected chain prefix")
            })?;

            decode_public_key_payload(value, payload, expected_prefix)
        }
        None => with_any_prefix(value, |payload| {
            decode_public_key_payload(value, payload, None)
        }),
    }
}

/// Decodes `value` with whatever chain prefix it carries. A prefix is letters, and base58 has
/// letters too, so the letters at the start cannot tell where the prefix ends: `decode` is tried
/// on the rest after each count of leading letters, shortest prefix first, and the first payload
/// whose length and checksum hold wins. The checksum makes a wrong split practically impossible.
/// Without any split that decodes, the error is the one of the whole string read without a prefix.
pub(crate) fn with_any_prefix<T>(value: &str, decode: impl Fn(&str) -> Result<T>) -> Result<T> {
    let leading_letters = value
        .find(|character: char| !character.is_ascii_alphabetic())
        .unwrap_or(value.len());

    for prefix_length in 1..=leading_letters {
        if let Ok(decoded) = decode(&value[prefix_length..]) {
            return Ok(decoded);
        }
    }

    decode(value)
}

/// Decodes `payload`, the base58 part of `value` after its prefix: 33 bytes of a compressed key and
/// a 4-byte RIPEMD160 checksum.
fn decode_public_key_payload(
    value: &str,
    payload: &str,
    expected_prefix: Option<&str>,
) -> Result<[u8; 33]> {
    let decoded = bs58::decode(payload)
        .into_vec()
        .map_err(|_| invalid_public_key(value, expected_prefix, "base58 payload is invalid"))?;

    if decoded.len() != 37 {
        return Err(invalid_public_key(
            value,
            expected_prefix,
            "expected 33 byte compressed key plus 4 byte checksum",
        ));
    }

    let (key, checksum) = decoded.split_at(33);
    // GRAPHENE_NULL_KEY (33 zero bytes) is not a curve point but is legal on
    // chain — the canonical memo key of accounts that never receive memos
    // (e.g. gateway accounts governed purely by other accounts).
    let is_null_key = key.iter().all(|byte| *byte == 0);
    if !is_null_key && !matches!(key.first(), Some(0x02 | 0x03)) {
        return Err(invalid_public_key(
            value,
            expected_prefix,
            "invalid compressed public key prefix",
        ));
    }

    let digest = ripemd::Ripemd160::digest(key);
    if checksum != &digest[..4] {
        return Err(invalid_public_key(
            value,
            expected_prefix,
            "RIPEMD160 checksum mismatch",
        ));
    }

    let mut out = [0u8; 33];
    out.copy_from_slice(key);
    Ok(out)
}

pub fn write_public_key(
    value: &str,
    expected_prefix: Option<&str>,
    out: &mut Vec<u8>,
) -> Result<()> {
    out.extend_from_slice(&decode_public_key(value, expected_prefix)?);
    Ok(())
}

pub fn parse_time_point_sec(value: &str) -> Result<u32> {
    if value.len() != "YYYY-MM-DDTHH:MM:SS".len() {
        return Err(invalid_time_point_sec(
            value,
            "expected YYYY-MM-DDTHH:MM:SS",
        ));
    }

    let bytes = value.as_bytes();
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return Err(invalid_time_point_sec(
            value,
            "expected YYYY-MM-DDTHH:MM:SS",
        ));
    }

    let year = parse_fixed_digits(value, 0, 4, "year")?;
    let month = parse_fixed_digits(value, 5, 2, "month")?;
    let day = parse_fixed_digits(value, 8, 2, "day")?;
    let hour = parse_fixed_digits(value, 11, 2, "hour")?;
    let minute = parse_fixed_digits(value, 14, 2, "minute")?;
    let second = parse_fixed_digits(value, 17, 2, "second")?;

    if year < 1970 {
        return Err(invalid_time_point_sec(value, "year is before Unix epoch"));
    }
    if !(1..=12).contains(&month) {
        return Err(invalid_time_point_sec(value, "month out of range"));
    }
    let days_in_month = days_in_month(year, month);
    if day == 0 || day > days_in_month {
        return Err(invalid_time_point_sec(value, "day out of range"));
    }
    if hour > 23 {
        return Err(invalid_time_point_sec(value, "hour out of range"));
    }
    if minute > 59 {
        return Err(invalid_time_point_sec(value, "minute out of range"));
    }
    if second > 59 {
        return Err(invalid_time_point_sec(value, "second out of range"));
    }

    let days = days_since_unix_epoch(year, month, day);
    let seconds = days
        .checked_mul(86_400)
        .and_then(|base| base.checked_add((hour as u64) * 3_600))
        .and_then(|base| base.checked_add((minute as u64) * 60))
        .and_then(|base| base.checked_add(second as u64))
        .ok_or_else(|| invalid_time_point_sec(value, "timestamp is out of u32 range"))?;

    u32::try_from(seconds)
        .map_err(|_| invalid_time_point_sec(value, "timestamp is out of u32 range"))
}

pub fn write_time_point_sec(value: &str, out: &mut Vec<u8>) -> Result<()> {
    let seconds = parse_time_point_sec(value)?;
    out.extend_from_slice(&seconds.to_le_bytes());
    Ok(())
}

pub fn parse_vote_id(value: &str) -> Result<VoteIdParts> {
    let (type_part, instance_part) = value
        .split_once(':')
        .ok_or_else(|| invalid_vote_id(value, "expected type:instance"))?;

    if type_part.is_empty() || instance_part.is_empty() || instance_part.contains(':') {
        return Err(invalid_vote_id(value, "expected type:instance"));
    }
    if !type_part.bytes().all(|byte| byte.is_ascii_digit())
        || !instance_part.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(invalid_vote_id(
            value,
            "type and instance must be decimal integers",
        ));
    }

    let type_id = type_part
        .parse::<u32>()
        .map_err(|_| invalid_vote_id(value, "type is out of range"))?;
    if type_id > u8::MAX as u32 {
        return Err(invalid_vote_id(value, "type exceeds 8 bits"));
    }

    let instance = instance_part
        .parse::<u32>()
        .map_err(|_| invalid_vote_id(value, "instance is out of range"))?;
    if instance >= 0x0100_0000 {
        return Err(invalid_vote_id(value, "instance exceeds 24 bits"));
    }

    let content = (instance << 8) | type_id;
    Ok(VoteIdParts {
        type_id: type_id as u8,
        instance,
        content,
    })
}

pub fn write_vote_id(value: &str, out: &mut Vec<u8>) -> Result<()> {
    let parts = parse_vote_id(value)?;
    out.extend_from_slice(&parts.content.to_le_bytes());
    Ok(())
}

pub fn write_bytes(value: &[u8], out: &mut Vec<u8>) -> Result<()> {
    write_varint(value.len() as u64, out);
    out.extend_from_slice(value);
    Ok(())
}

pub fn write_fixed_bytes(
    value: &[u8],
    expected_len: usize,
    type_name: &'static str,
    out: &mut Vec<u8>,
) -> Result<()> {
    if value.len() != expected_len {
        return Err(FcSerializeError::InvalidFixedBytes {
            type_name,
            expected_len,
            actual_len: value.len(),
        });
    }
    out.extend_from_slice(value);
    Ok(())
}

pub fn decode_chain_id_hex(value: &str) -> Result<[u8; 32]> {
    if value.len() != 64 {
        return Err(invalid_chain_id(
            value,
            "chain id must be 64 lowercase hex characters",
        ));
    }
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(invalid_chain_id(value, "chain id must be lowercase hex"));
    }

    let mut out = [0u8; 32];
    let bytes = value.as_bytes();
    for index in 0..32 {
        let high = decode_lower_hex_nibble(bytes[index * 2]);
        let low = decode_lower_hex_nibble(bytes[index * 2 + 1]);
        out[index] = (high << 4) | low;
    }
    Ok(out)
}

pub fn sha256_bytes(value: &[u8]) -> [u8; 32] {
    Sha256::digest(value).into()
}

/// Poniżej zaczyna się krypto na krzywej — wszystko wcześniej to pakowanie
/// bajtów, które nie potrzebuje jej ani razu.
#[cfg(feature = "signing")]
pub fn decode_wif_private_key(value: &str) -> Result<[u8; 32]> {
    let mut decoded = bs58::decode(value)
        .into_vec()
        .map_err(|_| invalid_private_key("WIF is not valid base58"))?;
    // The decoded buffer holds the raw key: scrub it whatever the outcome.
    let result = decode_wif_payload(&decoded);
    decoded.zeroize();
    result
}

#[cfg(feature = "signing")]
fn decode_wif_payload(decoded: &[u8]) -> Result<[u8; 32]> {
    if decoded.len() != 37 {
        return Err(invalid_private_key(
            "WIF must contain version, 32-byte key, and checksum",
        ));
    }

    let (payload, checksum) = decoded.split_at(decoded.len() - 4);
    if payload.first().copied() != Some(0x80) {
        return Err(invalid_private_key("WIF version must be 0x80"));
    }

    let computed_checksum = sha256_bytes(&sha256_bytes(payload));
    if checksum != &computed_checksum[..4] {
        return Err(invalid_private_key("WIF checksum mismatch"));
    }

    let mut private_key = [0u8; 32];
    private_key.copy_from_slice(&payload[1..33]);
    SecretKey::from_slice(&private_key)
        .map_err(|_| invalid_private_key("private key scalar is out of range"))?;
    Ok(private_key)
}

#[cfg(feature = "signing")]
pub fn sign_digest_compact(digest: [u8; 32], private_key: [u8; 32]) -> Result<[u8; 65]> {
    let secret_key = SecretKey::from_slice(&private_key)
        .map_err(|_| invalid_private_key("private key scalar is out of range"))?;
    let message =
        Message::from_digest_slice(&digest).map_err(|_| FcSerializeError::SigningFailed {
            reason: "digest must be 32 bytes",
        })?;
    let secp = Secp256k1::new();

    for attempt in 0u32..256 {
        let signature = if attempt == 0 {
            secp.sign_ecdsa_recoverable(&message, &secret_key)
        } else {
            let mut nonce_seed = Vec::with_capacity(68);
            nonce_seed.extend_from_slice(&private_key);
            nonce_seed.extend_from_slice(&digest);
            nonce_seed.extend_from_slice(&attempt.to_le_bytes());
            let noncedata = sha256_bytes(&nonce_seed);
            secp.sign_ecdsa_recoverable_with_noncedata(&message, &secret_key, &noncedata)
        };
        let (recovery_id, signature_bytes) = signature.serialize_compact();

        let mut out = [0u8; 65];
        out[0] = 27 + 4 + recovery_id.to_i32() as u8;
        out[1..].copy_from_slice(&signature_bytes);
        if is_graphene_canonical_compact_signature(&out) {
            return Ok(out);
        }
    }

    Err(FcSerializeError::SigningFailed {
        reason: "could not produce canonical compact signature",
    })
}

/// `(n-1)/2` krzywej secp256k1 — granica low-S z BIP-62/BIP-146.
const SECP256K1_HALF_ORDER: [u8; 32] = [
    0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0x5d, 0x57, 0x6e, 0x73, 0x57, 0xa4, 0x50, 0x1d, 0xdf, 0xe9, 0x2f, 0x46, 0x68, 0x1b, 0x20, 0xa0,
];

/// Kanoniczny podpis węzłów BitShares i R-Squared: lustrzane odbicie
/// `fc::ecc::public_key::is_canonical` w ich fc. `r` i `s` to 32-bajtowe liczby w minimalnym
/// DER, czyli żadna nie ma ustawionego wysokiego bitu pierwszego bajtu ani zbędnego zera na
/// początku. Podpis spoza tej reguły węzeł odrzuca, dlatego [`sign_digest_compact`] losuje do
/// skutku. Każdy taki podpis spełnia też [`is_low_s_compact_signature`].
pub fn is_graphene_canonical_compact_signature(signature: &[u8]) -> bool {
    signature.len() == 65
        && (31..=34).contains(&signature[0])
        && signature[1] & 0x80 == 0
        && !(signature[1] == 0 && signature[2] & 0x80 == 0)
        && signature[33] & 0x80 == 0
        && !(signature[33] == 0 && signature[34] & 0x80 == 0)
}

/// Kanoniczność jak w Bitcoinie (BIP-62/BIP-146): wyłącznie low-S (`s <= n/2`), `r` bez
/// ograniczeń. To reguła węzłów mirrornet (`is_canonical` w mirrornet-fc), poluzowana dla
/// deterministycznych podpisów (RFC 6979, klucze sprzętowe, XKeys, DFNS), niezdolnych do
/// ponawiania losowania. Węzły BitShares i R-Squared wymagają
/// [`is_graphene_canonical_compact_signature`].
pub fn is_low_s_compact_signature(signature: &[u8]) -> bool {
    signature.len() == 65
        && (31..=34).contains(&signature[0])
        && signature[33..65] <= SECP256K1_HALF_ORDER[..]
}

#[cfg(feature = "signing")]
pub fn sign_digest_compact_with_wif(digest: [u8; 32], wif: &str) -> Result<[u8; 65]> {
    sign_digest_compact(digest, decode_wif_private_key(wif)?)
}

#[cfg(feature = "signing")]
pub fn recover_public_key_from_compact_signature(
    digest: [u8; 32],
    signature: &[u8],
) -> Result<[u8; 33]> {
    if signature.len() != 65 {
        return Err(FcSerializeError::InvalidFixedBytes {
            type_name: "signature",
            expected_len: 65,
            actual_len: signature.len(),
        });
    }
    let header = signature[0];
    if !(31..=34).contains(&header) {
        return Err(FcSerializeError::SigningFailed {
            reason: "compact signature header must be 27 + 4 + recovery_id",
        });
    }
    let recovery_id = RecoveryId::from_i32((header - 31) as i32).map_err(|_| {
        FcSerializeError::SigningFailed {
            reason: "compact signature recovery id is invalid",
        }
    })?;
    let compact_signature = RecoverableSignature::from_compact(&signature[1..], recovery_id)
        .map_err(|_| FcSerializeError::SigningFailed {
            reason: "compact signature payload is invalid",
        })?;
    let message =
        Message::from_digest_slice(&digest).map_err(|_| FcSerializeError::SigningFailed {
            reason: "digest must be 32 bytes",
        })?;
    let public_key = Secp256k1::new()
        .recover_ecdsa(&message, &compact_signature)
        .map_err(|_| FcSerializeError::SigningFailed {
            reason: "public key recovery failed",
        })?;
    Ok(public_key.serialize())
}

#[cfg(feature = "signing")]
pub fn verify_compact_signature_public_key(
    digest: [u8; 32],
    signature: &[u8],
    expected_compressed_public_key: [u8; 33],
) -> Result<bool> {
    Ok(
        recover_public_key_from_compact_signature(digest, signature)?
            == expected_compressed_public_key,
    )
}

fn decode_lower_hex_nibble(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        _ => unreachable!("decode_chain_id_hex validates lowercase hex before decoding"),
    }
}

fn parse_fixed_digits(
    value: &str,
    start: usize,
    len: usize,
    component: &'static str,
) -> Result<u32> {
    let part = &value[start..start + len];
    if !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_time_point_sec(value, component));
    }
    part.parse::<u32>()
        .map_err(|_| invalid_time_point_sec(value, component))
}

fn days_since_unix_epoch(year: u32, month: u32, day: u32) -> u64 {
    let mut days = 0u64;
    for current_year in 1970..year {
        days += if is_leap_year(current_year) { 366 } else { 365 };
    }
    for current_month in 1..month {
        days += u64::from(days_in_month(year, current_month));
    }
    days + u64::from(day - 1)
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn is_leap_year(year: u32) -> bool {
    year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400)
}

fn invalid_protocol_object_id(
    value: &str,
    expected_space: Option<u32>,
    expected_type: Option<u32>,
) -> FcSerializeError {
    FcSerializeError::InvalidProtocolObjectId {
        value: value.to_string(),
        expected_space,
        expected_type,
    }
}

fn invalid_public_key(
    value: &str,
    expected_prefix: Option<&str>,
    reason: &'static str,
) -> FcSerializeError {
    FcSerializeError::InvalidPublicKey {
        value: value.to_string(),
        expected_prefix: expected_prefix.map(str::to_string),
        reason,
    }
}

fn invalid_time_point_sec(value: &str, reason: &'static str) -> FcSerializeError {
    FcSerializeError::InvalidTimePointSec {
        value: value.to_string(),
        reason,
    }
}

fn invalid_vote_id(value: &str, reason: &'static str) -> FcSerializeError {
    FcSerializeError::InvalidVoteId {
        value: value.to_string(),
        reason,
    }
}

fn invalid_chain_id(value: &str, reason: &'static str) -> FcSerializeError {
    FcSerializeError::InvalidChainId {
        value: value.to_string(),
        reason,
    }
}

#[cfg(feature = "signing")]
fn invalid_private_key(reason: &'static str) -> FcSerializeError {
    FcSerializeError::InvalidPrivateKey { reason }
}

impl FcSerialize for () {
    fn fc_serialize(&self, _out: &mut Vec<u8>) -> Result<()> {
        Ok(())
    }
}

impl FcSerialize for bool {
    fn fc_serialize(&self, out: &mut Vec<u8>) -> Result<()> {
        out.push(u8::from(*self));
        Ok(())
    }
}

impl FcSerialize for u8 {
    fn fc_serialize(&self, out: &mut Vec<u8>) -> Result<()> {
        out.push(*self);
        Ok(())
    }
}

macro_rules! impl_fc_fixed_width_integer {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl FcSerialize for $ty {
                fn fc_serialize(&self, out: &mut Vec<u8>) -> Result<()> {
                    out.extend_from_slice(&self.to_le_bytes());
                    Ok(())
                }
            }
        )+
    };
}

impl_fc_fixed_width_integer!(u16, u32, u64, i32, i64);

impl FcSerialize for str {
    fn fc_serialize(&self, out: &mut Vec<u8>) -> Result<()> {
        write_varint(self.len() as u64, out);
        out.extend_from_slice(self.as_bytes());
        Ok(())
    }
}

impl FcSerialize for String {
    fn fc_serialize(&self, out: &mut Vec<u8>) -> Result<()> {
        self.as_str().fc_serialize(out)
    }
}

impl<T: FcSerialize> FcSerialize for Option<T> {
    fn fc_serialize(&self, out: &mut Vec<u8>) -> Result<()> {
        match self {
            Some(value) => {
                out.push(1);
                value.fc_serialize(out)
            }
            None => {
                out.push(0);
                Ok(())
            }
        }
    }
}

impl<T: FcSerialize> FcSerialize for Vec<T> {
    fn fc_serialize(&self, out: &mut Vec<u8>) -> Result<()> {
        write_varint(self.len() as u64, out);
        for value in self {
            value.fc_serialize(out)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_the_canonical_null_public_key() {
        // GRAPHENE_NULL_KEY: 33 zero bytes + RIPEMD160 checksum. Legal on
        // chain as a memo key despite not being a curve point.
        let digest = ripemd::Ripemd160::digest([0u8; 33]);
        let mut data = vec![0u8; 33];
        data.extend_from_slice(&digest[..4]);
        let encoded = format!("TEST{}", bs58::encode(data).into_string());

        let decoded = decode_public_key(&encoded, Some("TEST")).expect("null key decodes");
        assert_eq!(decoded, [0u8; 33]);
    }

    #[test]
    fn varint_writes_single_and_multi_byte_values() {
        let mut out = Vec::new();
        write_varint(0, &mut out);
        assert_eq!(out, [0]);

        let mut out = Vec::new();
        write_varint(128, &mut out);
        assert_eq!(out, [0x80, 0x01]);
    }

    #[test]
    fn bool_serializes_as_single_fc_byte() {
        assert_eq!(false.to_fc_bytes().unwrap(), [0]);
        assert_eq!(true.to_fc_bytes().unwrap(), [1]);
    }

    #[test]
    fn fixed_width_integers_serialize_little_endian() {
        assert_eq!(0xabu8.to_fc_bytes().unwrap(), [0xab]);
        assert_eq!(0x1234u16.to_fc_bytes().unwrap(), [0x34, 0x12]);
        assert_eq!(
            0x1234_5678u32.to_fc_bytes().unwrap(),
            [0x78, 0x56, 0x34, 0x12]
        );
        assert_eq!(
            0x0123_4567_89ab_cdefu64.to_fc_bytes().unwrap(),
            [0xef, 0xcd, 0xab, 0x89, 0x67, 0x45, 0x23, 0x01]
        );
        assert_eq!((-2i32).to_fc_bytes().unwrap(), [0xfe, 0xff, 0xff, 0xff]);
        assert_eq!(
            (-2i64).to_fc_bytes().unwrap(),
            [0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]
        );
    }

    #[test]
    fn strings_serialize_as_varint_length_prefixed_utf8() {
        assert_eq!("".to_fc_bytes().unwrap(), [0]);
        assert_eq!("abc".to_fc_bytes().unwrap(), [3, b'a', b'b', b'c']);
        assert_eq!(String::from("ż").to_fc_bytes().unwrap(), [2, 0xc5, 0xbc]);
    }

    #[test]
    fn bytes_write_varint_length_prefixed_raw_bytes() {
        let mut out = Vec::new();
        write_bytes(&[0xab, 0xcd], &mut out).unwrap();
        assert_eq!(out, [2, 0xab, 0xcd]);
    }

    #[test]
    fn fixed_bytes_validate_exact_length_and_write_raw_bytes() {
        let mut out = Vec::new();
        write_fixed_bytes(&[0xab, 0xcd], 2, "test_fixed", &mut out).unwrap();
        assert_eq!(out, [0xab, 0xcd]);

        let err = write_fixed_bytes(&[0xab], 2, "test_fixed", &mut out)
            .expect_err("invalid fixed bytes length fails");
        assert!(matches!(
            err,
            FcSerializeError::InvalidFixedBytes {
                type_name: "test_fixed",
                expected_len: 2,
                actual_len: 1,
            }
        ));
    }

    /// A synthetic id, deliberately not the deployed chain's.
    ///
    /// These tests exercise hex decoding, not a particular network. They used to embed the
    /// live chain id, and when it changed a find-and-replace swapped the input while leaving
    /// the expected bytes of the previous one — so the suite failed while the decoder was
    /// correct. Nothing here should move when a chain is re-genesised.
    const SAMPLE_CHAIN_ID_HEX: &str =
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn chain_id_hex_decodes_exact_32_byte_lowercase_hex() {
        let decoded = decode_chain_id_hex(SAMPLE_CHAIN_ID_HEX).expect("decode valid chain id");
        assert_eq!(decoded[0..4], [0x01, 0x23, 0x45, 0x67]);
        assert_eq!(decoded[28..32], [0x89, 0xab, 0xcd, 0xef]);
    }

    #[test]
    fn chain_id_hex_rejects_invalid_length_or_characters() {
        assert!(matches!(
            decode_chain_id_hex("abcd"),
            Err(FcSerializeError::InvalidChainId {
                reason: "chain id must be 64 lowercase hex characters",
                ..
            })
        ));
        // Uppercase is rejected even though it is valid hex — Graphene chain ids are
        // canonically lowercase, and accepting both would let two spellings of one chain
        // produce two different-looking configurations.
        assert!(matches!(
            decode_chain_id_hex(&SAMPLE_CHAIN_ID_HEX.to_uppercase()),
            Err(FcSerializeError::InvalidChainId {
                reason: "chain id must be lowercase hex",
                ..
            })
        ));
    }

    #[test]
    fn sha256_bytes_returns_raw_32_byte_digest() {
        assert_eq!(
            sha256_bytes(b""),
            [
                0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f,
                0xb9, 0x24, 0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b,
                0x78, 0x52, 0xb8, 0x55,
            ]
        );
    }

    #[cfg(feature = "signing")]
    #[test]
    fn signatures_follow_the_node_canonical_rule() {
        // Low-S alone would leave about half of these with a high bit in `r`, which the
        // nodes reject; signing must retry until both integers are minimal DER.
        for i in 0u8..64 {
            let digest = sha256_bytes(&[i]);
            let signature = sign_digest_compact(digest, [7u8; 32]).expect("sign digest");
            assert!(
                is_graphene_canonical_compact_signature(&signature),
                "digest {i}"
            );
        }
    }

    #[test]
    fn canonical_rule_rejects_a_high_bit_in_r_that_low_s_accepts() {
        let mut signature = [0u8; 65];
        signature[0] = 31;
        signature[1] = 0x80;
        signature[2] = 0x01;
        signature[33] = 0x01;
        assert!(is_low_s_compact_signature(&signature));
        assert!(!is_graphene_canonical_compact_signature(&signature));
    }

    #[cfg(feature = "signing")]
    #[test]
    fn signing_helpers_sign_digest_with_non_secret_private_key_fixture() {
        let digest =
            decode_chain_id_hex("b459775b7ac4c1f0d1e5988d112846c0a9b75c8b8bbbd613f80499366d9be635")
                .expect("fixture digest is 32-byte hex");
        let signature = sign_digest_compact(digest, [1u8; 32]).expect("sign fixture digest");
        assert!(is_graphene_canonical_compact_signature(&signature));
        assert_eq!(
            signature,
            [
                0x20, 0x77, 0xf9, 0xad, 0x0a, 0x1b, 0x61, 0xb8, 0x61, 0xee, 0xa4, 0x48, 0xf7, 0x39,
                0x1f, 0x2a, 0xbb, 0x79, 0x59, 0x88, 0x70, 0x80, 0x7f, 0x18, 0xdd, 0xb8, 0x56, 0xb1,
                0x4e, 0xa3, 0xa4, 0xdc, 0x88, 0x05, 0x71, 0xb8, 0x9c, 0x5c, 0x75, 0x9a, 0x40, 0xbb,
                0x9a, 0x45, 0xfb, 0x24, 0x69, 0x2e, 0x21, 0x9f, 0x0e, 0xc1, 0xd8, 0x3b, 0x0b, 0xc9,
                0x6f, 0xe9, 0x0b, 0xfe, 0x0e, 0x0c, 0xcb, 0xa4, 0x3b,
            ]
        );
    }

    #[cfg(feature = "signing")]
    #[test]
    fn compact_signature_recovers_and_verifies_public_key() {
        let digest =
            decode_chain_id_hex("b459775b7ac4c1f0d1e5988d112846c0a9b75c8b8bbbd613f80499366d9be635")
                .expect("fixture digest is 32-byte hex");
        let signature = sign_digest_compact(digest, [1u8; 32]).expect("sign fixture digest");
        let expected_public_key = [
            0x03, 0x1b, 0x84, 0xc5, 0x56, 0x7b, 0x12, 0x64, 0x40, 0x99, 0x5d, 0x3e, 0xd5, 0xaa,
            0xba, 0x05, 0x65, 0xd7, 0x1e, 0x18, 0x34, 0x60, 0x48, 0x19, 0xff, 0x9c, 0x17, 0xf5,
            0xe9, 0xd5, 0xdd, 0x07, 0x8f,
        ];

        assert_eq!(
            recover_public_key_from_compact_signature(digest, &signature)
                .expect("recover public key"),
            expected_public_key,
        );
        assert!(
            verify_compact_signature_public_key(digest, &signature, expected_public_key)
                .expect("verify public key")
        );
        assert!(
            !verify_compact_signature_public_key(digest, &signature, [2u8; 33])
                .expect("verify wrong public key")
        );
    }

    #[cfg(feature = "signing")]
    #[test]
    fn compact_signature_recovery_rejects_invalid_length_or_header() {
        let digest = [0u8; 32];
        let err = recover_public_key_from_compact_signature(digest, &[0u8; 64])
            .expect_err("short signature fails");
        assert!(matches!(
            err,
            FcSerializeError::InvalidFixedBytes {
                type_name: "signature",
                expected_len: 65,
                actual_len: 64,
            }
        ));

        let mut signature = [0u8; 65];
        signature[0] = 30;
        let err = recover_public_key_from_compact_signature(digest, &signature)
            .expect_err("bad header fails");
        assert!(matches!(
            err,
            FcSerializeError::SigningFailed {
                reason: "compact signature header must be 27 + 4 + recovery_id",
            }
        ));
    }

    #[cfg(feature = "signing")]
    #[test]
    fn signing_helpers_decode_wif_and_match_bitsharesjs_fixture() {
        let Ok(wif) = std::env::var("GRAPHENE_TEST_ACTIVE_WIF") else {
            eprintln!("skipping signing fixture test because GRAPHENE_TEST_ACTIVE_WIF is not set");
            return;
        };
        let digest =
            decode_chain_id_hex("b459775b7ac4c1f0d1e5988d112846c0a9b75c8b8bbbd613f80499366d9be635")
                .expect("fixture digest is 32-byte hex");
        let signature = sign_digest_compact_with_wif(digest, &wif).expect("sign fixture digest");
        assert!(is_graphene_canonical_compact_signature(&signature));
        assert_eq!(
            signature,
            [
                0x1f, 0x4a, 0x8b, 0x0c, 0x4b, 0x54, 0xff, 0xd7, 0x8e, 0xe5, 0x03, 0xc2, 0xe9, 0x11,
                0x29, 0x32, 0xb2, 0xca, 0xa7, 0x26, 0x08, 0x6a, 0xa1, 0xac, 0xb7, 0x2c, 0xc5, 0x50,
                0xe1, 0xfe, 0xa0, 0x40, 0x7e, 0x47, 0x65, 0xad, 0x87, 0x66, 0x31, 0x4c, 0x4e, 0x8e,
                0xb2, 0xb4, 0x20, 0x17, 0xac, 0x10, 0x48, 0xeb, 0xec, 0xe4, 0x48, 0x63, 0x9f, 0x63,
                0xd8, 0x08, 0x2a, 0x1e, 0x89, 0x30, 0x09, 0xa8, 0x74,
            ]
        );
    }

    #[cfg(feature = "signing")]
    #[test]
    fn private_key_helpers_reject_invalid_wif_without_echoing_secret() {
        let err = decode_wif_private_key("not-a-wif").expect_err("invalid WIF fails");
        assert!(matches!(
            err,
            FcSerializeError::InvalidPrivateKey {
                reason: "WIF is not valid base58",
            }
        ));
        assert!(!err.to_string().contains("not-a-wif"));
    }

    #[test]
    fn time_point_sec_writes_u32_seconds_little_endian() {
        let mut out = Vec::new();
        write_time_point_sec("1970-01-01T00:00:00", &mut out).unwrap();
        assert_eq!(out, [0, 0, 0, 0]);

        let mut out = Vec::new();
        write_time_point_sec("1970-01-01T00:00:01", &mut out).unwrap();
        assert_eq!(out, [1, 0, 0, 0]);

        let mut out = Vec::new();
        write_time_point_sec("2020-01-02T03:04:05", &mut out).unwrap();
        assert_eq!(out, [0xa5, 0x5d, 0x0d, 0x5e]);

        let mut out = Vec::new();
        write_time_point_sec("2106-02-07T06:28:15", &mut out).unwrap();
        assert_eq!(out, [0xff, 0xff, 0xff, 0xff]);
    }

    #[test]
    fn time_point_sec_rejects_ambiguous_or_out_of_range_values() {
        for value in [
            "1970-01-01T00:00:00Z",
            "1970-01-01T00:00:00.000",
            "1969-12-31T23:59:59",
            "2023-02-29T00:00:00",
            "2023-01-01T24:00:00",
            "2106-02-07T06:28:16",
            "bad",
        ] {
            assert!(
                matches!(
                    write_time_point_sec(value, &mut Vec::new()),
                    Err(FcSerializeError::InvalidTimePointSec { .. })
                ),
                "{value} should fail"
            );
        }
    }

    #[test]
    fn vote_id_writes_packed_u32_little_endian() {
        let mut out = Vec::new();
        write_vote_id("0:0", &mut out).unwrap();
        assert_eq!(out, [0, 0, 0, 0]);

        let mut out = Vec::new();
        write_vote_id("1:5", &mut out).unwrap();
        assert_eq!(out, [1, 5, 0, 0]);

        let mut out = Vec::new();
        write_vote_id("2:16777215", &mut out).unwrap();
        assert_eq!(out, [2, 0xff, 0xff, 0xff]);
    }

    #[test]
    fn vote_id_rejects_invalid_or_out_of_range_values() {
        for value in [
            "",
            "1",
            "1:",
            ":5",
            "1:5:7",
            "x:5",
            "1:x",
            "256:0",
            "1:16777216",
        ] {
            assert!(
                matches!(
                    write_vote_id(value, &mut Vec::new()),
                    Err(FcSerializeError::InvalidVoteId { .. })
                ),
                "{value} should fail"
            );
        }
    }

    #[test]
    fn public_key_writes_compressed_key_bytes_and_validates_checksum() {
        let key = "BTS6MRyAjQq8ud7hVNYcfnVPJqcVpscN5So8BhtHuGYqET5GDW5CV";
        let mut out = Vec::new();
        write_public_key(key, Some("BTS"), &mut out).unwrap();

        assert_eq!(out.len(), 33);
        assert_eq!(out[0], 0x02);
        assert_eq!(
            hex_string(&out),
            "02c0ded2bc1f1305fb0faac5e6c03ee3a1924234985427b6167ca569d13df435cf"
        );

        let err =
            write_public_key(key, Some("GPH"), &mut Vec::new()).expect_err("wrong prefix fails");
        assert!(matches!(
            err,
            FcSerializeError::InvalidPublicKey {
                expected_prefix: Some(prefix),
                reason: "missing expected chain prefix",
                ..
            } if prefix == "GPH"
        ));

        let err = write_public_key(
            "BTS6MRyAjQq8ud7hVNYcfnVPJqcVpscN5So8BhtHuGYqET5GDW5CW",
            Some("BTS"),
            &mut Vec::new(),
        )
        .expect_err("checksum mismatch fails");
        assert!(matches!(
            err,
            FcSerializeError::InvalidPublicKey {
                reason: "RIPEMD160 checksum mismatch",
                ..
            }
        ));
    }

    #[test]
    fn protocol_object_id_validates_expected_space_and_type() {
        let mut out = Vec::new();
        write_protocol_object_id("1.2.345", Some(1), Some(2), &mut out).unwrap();
        assert_eq!(out, [0xd9, 0x02]);

        let err = write_protocol_object_id("1.3.345", Some(1), Some(2), &mut Vec::new())
            .expect_err("wrong type id fails");
        assert!(matches!(
            err,
            FcSerializeError::InvalidProtocolObjectId {
                expected_space: Some(1),
                expected_type: Some(2),
                ..
            }
        ));
    }

    fn hex_string(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}
