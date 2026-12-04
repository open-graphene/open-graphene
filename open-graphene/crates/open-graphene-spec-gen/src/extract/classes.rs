use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;

use super::doc_comments::doc_comment_before;
use super::facts::{RawClass, RawField, RawMethod, RawParam, SourceLoc};
use super::lexer::{
    blank_comments_and_directives, find_matching_delimiter, find_matching_paren, line_number,
};

/// A header as the extractor reads it: the original text, where doc comments are read, and the
/// same text with comments and directives blanked, where the code is parsed. Both have the same
/// byte offsets.
struct HeaderText<'a> {
    original: &'a str,
    code: &'a str,
}

pub fn extract_classes(source_text: &str, file: &Path) -> Vec<RawClass> {
    let code = blank_comments_and_directives(source_text);
    let text = HeaderText {
        original: source_text,
        code: &code,
    };

    extract_records(&text, 0..code.len(), file)
}

/// The classes and structs declared in `range` of the header, nested ones after their parent.
fn extract_records(text: &HeaderText, range: Range<usize>, file: &Path) -> Vec<RawClass> {
    let code = &text.code[..range.end];
    let mut classes = Vec::new();
    let mut offset = range.start;

    while let Some((record_start, keyword)) = find_next_record_keyword(code, offset) {
        if !is_keyword_boundary(code, record_start, keyword.len()) {
            offset = record_start + keyword.len();
            continue;
        }

        let Some((name, after_name)) = parse_class_name(code, record_start + keyword.len()) else {
            offset = record_start + keyword.len();
            continue;
        };
        let next_open_brace = code[after_name..].find('{').map(|idx| after_name + idx);
        let next_semicolon = code[after_name..].find(';').map(|idx| after_name + idx);
        if next_semicolon.is_some_and(|semicolon| {
            next_open_brace.is_none_or(|open_brace| semicolon < open_brace)
        }) {
            offset = next_semicolon.expect("checked above") + 1;
            continue;
        }
        let Some(open_brace) = next_open_brace else {
            offset = after_name;
            continue;
        };
        let Some(close_brace) = find_matching_brace(code, open_brace) else {
            offset = open_brace + 1;
            continue;
        };

        let body = open_brace + 1..close_brace;
        let (fields, extension_aliases) = extract_fields_from_class_body(text, body.clone(), file);
        classes.push(RawClass {
            name: name.clone(),
            qualified_name: None,
            methods: extract_methods_from_class_body(text, body.clone(), file),
            fields,
            extension_aliases,
            source: SourceLoc {
                file: file.to_path_buf(),
                line: line_number(text.code, record_start),
            },
        });

        let mut nested_classes = extract_records(text, body, file);
        // Record the nesting path so a nested class (e.g.
        // `stealth_confirmation::memo_data`) can never be confused with a
        // top-level class of the same short name.
        for nested in &mut nested_classes {
            nested.qualified_name = Some(match nested.qualified_name.take() {
                Some(inner_path) => format!("{name}::{inner_path}"),
                None => format!("{name}::{}", nested.name),
            });
        }
        classes.extend(nested_classes);
        offset = close_brace + 1;
    }

    classes
}

fn find_next_record_keyword(source: &str, offset: usize) -> Option<(usize, &'static str)> {
    let class_start = source[offset..]
        .find("class ")
        .map(|relative| (offset + relative, "class"));
    let struct_start = source[offset..]
        .find("struct ")
        .map(|relative| (offset + relative, "struct"));

    match (class_start, struct_start) {
        (Some(class_start), Some(struct_start)) => Some(std::cmp::min_by_key(
            class_start,
            struct_start,
            |(index, _)| *index,
        )),
        (Some(class_start), None) => Some(class_start),
        (None, Some(struct_start)) => Some(struct_start),
        (None, None) => None,
    }
}

/// Where the declaration of a statement starts: after leading whitespace and access labels.
fn declaration_start(code: &str, statement: Range<usize>) -> usize {
    let mut position = statement.start;

    loop {
        let rest = &code[position..statement.end];
        let trimmed = rest.trim_start();
        position += rest.len() - trimmed.len();

        let label = ["public:", "private:", "protected:"]
            .into_iter()
            .find(|label| trimmed.starts_with(label));
        match label {
            Some(label) => position += label.len(),
            None => return position,
        }
    }
}

