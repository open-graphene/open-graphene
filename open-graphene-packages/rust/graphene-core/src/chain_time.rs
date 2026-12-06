//! The chain's time as its node writes it: `2027-01-15T08:00:00`, in UTC, to the whole second,
//! without a zone (fc's `time_point_sec`). A tool that compares a transaction's expiration or a
//! proposal's with a block's time, or with a clock, turns it into Unix seconds and back here.

use thiserror::Error;
use time::format_description::BorrowedFormatItem;
use time::macros::format_description;
use time::{OffsetDateTime, PrimitiveDateTime};

/// The form the node writes a time in.
const CHAIN_TIME_FORMAT: &[BorrowedFormatItem<'static>] =
    format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ChainTimeError {
    #[error("{text:?} is no chain time; the chain writes 2027-01-15T08:00:00")]
    Unreadable { text: String },
    #[error("{seconds} Unix seconds is outside the times the chain writes")]
    OutOfRange { seconds: i64 },
}

/// The Unix seconds of `text`, a time as the chain writes it. A trailing `Z` is read too, as some
/// tools write the same moment with it.
pub fn parse_chain_time(text: &str) -> Result<i64, ChainTimeError> {
    let without_zone = text.strip_suffix('Z').unwrap_or(text);
    let unreadable = || ChainTimeError::Unreadable {
        text: text.to_string(),
    };

    let moment =
        PrimitiveDateTime::parse(without_zone, CHAIN_TIME_FORMAT).map_err(|_| unreadable())?;

    Ok(moment.assume_utc().unix_timestamp())
}

/// `seconds`, Unix seconds, as the chain writes a time.
pub fn format_chain_time(seconds: i64) -> Result<String, ChainTimeError> {
    let out_of_range = || ChainTimeError::OutOfRange { seconds };

    let moment = OffsetDateTime::from_unix_timestamp(seconds).map_err(|_| out_of_range())?;

    moment.format(CHAIN_TIME_FORMAT).map_err(|_| out_of_range())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chain_time_reads_back_what_it_writes() {
        let written = format_chain_time(1_800_000_000).unwrap();

        assert_eq!(written, "2027-01-15T08:00:00");
        assert_eq!(parse_chain_time(&written), Ok(1_800_000_000));
        assert_eq!(parse_chain_time("2027-01-15T08:00:00Z"), Ok(1_800_000_000));
        assert_eq!(
            format_chain_time(951_782_400).unwrap(),
            "2000-02-29T00:00:00"
        );
    }

    #[test]
    fn text_that_is_no_chain_time_is_refused() {
        for unreadable in [
            "",
            "2027-01-15",
            "2027-01-15 08:00:00",
            "2027-13-01T00:00:00",
        ] {
            assert!(parse_chain_time(unreadable).is_err(), "{unreadable}");
        }
    }
}
