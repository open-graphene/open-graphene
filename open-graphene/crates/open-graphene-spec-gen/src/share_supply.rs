//! The chain's cap on every amount: `GRAPHENE_MAX_SHARE_SUPPLY` of the protocol's `config.hpp`.
//!
//! A `share_type` is a signed 64-bit integer, but the chain keeps every amount within this cap
//! (asset supplies, balances, fees). The spec records it, so that a bindings generator can tell
//! whether an amount fits a JSON number that every client reads exactly.

use std::fs;
use std::path::Path;

use crate::error::{Result, SpecGenError};

/// The protocol's configuration header, relative to the chain repository.
pub const PROTOCOL_CONFIG_HEADER: &str = "libraries/protocol/include/graphene/protocol/config.hpp";

/// The constant that caps every amount.
const MAX_SHARE_SUPPLY: &str = "GRAPHENE_MAX_SHARE_SUPPLY";

/// The chain's `GRAPHENE_MAX_SHARE_SUPPLY`, read from [`PROTOCOL_CONFIG_HEADER`] in `chain_repo`.
pub fn read_max_share_supply(chain_repo: &Path) -> Result<i64> {
    let path = chain_repo.join(PROTOCOL_CONFIG_HEADER);
    let header = fs::read_to_string(&path).map_err(|source| SpecGenError::ReadSourceFile {
        path: path.clone(),
        source,
    })?;

    max_share_supply_in(&header).ok_or(SpecGenError::MaxShareSupplyMissing { path })
}

/// The value of the definition of `GRAPHENE_MAX_SHARE_SUPPLY` in `header`, written as a
/// `#define` (`int64_t(1000000000000000ll)`) or a `constexpr` (`(1000000000000000LL)`): the
/// digits after the first parenthesis of the definition that holds digits.
fn max_share_supply_in(header: &str) -> Option<i64> {
    let definition = header.lines().find(|line| {
        let is_a_definition = line.contains("#define") || line.contains("constexpr");

        is_a_definition && line.contains(MAX_SHARE_SUPPLY)
    })?;
    let after_name = definition.split_once(MAX_SHARE_SUPPLY)?.1;

    after_name.split('(').skip(1).find_map(|after_parenthesis| {
        let digits: String = after_parenthesis
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();

        digits.parse().ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cap_is_read_from_a_constexpr_and_from_a_define() {
        let mirrornet =
            "constexpr int64_t GRAPHENE_MAX_SHARE_SUPPLY (1000000000000000LL); // 10 ^ 15";
        let bitshares = "#define GRAPHENE_MAX_SHARE_SUPPLY int64_t(1000000000000000ll)";

        assert_eq!(max_share_supply_in(mirrornet), Some(1_000_000_000_000_000));
        assert_eq!(max_share_supply_in(bitshares), Some(1_000_000_000_000_000));
    }

    #[test]
    fn a_header_without_the_definition_gives_no_cap() {
        let header = "/// GRAPHENE_MAX_SHARE_SUPPLY is the cap\n#define GRAPHENE_SYMBOL \"BTS\"";

        assert_eq!(max_share_supply_in(header), None);
    }
}