/// The method declarations of a class body: those ended by `;` and those with an inline body
/// (`string get_account_name( … ) const { … }`), each with the doc comment right before it.
fn extract_methods_from_class_body(
    text: &HeaderText,
    body: Range<usize>,
    file: &Path,
) -> Vec<RawMethod> {
    let mut methods = Vec::new();
    let mut statement_start = body.start;
    let mut inline_body_open = None;
    let mut paren_depth = 0usize;
    let mut angle_depth = 0usize;
    let mut brace_depth = 0usize;

    for (relative_index, ch) in text.code[body.clone()].char_indices() {
        let index = body.start + relative_index;
        match ch {
            '(' if brace_depth == 0 => paren_depth += 1,
            ')' if brace_depth == 0 => paren_depth = paren_depth.saturating_sub(1),
            '<' if brace_depth == 0 => angle_depth += 1,
            '>' if brace_depth == 0 => angle_depth = angle_depth.saturating_sub(1),
            // A brace inside a parameter list is a default (`limit = {}`), not a body.
            '{' | '}' if paren_depth > 0 && brace_depth == 0 => {}
            '{' => {
                if brace_depth == 0 {
                    inline_body_open = Some(index);
                }
                brace_depth += 1;
            }
            '}' => {
                brace_depth = brace_depth.saturating_sub(1);
                if brace_depth == 0 {
                    if let Some(open) = inline_body_open.take() {
                        let declaration = statement_start..open;
                        let has_body = true;
                        if let Some(method) =
                            method_from_declaration(text, declaration, has_body, file)
                        {
                            methods.push(method);
                        }
                    }
                    statement_start = index + ch.len_utf8();
                }
            }
            ';' if paren_depth == 0 && angle_depth == 0 && brace_depth == 0 => {
                let declaration = statement_start..index;
                let has_body = false;
                if let Some(method) = method_from_declaration(text, declaration, has_body, file) {
                    methods.push(method);
                }
                statement_start = index + ch.len_utf8();
            }
            _ => {}
        }
    }

    methods
}

fn method_from_declaration(
    text: &HeaderText,
    declaration: Range<usize>,
    has_body: bool,
    file: &Path,
) -> Option<RawMethod> {
    let start = declaration_start(text.code, declaration.clone());
    let line = line_number(text.code, start);

    let mut method = parse_method_statement(&text.code[declaration.clone()], file, line, has_body)?;
    method.doc = doc_comment_before(text.original, start);

    Some(method)
}

/// The fields of a class body, and the body's `using X = extension<…>;` aliases.
fn extract_fields_from_class_body(
    text: &HeaderText,
    body: Range<usize>,
    file: &Path,
) -> (Vec<RawField>, BTreeMap<String, String>) {
    let code = text.code;
    let mut fields = Vec::new();
    let mut extension_aliases = BTreeMap::new();
    let mut statement_start = body.start;
    let mut brace_open = body.start;
    let mut paren_depth = 0usize;
    let mut angle_depth = 0usize;
    let mut brace_depth = 0usize;

    for (relative_index, ch) in code[body.clone()].char_indices() {
        let index = body.start + relative_index;
        match ch {
            '(' if brace_depth == 0 => paren_depth += 1,
            ')' if brace_depth == 0 => paren_depth = paren_depth.saturating_sub(1),
            '<' if brace_depth == 0 => angle_depth += 1,
            '>' if brace_depth == 0 => angle_depth = angle_depth.saturating_sub(1),
            '{' => {
                if brace_depth == 0 {
                    brace_open = index;
                }
                brace_depth += 1;
            }
            '}' => {
                brace_depth = brace_depth.saturating_sub(1);
                if brace_depth == 0 {
                    let declaration =
                        strip_access_labels(code[statement_start..brace_open].trim()).trim();
                    let is_inline_record =
                        declaration.starts_with("struct ") || declaration.starts_with("class ");
                    // `vote_id_type vote_id { vote_id_type::witness };` declares a field.
                    let ends_statement =
                        code[index + ch.len_utf8()..].trim_start().starts_with(';');
                    let is_brace_initializer = ends_statement && !declaration.contains('(');

                    if !is_inline_record && !is_brace_initializer {
                        statement_start = index + ch.len_utf8();
                    }
                }
            }
            ';' if paren_depth == 0 && angle_depth == 0 && brace_depth == 0 => {
                let statement = &code[statement_start..index];
                let start = declaration_start(code, statement_start..index);
                let statement_line = line_number(code, start);
                let normalized = collapse_whitespace(statement);
                let declaration = strip_access_labels(&normalized).trim();
                if let Some(alias) = declaration.strip_prefix("using ")
                    && let Some((name, target)) = alias.split_once('=')
                    && target.trim().starts_with("extension<")
                {
                    extension_aliases.insert(name.trim().to_string(), target.trim().to_string());
                }
                for mut field in parse_field_statement(statement, file, statement_line) {
                    if let Some(target) = extension_aliases.get(&field.type_expr) {
                        field.type_expr = target.clone();
                    }
                    fields.push(field);
                }
                statement_start = index + ch.len_utf8();
            }
            _ => {}
        }
    }

    (fields, extension_aliases)
}

