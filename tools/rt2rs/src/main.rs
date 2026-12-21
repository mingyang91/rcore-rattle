//! rt2rs: erases Rattle's contracts and ghost code from a `.rt` file, leaving Rust.
//!
//! Usage:
//!   rt2rs erase IN.rt OUT.rs   write the erased file
//!   rt2rs check IN.rt OUT.rs   check that OUT.rs has exactly the tokens of IN.rt that are not
//!                              annotations, in order (comments and layout are not compared)
//!
//! What is erased, and nothing else:
//! - inner attributes `#![dialect(..)]`, `#![targets(..)]`, `#![total]`, `#![never_panics]`,
//!   `#![partial]`, `#![unconfined]`, and the same names as outer attributes;
//! - clauses `requires`, `ensures`, `total_if` and `panics_only_if`, each with an optional name and
//!   its braced proposition;
//! - `prove! { .. };`;
//! - ghost code: `ghost { .. };`, a ghost field `[pub] ghost NAME: { .. },` and a ghost member
//!   `ghost NAME = { .. };`.
//! Any other use of `ghost` is refused, as is an annotation that does not have one of these forms.

use std::process::ExitCode;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Ident,
    Literal,
    Punct,
    /// A character outside Rust's syntax, as in the AnTT text of a contract.
    Other,
}

#[derive(Clone, Debug)]
struct Token {
    kind: Kind,
    text: String,
    start: usize,
    end: usize,
}

const RATTLE_ATTRIBUTES: [&str; 6] = ["dialect", "targets", "total", "never_panics", "partial", "unconfined"];
const CLAUSES: [&str; 4] = ["requires", "ensures", "total_if", "panics_only_if"];

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_ascii_alphabetic()
}

fn is_ident_char(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

/// Splits Rust source into tokens. Comments and whitespace are skipped; every punctuation
/// character is a token of its own, which is enough to compare two token streams.
fn lex(source: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<(usize, char)> = source.char_indices().collect();
    let end_of = |i: usize| -> usize { chars.get(i).map_or(source.len(), |&(offset, _)| offset) };
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let (start, c) = chars[i];
        let next = chars.get(i + 1).map(|&(_, c)| c);
        if c.is_whitespace() {
            i += 1;
        } else if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i].1 != '\n' {
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            loop {
                match (chars.get(i).map(|p| p.1), chars.get(i + 1).map(|p| p.1)) {
                    (Some('/'), Some('*')) => {
                        depth += 1;
                        i += 2;
                    }
                    (Some('*'), Some('/')) => {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    }
                    (Some(_), _) => i += 1,
                    (None, _) => return Err(format!("unterminated block comment at byte {start}")),
                }
            }
        } else if c == '"' || (c == 'b' && next == Some('"')) {
            i += if c == 'b' { 2 } else { 1 };
            while i < chars.len() && chars[i].1 != '"' {
                i += if chars[i].1 == '\\' { 2 } else { 1 };
            }
            if i >= chars.len() {
                return Err(format!("unterminated string at byte {start}"));
            }
            i += 1;
            tokens.push(Token { kind: Kind::Literal, text: source[start..end_of(i)].to_string(), start, end: end_of(i) });
        } else if c == '\'' || (c == 'b' && next == Some('\'')) {
            // A character literal, or a lifetime if no closing quote follows the first character.
            let body = i + if c == 'b' { 2 } else { 1 };
            let escaped = chars.get(body).map(|p| p.1) == Some('\\');
            let mut close = body + if escaped { 2 } else { 1 };
            if escaped {
                while close < chars.len() && chars[close].1 != '\'' {
                    close += 1;
                }
            }
            if chars.get(close).map(|p| p.1) == Some('\'') {
                i = close + 1;
                tokens.push(Token { kind: Kind::Literal, text: source[start..end_of(i)].to_string(), start, end: end_of(i) });
            } else {
                i += 1;
                tokens.push(Token { kind: Kind::Punct, text: "'".to_string(), start, end: end_of(i) });
            }
        } else if c.is_ascii_digit() {
            while i < chars.len() && (is_ident_char(chars[i].1) || chars[i].1 == '.' && chars.get(i + 1).is_some_and(|p| p.1.is_ascii_digit())) {
                i += 1;
            }
            tokens.push(Token { kind: Kind::Literal, text: source[start..end_of(i)].to_string(), start, end: end_of(i) });
        } else if is_ident_start(c) {
            while i < chars.len() && is_ident_char(chars[i].1) {
                i += 1;
            }
            tokens.push(Token { kind: Kind::Ident, text: source[start..end_of(i)].to_string(), start, end: end_of(i) });
        } else {
            i += 1;
            let kind = if c.is_ascii() { Kind::Punct } else { Kind::Other };
            tokens.push(Token { kind, text: c.to_string(), start, end: end_of(i) });
        }
    }
    Ok(tokens)
}

