//! Reads the doxygen comment written right before a declaration.
//!
//! The sentences become the help of commands, read by people on a terminal, in a browser and on
//! a phone. So the text is the source's own, made plain: wrapped lines are joined, runs of
//! whitespace become one space, and the inline commands `\c`, `@c`, `\p`, `@p`, `\a`, `@a`,
//! `\ref` and `@ref` give way to the bare word they mark. `@note`, `@see` and `@warning` keep
//! their sentences as ordinary paragraphs. `@brief` only marks the summary, `@ingroup` and
//! `@todo` say nothing to a user and are left out. Any other command stays as written.

use super::facts::{RawDoc, RawParamDoc};

/// The doc comment that ends right before `declaration_start`, with only whitespace between.
///
/// A doc comment is a `/** */` or `/*! */` block, or a run of `///` lines. A plain `//` or
/// `/* */` comment, a `///<` member comment, a `////` banner and the group markers `@{`, `@}`
/// and `@name` are not.
pub(crate) fn doc_comment_before(original: &str, declaration_start: usize) -> Option<RawDoc> {
    let before = original[..declaration_start].trim_end();

    let lines = if before.ends_with("*/") {
        block_comment_lines(before)?
    } else {
        line_comment_lines(before)?
    };

    let doc = parse_doc_lines(&lines);
    let is_empty = doc.summary.is_none()
        && doc.details.is_none()
        && doc.returns.is_none()
        && doc.params.is_empty();
    if is_empty {
        return None;
    }

    Some(doc)
}

/// The lines of the `/** */` block that `before` ends with, without the comment's markers.
fn block_comment_lines(before: &str) -> Option<Vec<String>> {
    let open = before.rfind("/*")?;
    let comment = &before[open..];

    let is_doc_block = (comment.starts_with("/**") || comment.starts_with("/*!"))
        && comment != "/**/"
        && !comment.starts_with("/***");
    if !is_doc_block {
        return None;
    }

    let inner = &comment[3..comment.len() - 2];
    let lines = inner
        .lines()
        .map(|line| {
            let trimmed = line.trim_start();
            let without_star = trimmed.strip_prefix('*').unwrap_or(trimmed);

            without_star.trim().to_string()
        })
        .collect();

    Some(lines)
}

/// The run of `///` lines that `before` ends with, top to bottom.
fn line_comment_lines(before: &str) -> Option<Vec<String>> {
    let mut lines = Vec::new();

    for line in before.lines().rev() {
        let trimmed = line.trim();
        let Some(text) = trimmed.strip_prefix("///") else {
            break;
        };

        let is_banner_or_member_comment = text.starts_with('/') || text.starts_with('<');
        let is_group_marker = ["@{", "@}", "@name", "\\{", "\\}", "\\name"]
            .iter()
            .any(|marker| text.trim_start().starts_with(marker));
        if is_banner_or_member_comment || is_group_marker {
            break;
        }

        lines.push(text.trim().to_string());
    }

    if lines.is_empty() {
        return None;
    }

    lines.reverse();
    Some(lines)
}

/// Where the lines of a doc comment currently go.
enum Block {
    Paragraph(Vec<String>),
    Param {
        name: String,
        lines: Vec<String>,
    },
    Returns(Vec<String>),
    /// A block left out with its continuation lines (`@todo`).
    Dropped,
    /// Between blocks: the next plain line starts a paragraph.
    Ignored,
}

fn parse_doc_lines(lines: &[String]) -> RawDoc {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut params: Vec<RawParamDoc> = Vec::new();
    let mut returns: Option<String> = None;
    let mut block = Block::Ignored;

    for line in lines {
        if line.is_empty() {
            finish_block(&mut block, &mut paragraphs, &mut params, &mut returns);
            block = Block::Ignored;
            continue;
        }

        let Some((command, rest)) = leading_command(line) else {
            match &mut block {
                Block::Paragraph(lines) | Block::Param { lines, .. } | Block::Returns(lines) => {
                    lines.push(line.clone());
                }
                Block::Dropped => {}
                Block::Ignored => {
                    block = Block::Paragraph(vec![line.clone()]);
                }
            }
            continue;
        };

        finish_block(&mut block, &mut paragraphs, &mut params, &mut returns);
        block = match command {
            "param" => {
                let (name, text) = split_param_name(rest);

                Block::Param {
                    name,
                    lines: vec![text.to_string()],
                }
            }
            "return" | "returns" => Block::Returns(vec![rest.to_string()]),
            "brief" | "note" | "see" | "warning" => Block::Paragraph(vec![rest.to_string()]),
            // `@ingroup` names a group on its own line; the next line is no part of it.
            "ingroup" => Block::Ignored,
            "todo" => Block::Dropped,
            _ => Block::Paragraph(vec![line.clone()]),
        };
    }
    finish_block(&mut block, &mut paragraphs, &mut params, &mut returns);

    let mut paragraphs = paragraphs.into_iter();
    let summary = paragraphs.next();
    let rest: Vec<String> = paragraphs.collect();
    let details = if rest.is_empty() {
        None
    } else {
        Some(rest.join("\n\n"))
    };

    RawDoc {
        summary,
        details,
        returns,
        params,
    }
}