#[test]
fn class_local_extension_alias_is_resolved_without_leaking_to_other_classes() {
    let classes = extract_classes(
        "struct order { struct options_type { optional<uint16_t> flag; }; using extensions_type = extension<options_type>; extensions_type extensions; }; struct other { extensions_type extensions; };",
        Path::new("market.hpp"),
    );
    let order = classes.iter().find(|c| c.name == "order").unwrap();
    assert_eq!(order.fields[0].type_expr, "extension<options_type>");
    let other = classes.iter().find(|c| c.name == "other").unwrap();
    assert_eq!(other.fields[0].type_expr, "extensions_type");
}

fn parse_field_statement(statement: &str, file: &Path, line: usize) -> Vec<RawField> {
    let statement = collapse_whitespace(statement);
    let mut statement = strip_access_labels(&statement).trim().to_string();
    if statement.starts_with("struct ") || statement.starts_with("class ") {
        let Some(open) = statement.find('{') else {
            return vec![];
        };
        let Some(close) = find_matching_brace(&statement, open) else {
            return vec![];
        };
        let record_name = statement[..open].split_whitespace().nth(1).unwrap_or("");
        let declarator = statement[close + 1..].trim();
        if declarator.is_empty() {
            return vec![];
        }

        statement = format!("{record_name} {declarator}");
    } else if statement.ends_with('}')
        && let Some(initializer_open) = statement.find('{')
    {
        // A brace initializer: `vote_id_type vote_id { vote_id_type::witness }`.
        statement = statement[..initializer_open].trim_end().to_string();
    }

    if statement.is_empty()
        || statement.starts_with("typedef ")
        || statement.starts_with("using ")
        || statement.starts_with("friend ")
        || statement.starts_with("enum ")
        || statement.starts_with("struct ")
        || statement.starts_with("static ")
    {
        return vec![];
    }

    let declarators = split_top_level(&statement, ',');
    let Some((first_without_default, _)) =
        declarators.first().map(|value| split_default_value(value))
    else {
        return vec![];
    };
    if first_without_default.contains('(') {
        return vec![];
    }
    let Some((type_expr, first_name)) = split_type_and_param_name(first_without_default.trim())
    else {
        return vec![];
    };

    let mut fields = vec![RawField {
        name: first_name.to_string(),
        type_expr: type_expr.to_string(),
        source: SourceLoc {
            file: file.to_path_buf(),
            line,
        },
    }];

    for declarator in declarators.iter().skip(1) {
        let (without_default, _) = split_default_value(declarator);
        let name = without_default
            .trim()
            .trim_start_matches('*')
            .trim_start_matches('&')
            .trim();
        if !name.is_empty() {
            fields.push(RawField {
                name: name.to_string(),
                type_expr: type_expr.to_string(),
                source: SourceLoc {
                    file: file.to_path_buf(),
                    line,
                },
            });
        }
    }

    fields
}