fn is(tokens: &[Token], at: usize, kind: Kind, text: &str) -> bool {
    tokens.get(at).is_some_and(|t| t.kind == kind && t.text == text)
}

fn punct(tokens: &[Token], at: usize, text: &str) -> bool {
    is(tokens, at, Kind::Punct, text)
}

/// The index just past the group that opens at `open` with `(`, `[` or `{`.
fn group_end(tokens: &[Token], open: usize) -> Result<usize, String> {
    let (left, right) = match tokens[open].text.as_str() {
        "(" => ("(", ")"),
        "[" => ("[", "]"),
        "{" => ("{", "}"),
        other => return Err(format!("expected a bracket at byte {}, found `{other}`", tokens[open].start)),
    };
    let mut depth = 0;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        if token.kind == Kind::Punct && token.text == left {
            depth += 1;
        } else if token.kind == Kind::Punct && token.text == right {
            depth -= 1;
            if depth == 0 {
                return Ok(at + 1);
            }
        }
    }
    Err(format!("unbalanced `{left}` at byte {}", tokens[open].start))
}

/// The annotations of a file, as ranges of token indices `[first, past)`, in order.
fn annotations(tokens: &[Token]) -> Result<Vec<(usize, usize)>, String> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let token = &tokens[at];
        let span = if punct(tokens, at, "#") {
            let open = if punct(tokens, at + 1, "!") { at + 2 } else { at + 1 };
            let named = tokens.get(open + 1).filter(|t| t.kind == Kind::Ident).map(|t| t.text.as_str());
            if punct(tokens, open, "[") && named.is_some_and(|name| RATTLE_ATTRIBUTES.contains(&name)) {
                Some((at, group_end(tokens, open)?))
            } else {
                None
            }
        } else if token.kind == Kind::Ident && CLAUSES.contains(&token.text.as_str()) {
            let open = if tokens.get(at + 1).is_some_and(|t| t.kind == Kind::Ident) { at + 2 } else { at + 1 };
            if !punct(tokens, open, "{") {
                return Err(format!("`{}` at byte {} has no braced proposition", token.text, token.start));
            }
            Some((at, group_end(tokens, open)?))
        } else if is(tokens, at, Kind::Ident, "prove") && punct(tokens, at + 1, "!") {
            let past = group_end(tokens, at + 2)?;
            if !punct(tokens, past, ";") {
                return Err(format!("`prove!` at byte {} does not end with `;`", token.start));
            }
            Some((at, past + 1))
        } else if is(tokens, at, Kind::Ident, "ghost") {
            Some(ghost(tokens, at)?)
        } else {
            None
        };
        match span {
            Some((first, past)) => {
                found.push((first, past));
                at = past;
            }
            None => at += 1,
        }
    }
    Ok(found)
}

/// The ghost item that starts at `at`, with a `pub` before it.
fn ghost(tokens: &[Token], at: usize) -> Result<(usize, usize), String> {
    let first = if at > 0 && is(tokens, at - 1, Kind::Ident, "pub") { at - 1 } else { at };
    let byte = tokens[at].start;
    // `ghost { .. };`
    if punct(tokens, at + 1, "{") {
        let past = group_end(tokens, at + 1)?;
        return if punct(tokens, past, ";") { Ok((first, past + 1)) } else { Err(format!("ghost block at byte {byte} does not end with `;`")) };
    }
    // `ghost NAME: { .. },` and `ghost NAME = { .. };`
    let named = tokens.get(at + 1).is_some_and(|t| t.kind == Kind::Ident);
    if named && (punct(tokens, at + 2, ":") || punct(tokens, at + 2, "=")) && punct(tokens, at + 3, "{") {
        let past = group_end(tokens, at + 3)?;
        let ends = if punct(tokens, at + 2, ":") { "," } else { ";" };
        if punct(tokens, past, ends) {
            return Ok((first, past + 1));
        }
        if ends == "," && punct(tokens, past, "}") {
            return Ok((first, past));
        }
        return Err(format!("ghost item at byte {byte} does not end with `{ends}`"));
    }
    Err(format!("unsupported use of `ghost` at byte {byte}"))
}