fn finish_block(
    block: &mut Block,
    paragraphs: &mut Vec<String>,
    params: &mut Vec<RawParamDoc>,
    returns: &mut Option<String>,
) {
    let finished = std::mem::replace(block, Block::Ignored);

    match finished {
        Block::Paragraph(lines) => {
            if let Some(text) = plain_text(&lines) {
                paragraphs.push(text);
            }
        }
        Block::Param { name, lines } => {
            if let Some(text) = plain_text(&lines) {
                params.push(RawParamDoc { name, text });
            }
        }
        Block::Returns(lines) => {
            if let Some(text) = plain_text(&lines) {
                *returns = Some(text);
            }
        }
        Block::Dropped | Block::Ignored => {}
    }
}

/// A line that starts with a block command: the command's name and the text after it. An inline
/// command at the start of a wrapped line (`@a limit`) continues the sentence instead.
fn leading_command(line: &str) -> Option<(&str, &str)> {
    let first_word = line.split_whitespace().next().unwrap_or("");
    if is_inline_command(first_word) {
        return None;
    }

    let after_marker = line.strip_prefix('@').or_else(|| line.strip_prefix('\\'))?;
    let name_end = after_marker
        .find(|ch: char| !ch.is_ascii_alphabetic())
        .unwrap_or(after_marker.len());
    if name_end == 0 {
        return None;
    }

    let name = &after_marker[..name_end];
    let rest = after_marker[name_end..].trim();

    Some((name, rest))
}

/// `name text…` of a `@param` line; a direction such as `[in]` before the name is skipped.
fn split_param_name(rest: &str) -> (String, &str) {
    let rest = rest.trim_start();
    let rest = match rest.strip_prefix('[') {
        Some(after_bracket) => after_bracket
            .split_once(']')
            .map_or(rest, |(_, after)| after.trim_start()),
        None => rest,
    };

    match rest.split_once(char::is_whitespace) {
        Some((name, text)) => (name.to_string(), text.trim_start()),
        None => (rest.to_string(), ""),
    }
}

/// The lines as one plain sentence run, or `None` when nothing is said.
fn plain_text(lines: &[String]) -> Option<String> {
    let joined = lines.join(" ");
    let words: Vec<&str> = joined
        .split_whitespace()
        .filter(|word| !is_inline_command(word))
        .collect();
    if words.is_empty() {
        return None;
    }

    Some(words.join(" "))
}

