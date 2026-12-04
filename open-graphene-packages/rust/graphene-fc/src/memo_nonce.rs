//! The memo nonce from randomness and a time the caller supplies.
//!
//! Outside the `signing` feature on purpose: composing the nonce needs no curve, no OS random
//! generator and no system clock, so a caller that owns those (a browser, a vault, a test) builds
//! the same nonce as [`unique_nonce`](crate::unique_nonce) does.

/// The memo nonce bitsharesjs's `unique_nonce_uint64` makes: `entropy` in the top byte over the
/// low 56 bits of `unix_micros` (microseconds since the Unix epoch).
///
/// Reusing a nonce with the same key pair reuses the memo's AES key and IV, so `entropy` must be
/// fresh randomness and `unix_micros` the current time, for every memo.
pub fn memo_nonce_from(entropy: u8, unix_micros: u64) -> u64 {
    let time_bits = unix_micros & 0x00ff_ffff_ffff_ffff;

    (u64::from(entropy) << 56) | time_bits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_the_entropy_over_the_low_56_bits_of_the_time() {
        let nonce = memo_nonce_from(0xab, 0x1234_5678_9abc_def0);

        assert_eq!(nonce, 0xab34_5678_9abc_def0);
    }
}