/// Deletes the byte ranges of the annotations. A line that holds nothing else is deleted whole,
/// and a space is left where the deletion would join two tokens.
fn erase(source: &str, tokens: &[Token], spans: &[(usize, usize)]) -> String {
    let mut out = String::with_capacity(source.len());
    let mut kept = 0;
    for &(first, past) in spans {
        let mut start = tokens[first].start;
        let mut end = tokens[past - 1].end;
        let line_start = source[..start].rfind('\n').map_or(0, |n| n + 1);
        let line_end = source[end..].find('\n').map_or(source.len(), |n| end + n);
        if source[line_start..start].trim().is_empty() && source[end..line_end].trim().is_empty() {
            start = line_start;
            end = (line_end + 1).min(source.len());
        }
        out.push_str(&source[kept..start.max(kept)]);
        let before = out.chars().last().is_some_and(|c| !c.is_whitespace());
        let after = source[end..].chars().next().is_some_and(|c| !c.is_whitespace());
        if before && after {
            out.push(' ');
        }
        kept = end;
    }
    out.push_str(&source[kept..]);
    out
}

fn without_annotations(tokens: &[Token], spans: &[(usize, usize)]) -> Vec<(Kind, String)> {
    let mut left = Vec::new();
    let mut at = 0;
    for &(first, past) in spans {
        left.extend(tokens[at..first].iter().map(|t| (t.kind.clone(), t.text.clone())));
        at = past;
    }
    left.extend(tokens[at..].iter().map(|t| (t.kind.clone(), t.text.clone())));
    left
}

fn run(args: &[String]) -> Result<(), String> {
    let [command, input, output] = args else {
        return Err("usage: rt2rs erase|check IN.rt OUT.rs".to_string());
    };
    let source = std::fs::read_to_string(input).map_err(|e| format!("{input}: {e}"))?;
    let tokens = lex(&source).map_err(|e| format!("{input}: {e}"))?;
    let spans = annotations(&tokens).map_err(|e| format!("{input}: {e}"))?;
    match command.as_str() {
        "erase" => {
            let header = format!("// Generated by tools/rt2rs from {input}. Do not edit.\n\n");
            let text = header + &erase(&source, &tokens, &spans);
            std::fs::write(output, text).map_err(|e| format!("{output}: {e}"))
        }
        "check" => {
            let expected = without_annotations(&tokens, &spans);
            let generated = std::fs::read_to_string(output).map_err(|e| format!("{output}: {e}"))?;
            let actual: Vec<(Kind, String)> =
                lex(&generated).map_err(|e| format!("{output}: {e}"))?.into_iter().map(|t| (t.kind, t.text)).collect();
            if let Some(other) = actual.iter().find(|(kind, _)| *kind == Kind::Other) {
                return Err(format!("{output}: `{}` is not Rust", other.1));
            }
            match expected.iter().zip(&actual).position(|(a, b)| a != b) {
                None if expected.len() == actual.len() => Ok(()),
                None => Err(format!("{output}: {} tokens, expected {}", actual.len(), expected.len())),
                Some(n) => Err(format!("{output}: token {n} is `{}`, expected `{}`", actual[n].1, expected[n].1)),
            }
        }
        other => Err(format!("unknown command `{other}`")),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("rt2rs: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn erased(source: &str) -> String {
        let tokens = lex(source).unwrap();
        erase(source, &tokens, &annotations(&tokens).unwrap())
    }

    #[test]
    fn erases_contracts_and_attributes() {
        let source = "#![targets(\"x86_64-linux\")]\n\n#[total]\npub fn f(x: u8) -> u8\n    requires { x < 3 }\n    ensures named { result ≡ x }\n{\n    prove! { x ≡ x };\n    x\n}\n";
        assert_eq!(erased(source), "\npub fn f(x: u8) -> u8\n{\n    x\n}\n");
    }

    #[test]
    fn erases_ghost_items() {
        let source = "ghost { from native.List use get_elem? };\nstruct S {\n    n: u8,\n    ghost even: { n % 2 ≡ 0 },\n}\n";
        assert_eq!(erased(source), "struct S {\n    n: u8,\n}\n");
    }

    #[test]
    fn keeps_tokens_apart() {
        assert_eq!(erased("fn f() -> u8 ensures { result ≡ 1 }{ 1 }"), "fn f() -> u8 { 1 }");
    }

    #[test]
    fn refuses_other_ghost_forms() {
        let tokens = lex("fn f(ghost n: u8) {}").unwrap();
        assert!(annotations(&tokens).is_err());
    }

    #[test]
    fn tells_lifetimes_from_characters() {
        let kinds: Vec<Kind> = lex("'a' 'b b'c' '\\n'").unwrap().into_iter().map(|t| t.kind).collect();
        assert_eq!(kinds, [Kind::Literal, Kind::Punct, Kind::Ident, Kind::Literal, Kind::Literal]);
    }
}