/// The inline commands that only mark the next word: `\c word` reads as `word`.
fn is_inline_command(word: &str) -> bool {
    matches!(
        word,
        "\\c" | "@c" | "\\p" | "@p" | "\\a" | "@a" | "\\ref" | "@ref"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc_of(source: &str) -> Option<RawDoc> {
        let declaration_start = source.find("void ").expect("declaration in source");

        doc_comment_before(source, declaration_start)
    }

    #[test]
    fn reads_summary_params_and_return_of_a_block_comment() {
        let doc = doc_of(
            "/** Returns information about a specified block.\n\
             \x20* @param num height of the block to retrieve\n\
             \x20* @returns info about the block, or null if not found\n\
             \x20*/\n\
             void get_block( uint32_t num );",
        )
        .expect("doc");

        assert_eq!(
            doc.summary.as_deref(),
            Some("Returns information about a specified block.")
        );
        assert_eq!(doc.details, None);
        assert_eq!(
            doc.params,
            vec![RawParamDoc {
                name: "num".to_string(),
                text: "height of the block to retrieve".to_string(),
            }]
        );
        assert_eq!(
            doc.returns.as_deref(),
            Some("info about the block, or null if not found")
        );
    }

    #[test]
    fn joins_wrapped_lines_and_keeps_later_paragraphs_as_details() {
        let doc = doc_of(
            "/**\n\
             \x20* @brief Get the history of operations\n\
             \x20* @param limit Maximum number of operations to retrieve, must not exceed\n\
             \x20*              the configured value of\n\
             \x20*              @a api_limit_get_account_history\n\
             \x20* @return A list of operations\n\
             \x20*\n\
             \x20* This function fetches all relevant objects.\n\
             \x20*/\n\
             void get_history();",
        )
        .expect("doc");

        assert_eq!(
            doc.summary.as_deref(),
            Some("Get the history of operations")
        );
        assert_eq!(
            doc.params[0].text,
            "Maximum number of operations to retrieve, must not exceed the configured value of api_limit_get_account_history"
        );
        assert_eq!(doc.returns.as_deref(), Some("A list of operations"));
        assert_eq!(
            doc.details.as_deref(),
            Some("This function fetches all relevant objects.")
        );
    }

    #[test]
    fn inline_commands_give_way_to_the_bare_word() {
        let doc = doc_of(
            "/** Use the \\c lowerbound, @p limit, @a false and @ref get_asset_symbol, \\p a \\a b \\ref c @c d. */\n\
             void list();",
        )
        .expect("doc");

        assert_eq!(
            doc.summary.as_deref(),
            Some("Use the lowerbound, limit, false and get_asset_symbol, a b c d.")
        );
    }

    #[test]
    fn note_see_and_warning_stay_as_ordinary_paragraphs() {
        let doc = doc_of(
            "/** Sets a label.\n\
             \x20*\n\
             \x20* @note No two keys can have the same label.\n\
             \x20* @see \\c get_key_label() for the reverse\n\
             \x20* @warning This overwrites the label.\n\
             \x20*/\n\
             void set_key_label();",
        )
        .expect("doc");

        assert_eq!(doc.summary.as_deref(), Some("Sets a label."));
        assert_eq!(
            doc.details.as_deref(),
            Some(
                "No two keys can have the same label.\n\n\
                 get_key_label() for the reverse\n\n\
                 This overwrites the label."
            )
        );
    }

    #[test]
    fn ingroup_and_todo_are_left_out_and_an_unknown_command_stays_as_written() {
        let doc = doc_of(
            "/**\n\
             \x20* @ingroup Transaction Builder API\n\
             \x20*\n\
             \x20* Create a new transaction builder.\n\
             \x20* @todo Document default/max expiration time\n\
             \x20*       and its limits\n\
             \x20* @throw fc::exception If the space does not exist\n\
             \x20*/\n\
             void begin_builder_transaction();",
        )
        .expect("doc");

        assert_eq!(
            doc.summary.as_deref(),
            Some("Create a new transaction builder.")
        );
        assert_eq!(
            doc.details.as_deref(),
            Some("@throw fc::exception If the space does not exist")
        );
    }

    #[test]
    fn reads_a_run_of_triple_slash_lines_but_no_group_text_before_it() {
        let doc = doc_of(
            "/// @name Rooms\n\
             /// @{\n\
             /// The open tabs whose cheques @p cheque_key signs,\n\
             /// of one @p payee\n\
             void get_tabs();",
        )
        .expect("doc");

        assert_eq!(
            doc.summary.as_deref(),
            Some("The open tabs whose cheques cheque_key signs, of one payee")
        );
    }

    #[test]
    fn a_declaration_without_a_doc_comment_has_none() {
        assert_eq!(doc_of("int x;\n\nvoid copy_wallet_file();"), None);
        assert_eq!(doc_of("// plain comment\nvoid quit();"), None);
        assert_eq!(doc_of("/* plain block */\nvoid quit();"), None);
        assert_eq!(
            doc_of("/////////////\n// Blocks //\nvoid get_block();"),
            None
        );
        assert_eq!(doc_of("int x; ///< member note\nvoid quit();"), None);
    }

    #[test]
    fn only_the_comment_right_before_the_declaration_counts() {
        let doc = doc_of(
            "/** These methods are used for stealth transfers */\n\
             ///@{\n\
             /** Set a label. */\n\
             void set_key_label();",
        )
        .expect("doc");

        assert_eq!(doc.summary.as_deref(), Some("Set a label."));
    }
}
