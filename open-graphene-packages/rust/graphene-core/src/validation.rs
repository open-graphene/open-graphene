//! Account-name validation, ported from bitsharesjs `ChainValidation`.
//!
//! These rules are the same on every Graphene chain, so they live here in core rather than in any
//! one chain's API.

/// The longest account name the chain accepts (`GRAPHENE_MAX_ACCOUNT_NAME_LENGTH`).
pub const LONGEST_ACCOUNT_NAME: usize = 63;

/// Whether `name` is an account name as bitsharesjs lets a person choose one (3 to 63 chars).
///
/// Each dot-separated label must start with a lowercase letter, hold only `a-z`, `0-9` and `-`,
/// avoid a double `-`, and end on a letter or digit. Use
/// [`is_account_name_allow_short`] to accept names
/// under three characters (e.g. while the user is still typing).
///
/// This is NOT the chain's rule. bitsharesjs's `ChainValidation` is stricter than the chain's
/// protocol: the chain accepts a name of one or two characters and a double `-` (`a`, `a--b`),
/// and an account with such a name exists once anyone registers it. A tool that reads or names
/// existing accounts checks [`is_account_name_the_chain_accepts`] instead; this rule is for a
/// form where a person picks a new name.
pub fn is_account_name(name: &str) -> bool {
    is_account_name_inner(name, false)
}

/// Like [`is_account_name`], but allows names shorter than three characters.
pub fn is_account_name_allow_short(name: &str) -> bool {
    is_account_name_inner(name, true)
}

fn is_account_name_inner(name: &str, allow_too_short: bool) -> bool {
    if name.is_empty() {
        return false;
    }
    let length = name.len();
    if (!allow_too_short && length < 3) || length > 63 {
        return false;
    }
    name.split('.').all(is_valid_label)
}

fn is_valid_label(label: &str) -> bool {
    let mut chars = label.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    let is_allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if !label.chars().all(is_allowed) {
        return false;
    }
    if label.contains("--") {
        return false;
    }
    let last = label.chars().next_back().unwrap_or(first);
    last.is_ascii_lowercase() || last.is_ascii_digit()
}

/// Whether the chain accepts `name` as the name of an account: the protocol's `is_valid_name`
/// (`libraries/protocol/account.cpp`) with Graphene's bounds, `GRAPHENE_MIN_ACCOUNT_NAME_LENGTH`
/// 1 and [`LONGEST_ACCOUNT_NAME`]. Each dot-separated label has at least one character, starts
/// with a lowercase letter, ends with a lowercase letter or a digit, and holds only lowercase
/// letters, digits and `-` in between; a double `-` is allowed.
///
/// [`is_account_name`] is stricter: bitsharesjs's rule for a name a person picks.
pub fn is_account_name_the_chain_accepts(name: &str) -> bool {
    let has_allowed_length = !name.is_empty() && name.len() <= LONGEST_ACCOUNT_NAME;
    if !has_allowed_length {
        return false;
    }

    name.split('.').all(is_label_the_chain_accepts)
}

fn is_label_the_chain_accepts(label: &str) -> bool {
    let Some(first) = label.chars().next() else {
        return false;
    };
    let Some(last) = label.chars().next_back() else {
        return false;
    };

    let starts_with_a_letter = first.is_ascii_lowercase();
    let ends_with_a_letter_or_digit = last.is_ascii_lowercase() || last.is_ascii_digit();
    let holds_allowed_characters = label
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');

    starts_with_a_letter && ends_with_a_letter_or_digit && holds_allowed_characters
}

/// Whether `name` is a "cheap" account name (no premium fee).
///
/// Cheap when it carries a digit or a `-`, or has no vowel (`a e i o u y`).
pub fn is_cheap_name(name: &str) -> bool {
    name.chars().any(|c| c.is_ascii_digit() || c == '-')
        || !name
            .chars()
            .any(|c| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_and_dotted_names() {
        assert!(is_account_name("alice"));
        assert!(is_account_name("alice-bob"));
        assert!(is_account_name("a.b.cde"));
        assert!(is_account_name("init0"));
    }

    #[test]
    fn rejects_bad_names() {
        assert!(!is_account_name(""));
        assert!(!is_account_name("ab")); // too short
        assert!(!is_account_name("1alice")); // label must start with a letter
        assert!(!is_account_name("alice-")); // label must end alnum
        assert!(!is_account_name("al--ice")); // no double dash
        assert!(!is_account_name("Alice")); // uppercase not allowed
        assert!(!is_account_name(&"a".repeat(64))); // too long
    }

    #[test]
    fn allow_too_short_accepts_short_labels() {
        assert!(!is_account_name("ab"));
        assert!(is_account_name_allow_short("ab"));
        assert!(!is_account_name_allow_short("")); // still rejects empty
    }

    #[test]
    fn the_chain_accepts_short_names_and_a_double_dash() {
        let longest = "a".repeat(LONGEST_ACCOUNT_NAME);
        for accepted in [
            "a",
            "ab",
            "a--b",
            "ala-1",
            "wit01",
            "my-name.sub1",
            "a.b",
            &longest,
        ] {
            assert!(is_account_name_the_chain_accepts(accepted), "{accepted}");
        }

        let too_long = "a".repeat(LONGEST_ACCOUNT_NAME + 1);
        for refused in [
            "",
            "1abc",
            "Abc",
            "abc-",
            "a..b",
            ".a",
            "a.",
            "under_score",
            "ała",
            &too_long,
        ] {
            assert!(!is_account_name_the_chain_accepts(refused), "{refused}");
        }
    }

    #[test]
    fn a_name_the_chain_accepts_may_be_one_bitsharesjs_refuses() {
        assert!(is_account_name_the_chain_accepts("a"));
        assert!(!is_account_name("a"));
        assert!(is_account_name_the_chain_accepts("a--b"));
        assert!(!is_account_name("a--b"));
    }

    #[test]
    fn cheap_when_digit_dash_or_no_vowel() {
        assert!(is_cheap_name("init0")); // digit
        assert!(is_cheap_name("foo-bar")); // dash
        assert!(is_cheap_name("bcdfg")); // no vowel (a e i o u y)
        assert!(!is_cheap_name("alice")); // has a vowel, no digit/dash
        assert!(!is_cheap_name("crypto")); // y counts as a vowel here
    }
}