/// A method declaration; `has_body` when an inline body followed it. A constructor's member
/// initializer list (`: weight_threshold(…)`) marks no method.
fn parse_method_statement(
    statement: &str,
    file: &Path,
    line: usize,
    has_body: bool,
) -> Option<RawMethod> {
    let statement = collapse_whitespace(statement);
    let statement = strip_access_labels(&statement).trim().to_string();
    if statement.is_empty()
        || statement.starts_with("typedef ")
        || statement.starts_with("using ")
        || statement.starts_with("friend ")
        || statement.starts_with("enum ")
        || statement.starts_with("struct ")
    {
        return None;
    }

    let open_paren = statement.find('(')?;
    let close_paren = find_matching_paren(&statement, open_paren)?;
    let before_params = statement[..open_paren].trim();
    let after_params = statement[close_paren + 1..].trim();
    let (return_type, name) = split_return_type_and_name(before_params)?;

    if name.starts_with('~') || return_type.is_empty() || name == return_type {
        return None;
    }
    if has_body && after_params.contains(':') {
        return None;
    }

    let params = parse_params(&statement[open_paren + 1..close_paren]);

    Some(RawMethod {
        name: name.to_string(),
        return_type: return_type.to_string(),
        params,
        is_const: after_params
            .split_whitespace()
            .any(|token| token == "const"),
        doc: None,
        source: SourceLoc {
            file: file.to_path_buf(),
            line,
        },
    })
}

fn strip_access_labels(mut statement: &str) -> &str {
    loop {
        let trimmed = statement.trim_start();
        if let Some(rest) = trimmed.strip_prefix("public:") {
            statement = rest;
        } else if let Some(rest) = trimmed.strip_prefix("private:") {
            statement = rest;
        } else if let Some(rest) = trimmed.strip_prefix("protected:") {
            statement = rest;
        } else {
            return trimmed;
        }
    }
}

fn split_return_type_and_name(before_params: &str) -> Option<(&str, &str)> {
    let end = before_params.trim_end().len();
    let trimmed = &before_params[..end];
    let name_start = trimmed
        .char_indices()
        .rev()
        .find(|(_, ch)| !(ch.is_ascii_alphanumeric() || *ch == '_'))
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    let name = trimmed[name_start..].trim();
    let return_type = trimmed[..name_start].trim();
    if name.is_empty() {
        None
    } else {
        Some((return_type, name))
    }
}

fn parse_params(params: &str) -> Vec<RawParam> {
    split_top_level(params, ',')
        .into_iter()
        .filter_map(|param| parse_param(&param))
        .collect()
}

fn parse_param(param: &str) -> Option<RawParam> {
    let param = param.trim();
    if param.is_empty() || param == "void" {
        return None;
    }

    let (without_default, default_value) = split_default_value(param);
    let (type_expr, name) = split_type_and_param_name(without_default.trim())?;

    Some(RawParam {
        name: name.to_string(),
        type_expr: type_expr.to_string(),
        default_value: default_value.map(str::to_string),
    })
}

fn split_default_value(param: &str) -> (&str, Option<&str>) {
    let mut paren_depth = 0usize;
    let mut angle_depth = 0usize;
    for (index, ch) in param.char_indices() {
        match ch {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '<' => angle_depth += 1,
            '>' => angle_depth = angle_depth.saturating_sub(1),
            '=' if paren_depth == 0 && angle_depth == 0 => {
                return (&param[..index], Some(param[index + ch.len_utf8()..].trim()));
            }
            _ => {}
        }
    }
    (param, None)
}

fn split_type_and_param_name(param: &str) -> Option<(&str, &str)> {
    let name_start = param
        .char_indices()
        .rev()
        .find(|(_, ch)| !(ch.is_ascii_alphanumeric() || *ch == '_'))
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    let name = param[name_start..].trim();
    let type_expr = param[..name_start].trim();
    if name.is_empty() || type_expr.is_empty() {
        None
    } else {
        Some((type_expr, name))
    }
}

fn parse_class_name(source: &str, mut offset: usize) -> Option<(String, usize)> {
    while source[offset..]
        .chars()
        .next()
        .is_some_and(char::is_whitespace)
    {
        offset += source[offset..].chars().next()?.len_utf8();
    }
    let start = offset;
    while source[offset..]
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        offset += source[offset..].chars().next()?.len_utf8();
    }
    if start == offset {
        None
    } else {
        Some((source[start..offset].to_string(), offset))
    }
}

fn collapse_whitespace(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn split_top_level(source: &str, delimiter: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut paren_depth = 0usize;
    let mut angle_depth = 0usize;

    for (index, ch) in source.char_indices() {
        match ch {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '<' => angle_depth += 1,
            '>' => angle_depth = angle_depth.saturating_sub(1),
            _ if ch == delimiter && paren_depth == 0 && angle_depth == 0 => {
                out.push(source[start..index].trim().to_string());
                start = index + ch.len_utf8();
            }
            _ => {}
        }
    }

    let trailing = source[start..].trim();
    if !trailing.is_empty() {
        out.push(trailing.to_string());
    }
    out
}

fn find_matching_brace(source: &str, open_brace: usize) -> Option<usize> {
    find_matching_delimiter(source, open_brace, b'{', b'}')
}

fn is_keyword_boundary(source: &str, start: usize, len: usize) -> bool {
    let before_ok = source[..start]
        .chars()
        .next_back()
        .is_none_or(|ch| !(ch == '_' || ch.is_ascii_alphanumeric()));
    let after_ok = source[start + len..]
        .chars()
        .next()
        .is_none_or(|ch| !(ch == '_' || ch.is_ascii_alphanumeric()));
    before_ok && after_ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn extracts_single_line_class_method_declaration() {
        let source = r#"
            class database_api
            {
            public:
               fc::variants get_objects(const vector<object_id_type>& ids) const;
            };
        "#;

        let classes = extract_classes(source, &PathBuf::from("database_api.hpp"));
        assert_eq!(classes.len(), 1);
        assert_eq!(classes[0].name, "database_api");
        assert_eq!(classes[0].methods.len(), 1);

        let method = &classes[0].methods[0];
        assert_eq!(method.name, "get_objects");
        assert_eq!(method.return_type, "fc::variants");
        assert!(method.is_const);
        assert_eq!(method.params.len(), 1);
        assert_eq!(method.params[0].name, "ids");
        assert_eq!(method.params[0].type_expr, "const vector<object_id_type>&");
    }

    #[test]
    fn skips_forward_declaration_before_class_body() {
        let source = r#"
            class database_api_impl;
            class database_api
            {
            public:
               fc::variants get_objects(const vector<object_id_type>& ids) const;
            };
        "#;

        let classes = extract_classes(source, &PathBuf::from("database_api.hpp"));
        assert_eq!(classes.len(), 1);
        assert_eq!(classes[0].name, "database_api");
        assert_eq!(classes[0].methods[0].name, "get_objects");
    }

    #[test]
    fn extracts_fields_after_inline_constructor_bodies() {
        let source = r#"
            class operation_history_object
            {
            public:
               explicit operation_history_object( const operation& o ):op(o){}
               operation_history_object() = default;
               operation         op;
               operation_result  result;
               uint32_t          block_num = 0;
            };
        "#;

        let classes = extract_classes(source, &PathBuf::from("operation_history_object.hpp"));
        let fields = &classes[0].fields;
        assert_eq!(fields.len(), 3);
        assert_eq!(fields[0].name, "op");
        assert_eq!(fields[0].type_expr, "operation");
        assert_eq!(fields[1].name, "result");
        assert_eq!(fields[1].type_expr, "operation_result");
        assert_eq!(fields[2].name, "block_num");
        assert_eq!(fields[2].type_expr, "uint32_t");
    }

    #[test]
    fn extracts_field_with_function_call_default_value() {
        let source = r#"
            struct asset_options
            {
               share_type max_supply = GRAPHENE_MAX_SHARE_SUPPLY;
               price core_exchange_rate = price(asset(), asset(0, asset_id_type(1)));
               string description;
            };
        "#;

        let classes = extract_classes(source, &PathBuf::from("asset_ops.hpp"));
        assert_eq!(classes[0].fields.len(), 3);
        assert_eq!(classes[0].fields[0].name, "max_supply");
        assert_eq!(classes[0].fields[0].type_expr, "share_type");
        assert_eq!(classes[0].fields[1].name, "core_exchange_rate");
        assert_eq!(classes[0].fields[1].type_expr, "price");
        assert_eq!(classes[0].fields[2].name, "description");
        assert_eq!(classes[0].fields[2].type_expr, "string");
    }

    #[test]
    fn extracts_struct_fields() {
        let source = r#"
            struct asset
            {
               share_type amount;
               asset_id_type asset_id;
            };
        "#;

        let classes = extract_classes(source, &PathBuf::from("asset.hpp"));
        assert_eq!(classes.len(), 1);
        assert_eq!(classes[0].name, "asset");
        assert_eq!(classes[0].fields.len(), 2);
        assert_eq!(classes[0].fields[0].name, "amount");
        assert_eq!(classes[0].fields[1].name, "asset_id");
    }

    #[test]
    fn extracts_authority_fields_after_methods_and_friend_operators() {
        let source = r#"
            struct authority
            {
               authority(){}
               template<class ...Args>
               authority(uint32_t threshhold, Args... auths)
                  : weight_threshold(threshhold)
               {
                  add_authorities(auths...);
               }

               enum classification
               {
                  owner  = 0,
                  active = 1,
                  key    = 2
               };
               void add_authority( const public_key_type& k, weight_type w )
               {
                  key_auths[k] = w;
               }
               vector<public_key_type> get_keys() const
               {
                  vector<public_key_type> result;
                  return result;
               }
               friend bool operator == ( const authority& a, const authority& b )
               {
                  return (a.weight_threshold == b.weight_threshold) &&
                         (a.account_auths == b.account_auths) &&
                         (a.key_auths == b.key_auths) &&
                         (a.address_auths == b.address_auths);
               }
               friend bool operator!= ( const authority& a, const authority& b ) { return !(a==b); }
               uint32_t num_auths()const { return account_auths.size() + key_auths.size() + address_auths.size(); }
               void     clear() { account_auths.clear(); key_auths.clear(); address_auths.clear(); weight_threshold = 0; }

               static authority null_authority()
               {
                  return authority( 1, GRAPHENE_NULL_ACCOUNT, 1 );
               }

               uint32_t                              weight_threshold = 0;
               flat_map<account_id_type,weight_type> account_auths;
               flat_map<public_key_type,weight_type> key_auths;
               flat_map<address,weight_type>         address_auths;
            };
        "#;

        let classes = extract_classes(source, &PathBuf::from("authority.hpp"));
        let authority = classes
            .iter()
            .find(|class| class.name == "authority")
            .expect("authority extracted");
        assert_authority_fields(&authority.fields);
    }

    /// A verbatim copy of mirrornet-core's `libraries/protocol/include/graphene/protocol/authority.hpp`
    /// (unchanged from BitShares), kept in the crate so the test needs no chain checkout.
    #[test]
    fn extracts_real_mirrornet_authority_fields() {
        let source = include_str!("../../tests/fixtures/sources/mirrornet-core/authority.hpp");
        let classes = extract_classes(source, &PathBuf::from("authority.hpp"));
        let authority = classes
            .iter()
            .find(|class| class.name == "authority")
            .expect("authority extracted");
        assert_authority_fields(&authority.fields);
    }

    fn assert_authority_fields(fields: &[RawField]) {
        assert_eq!(fields.len(), 4);
        assert_eq!(fields[0].name, "weight_threshold");
        assert_eq!(fields[0].type_expr, "uint32_t");
        assert_eq!(fields[1].name, "account_auths");
        assert_eq!(fields[1].type_expr, "flat_map<account_id_type,weight_type>");
        assert_eq!(fields[2].name, "key_auths");
        assert_eq!(fields[2].type_expr, "flat_map<public_key_type,weight_type>");
        assert_eq!(fields[3].name, "address_auths");
        assert_eq!(fields[3].type_expr, "flat_map<address,weight_type>");
    }

    #[test]
    fn extracts_empty_struct() {
        let source = "struct void_result{};";

        let classes = extract_classes(source, &PathBuf::from("base.hpp"));
        assert_eq!(classes.len(), 1);
        assert_eq!(classes[0].name, "void_result");
        assert!(classes[0].fields.is_empty());
    }

    #[test]
    fn extracts_nested_struct_fields() {
        let source = r#"
            struct account_create_operation {
               struct ext {
                  uint16_t null_ext;
               };
               extension<ext> extensions;
            };
        "#;

        let classes = extract_classes(source, &PathBuf::from("account.hpp"));
        let nested = classes
            .iter()
            .find(|class| class.name == "ext")
            .expect("nested ext extracted");
        assert_eq!(nested.fields.len(), 1);
        assert_eq!(nested.fields[0].name, "null_ext");
        assert_eq!(nested.fields[0].type_expr, "uint16_t");
    }

    #[test]
    fn extracts_multiple_field_declarators() {
        let source = r#"
            struct blind_transfer_operation
            {
               account_id_type from, to;
            };
        "#;

        let classes = extract_classes(source, &PathBuf::from("confidential.hpp"));
        assert_eq!(classes[0].fields.len(), 2);
        assert_eq!(classes[0].fields[0].name, "from");
        assert_eq!(classes[0].fields[0].type_expr, "account_id_type");
        assert_eq!(classes[0].fields[1].name, "to");
        assert_eq!(classes[0].fields[1].type_expr, "account_id_type");
    }

    #[test]
    fn ignores_macro_lines_inside_records() {
        let source = r#"
            struct restriction
            {
               #define GRAPHENE_OP_RESTRICTION_ARGUMENTS_VARIADIC \\
                  predicate,
               argument_type argument;
            };
        "#;

        let classes = extract_classes(source, &PathBuf::from("restriction.hpp"));
        assert_eq!(classes[0].fields.len(), 1);
        assert_eq!(classes[0].fields[0].name, "argument");
        assert_eq!(classes[0].fields[0].type_expr, "argument_type");
    }

    #[test]
    fn extracts_methods_with_an_inline_body_but_no_constructor() {
        let source = r#"
            class wallet_api
            {
            public:
               wallet_api( const wallet_data& initial_data ) : my( initial_data ) {}
               string get_account_name( const string& account_name_or_id ) const
               { return get_account( account_name_or_id ).name; }
               transaction_id_type get_transaction_id( const signed_transaction& trx )const { return trx.id(); }
               void lock()const;
            };
        "#;

        let classes = extract_classes(source, &PathBuf::from("wallet.hpp"));
        let names: Vec<&str> = classes[0]
            .methods
            .iter()
            .map(|method| method.name.as_str())
            .collect();

        assert_eq!(
            names,
            vec!["get_account_name", "get_transaction_id", "lock"]
        );
        assert_eq!(classes[0].methods[0].return_type, "string");
        assert!(classes[0].methods[0].is_const);
        assert_eq!(classes[0].methods[0].params[0].name, "account_name_or_id");
    }

    #[test]
    fn a_method_carries_the_doc_comment_and_the_line_of_its_declaration() {
        let source = "class wallet_api\n\
                      {\n\
                      public:\n\
                      \x20  /** Returns information about the given account.\n\
                      \x20   * @param account_name_or_id the name or ID of the account\n\
                      \x20   * @returns the public account data stored in the blockchain\n\
                      \x20   */\n\
                      \x20  account_object get_account( const string& account_name_or_id ) const;\n\
                      \n\
                      \x20  void quit()const;\n\
                      };\n";

        let classes = extract_classes(source, &PathBuf::from("wallet.hpp"));
        let get_account = &classes[0].methods[0];
        let quit = &classes[0].methods[1];

        assert_eq!(get_account.source.line, 8);
        let doc = get_account.doc.as_ref().expect("doc");
        assert_eq!(
            doc.summary.as_deref(),
            Some("Returns information about the given account.")
        );
        assert_eq!(doc.params[0].name, "account_name_or_id");
        assert_eq!(
            doc.returns.as_deref(),
            Some("the public account data stored in the blockchain")
        );
        assert_eq!(quit.source.line, 10);
        assert_eq!(quit.doc, None);
    }

    #[test]
    fn a_brace_initialized_default_parameter_keeps_its_method() {
        let source = "class wallet_api { public: vector<tab_object> get_tabs_by_payer( const string& account, const optional<uint32_t>& limit = {} )const; void quit()const; };";

        let classes = extract_classes(source, &PathBuf::from("wallet.hpp"));
        let get_tabs = &classes[0].methods[0];

        assert_eq!(get_tabs.name, "get_tabs_by_payer");
        assert_eq!(get_tabs.params[1].default_value.as_deref(), Some("{}"));
        assert_eq!(classes[0].methods[1].name, "quit");
    }

    #[test]
    fn extracts_a_brace_initialized_field() {
        let source = "class witness_object { public: public_key_type signing_key; vote_id_type vote_id { vote_id_type::witness }; uint64_t total_votes = 0; };";

        let classes = extract_classes(source, &PathBuf::from("witness_object.hpp"));
        let fields: Vec<(&str, &str)> = classes[0]
            .fields
            .iter()
            .map(|field| (field.name.as_str(), field.type_expr.as_str()))
            .collect();

        assert_eq!(
            fields,
            vec![
                ("signing_key", "public_key_type"),
                ("vote_id", "vote_id_type"),
                ("total_votes", "uint64_t")
            ]
        );
    }

    #[test]
    fn a_commented_out_default_is_no_default() {
        let source = "class wallet_api { public: signed_transaction approve_proposal( const string& id, bool broadcast /* = false */ )const; };";

        let classes = extract_classes(source, &PathBuf::from("wallet.hpp"));
        let broadcast = &classes[0].methods[0].params[1];

        assert_eq!(broadcast.name, "broadcast");
        assert_eq!(broadcast.default_value, None);
    }

    #[test]
    fn extracts_multiline_method_with_defaults() {
        let source = r#"
            class history_api
            {
            public:
               vector<operation_history_object> get_account_history(
                  const std::string& account_name_or_id,
                  operation_history_id_type stop = operation_history_id_type(),
                  uint32_t limit = application_options::get_default().api_limit_get_account_history,
                  operation_history_id_type start = operation_history_id_type()
               )const;
            };
        "#;

        let classes = extract_classes(source, &PathBuf::from("api.hpp"));
        let method = &classes[0].methods[0];
        assert_eq!(method.name, "get_account_history");
        assert_eq!(method.return_type, "vector<operation_history_object>");
        assert!(method.is_const);
        assert_eq!(method.params.len(), 4);
        assert_eq!(method.params[0].name, "account_name_or_id");
        assert_eq!(method.params[0].type_expr, "const std::string&");
        assert_eq!(method.params[1].name, "stop");
        assert_eq!(
            method.params[1].default_value.as_deref(),
            Some("operation_history_id_type()")
        );
        assert_eq!(method.params[2].name, "limit");
        assert_eq!(
            method.params[2].default_value.as_deref(),
            Some("application_options::get_default().api_limit_get_account_history")
        );
    }
}

#[test]
fn extracts_fields_declared_after_nested_record_bodies() {
    let classes = extract_classes(
        "class htlc { public: struct transfer_info { uint64_t amount; } transfer; struct condition_info { struct lock_info { uint16_t size; } hash_lock; } conditions; uint32_t tail; };",
        Path::new("htlc.hpp"),
    );
    let htlc = classes.iter().find(|class| class.name == "htlc").unwrap();
    let fields: Vec<_> = htlc
        .fields
        .iter()
        .map(|field| (field.name.as_str(), field.type_expr.as_str()))
        .collect();

    assert_eq!(
        fields,
        vec![
            ("transfer", "transfer_info"),
            ("conditions", "condition_info"),
            ("tail", "uint32_t")
        ]
    );
    let conditions = classes
        .iter()
        .find(|class| class.name == "condition_info")
        .unwrap();
    assert_eq!(conditions.fields[0].name, "hash_lock");
    assert_eq!(conditions.fields[0].type_expr, "lock_info");
}
