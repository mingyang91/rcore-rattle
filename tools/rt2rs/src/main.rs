//! rt2rs: erases Rattle's contracts and ghost code from a `.rt` file, leaving Rust.
//!
//! Usage:
//!   rt2rs erase [--root] IN.rt OUT.rs   write the erased file
//!   rt2rs check [--root] IN.rt OUT.rs   check that OUT.rs has exactly the tokens of IN.rt that are
//!                                       not annotations, in order (comments and layout are not
//!                                       compared)
//!
//! With `--root`, IN.rt is a crate's root. Rattle refuses `#![no_std]` in a `.rt` file, since the
//! build decides which library crates a crate sees, so `erase` writes `#![no_std]` first, and
//! `check` expects exactly those tokens before the rest.
//!
//! What is erased, and nothing else:
//! - inner attributes `#![dialect(..)]`, `#![targets(..)]`, `#![total]`, `#![never_panics]`,
//!   `#![partial]`, `#![unconfined]`, and the same names as outer attributes;
//! - clauses `requires`, `ensures`, `total_if` and `panics_only_if`, each with an optional name and
//!   its braced proposition;
//! - `prove! { .. };`;
//! - ghost code: `ghost { .. };`, a ghost field `[pub] ghost NAME: { .. },`, a trait's ghost
//!   member `ghost NAME: { .. };`, an impl's ghost member `ghost NAME = { .. };` and a ghost
//!   parameter, the clause `ghost NAME: { .. }` of a signature
//!   (calls pass no ghost argument in code, so a call has nothing to erase);
//! - models: an `impl Model for T { .. }` (with generics too) and a `use` of `..::marker::Model;`;
//! - `Drop` in a `#[derive(..)]`, with one comma beside it, or the whole attribute if it derives
//!   only `Drop`, and `+ Drop` at the end of a type parameter's bounds in the list `<..>` of a `fn`
//!   or an `impl`: Rust types may be dropped without it.
//! One item is replaced: `use ::core::cell::Seen;`, by the type in src/seen.rs. Rattle's `Seen<T>` is a
//! snapshot for contracts, a `PhantomData<*mut T>`, and Rust's `core` has no such type. Every use of the
//! name stays as it is, so `Seen::of(&e)` still evaluates `e` and borrows it. The path has to start with `::`,
//! since `core::..` may be a module of the crate. Another `use` of it that starts with `::core` is refused:
//! a rename, a list, a glob of `cell`, a `pub` or an attribute. Any other path to it is left, and rustc finds no such type,
//! with one exception: in an inner scope, a glob through a relative path or an alias, such as `use core::cell::*;`, which something else needs too, in a
//! module that has a `Seen` of its own with an `of`. There rustc takes the module's type. No source here has such a glob or such a type.
//! Each such item makes a type of its own, private as the import is; rustc refuses to mix two of them.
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
    let mut drops = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let token = &tokens[at];
        if is(tokens, at, Kind::Ident, "fn") && tokens.get(at + 1).is_some_and(|t| t.kind == Kind::Ident) && punct(tokens, at + 2, "<") {
            drops.extend(drop_bounds(tokens, at + 2));
        } else if is(tokens, at, Kind::Ident, "impl") && punct(tokens, at + 1, "<") {
            drops.extend(drop_bounds(tokens, at + 1));
        }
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
        } else if is(tokens, at, Kind::Ident, "impl") {
            model_impl(tokens, at)?
        } else if is(tokens, at, Kind::Ident, "use") {
            model_use(tokens, at).or(seen_use(tokens, at)?)
        } else if is(tokens, at, Kind::Ident, "derive") && punct(tokens, at + 1, "(") && at >= 2 && punct(tokens, at - 1, "[") {
            derive_drop(tokens, at)?
        } else if drops.contains(&at) {
            Some((at, at + 2))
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

/// Where `+ Drop` ends the bounds of a type parameter, in the list that opens at `open` with `<`.
fn drop_bounds(tokens: &[Token], open: usize) -> Vec<usize> {
    let mut found = Vec::new();
    let mut depth = 0;
    for at in open..tokens.len() {
        if ["<", "(", "[", "{"].iter().any(|left| punct(tokens, at, left)) {
            depth += 1;
        } else if [")", "]", "}"].iter().any(|right| punct(tokens, at, right)) || punct(tokens, at, ">") && !punct(tokens, at - 1, "-") {
            depth -= 1;
            if depth == 0 {
                break;
            }
        } else if depth == 1 && punct(tokens, at, "+") && is(tokens, at + 1, Kind::Ident, "Drop") && (punct(tokens, at + 2, ">") || punct(tokens, at + 2, ",")) {
            found.push(at);
        }
    }
    found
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
    // `ghost NAME: { .. },`, `ghost NAME: { .. };` and `ghost NAME = { .. };`
    let named = tokens.get(at + 1).is_some_and(|t| t.kind == Kind::Ident);
    if named && (punct(tokens, at + 2, ":") || punct(tokens, at + 2, "=")) && punct(tokens, at + 3, "{") {
        let past = group_end(tokens, at + 3)?;
        let ends = if punct(tokens, at + 2, ":") { "," } else { ";" };
        if punct(tokens, past, ends) || (ends == "," && punct(tokens, past, ";")) {
            return Ok((first, past + 1));
        }
        if ends == "," && punct(tokens, past, "}") {
            return Ok((first, past));
        }
        // A ghost parameter is a clause of a signature, followed by another clause or the body.
        if ends == "," && first == at {
            return Ok((at, past));
        }
        return Err(format!("ghost item at byte {byte} does not end with `{ends}`"));
    }
    Err(format!("unsupported use of `ghost` at byte {byte}"))
}

/// `impl Model for T { .. }` or `impl<..> Model for T<..> { .. }`, which only clauses read.
fn model_impl(tokens: &[Token], at: usize) -> Result<Option<(usize, usize)>, String> {
    let mut trait_at = at + 1;
    if punct(tokens, trait_at, "<") {
        let mut depth = 0;
        while trait_at < tokens.len() {
            match tokens[trait_at].text.as_str() {
                "<" if tokens[trait_at].kind == Kind::Punct => depth += 1,
                ">" if tokens[trait_at].kind == Kind::Punct => depth -= 1,
                _ => {}
            }
            trait_at += 1;
            if depth == 0 {
                break;
            }
        }
    }
    if !is(tokens, trait_at, Kind::Ident, "Model") || !is(tokens, trait_at + 1, Kind::Ident, "for") {
        return Ok(None);
    }
    let open = (trait_at + 2..tokens.len())
        .find(|&i| punct(tokens, i, "{"))
        .ok_or_else(|| format!("`impl Model` at byte {} has no body", tokens[at].start))?;
    Ok(Some((at, group_end(tokens, open)?)))
}

/// `use ..::marker::Model;`, an import that only `impl Model` needs.
fn model_use(tokens: &[Token], at: usize) -> Option<(usize, usize)> {
    let end = (at + 1..tokens.len()).find(|&i| punct(tokens, i, ";"))?;
    let path: Vec<&str> = tokens[at + 1..end].iter().map(|t| t.text.as_str()).collect();
    path.ends_with(&["marker", ":", ":", "Model"]).then_some((at, end + 1))
}

/// What stands for `use ::core::cell::Seen;`.
const SEEN: &str = include_str!("seen.rs");

/// The one form in which a file may import it, up to its `;`.
const SEEN_IMPORT: [&str; 10] = ["use", ":", ":", "core", ":", ":", "cell", ":", ":", "Seen"];

/// That import, at `at`. Any other `use ::core..` that brings `Seen` in is refused, since rustc would not refuse each of them: a false `cfg` hides
/// the import from it, and a glob need not hold a `Seen`.
fn seen_use(tokens: &[Token], at: usize) -> Result<Option<(usize, usize)>, String> {
    let item: Vec<&str> = tokens[at..].iter().map(|t| t.text.as_str()).take_while(|&text| text != ";").collect();
    let has = |word| item.contains(&word);
    if !item.starts_with(&SEEN_IMPORT[..4]) || !has("cell") || !(has("Seen") || has("*")) {
        return Ok(None);
    }
    // An outer attribute or a `pub` before it would belong to the first item of seen.rs alone. So it comes first, or after an item, `{` or an inner attribute.
    let first = at == 0 || [";", "{", "}"].iter().any(|end| punct(tokens, at - 1, end));
    let after_inner = (1..at).any(|i| punct(tokens, i - 1, "!") && group_end(tokens, i) == Ok(at));
    if item != SEEN_IMPORT || !punct(tokens, at + item.len(), ";") || !(first || after_inner) {
        return Err(format!("`Seen` at byte {} is not imported by `use ::core::cell::Seen;` alone", tokens[at].start));
    }
    Ok(Some((at, at + item.len() + 1)))
}

/// What stands in the generated file for the annotation `[first, past)`: nothing, but for `Seen`.
fn stands_for(tokens: &[Token], first: usize, past: usize) -> &'static str {
    if is(tokens, first, Kind::Ident, "use") && is(tokens, past - 2, Kind::Ident, "Seen") { SEEN.trim_end() } else { "" }
}

/// `Drop` in the list of `#[derive(..)]` at `at`.
fn derive_drop(tokens: &[Token], at: usize) -> Result<Option<(usize, usize)>, String> {
    let close = group_end(tokens, at + 1)? - 1;
    let items: Vec<usize> = (at + 2..close).collect();
    let Some(&drop) = items.iter().find(|&&i| is(tokens, i, Kind::Ident, "Drop")) else {
        return Ok(None);
    };
    if items.len() == 1 {
        let hash = at - 2;
        let open = if punct(tokens, hash, "#") { hash } else { return Err(format!("odd derive at byte {}", tokens[at].start)) };
        return Ok(Some((open, close + 2)));
    }
    if punct(tokens, drop + 1, ",") {
        return Ok(Some((drop, drop + 2)));
    }
    Ok(Some((drop - 1, drop + 1)))
}

/// Deletes the byte ranges of the annotations. A line that holds nothing else is deleted whole, a
/// clause before a `;` takes the space before it along, and a space is left where the deletion
/// would join two words.
fn erase(source: &str, tokens: &[Token], spans: &[(usize, usize)]) -> String {
    let mut out = String::with_capacity(source.len());
    let mut kept = 0;
    for &(first, past) in spans {
        let mut start = tokens[first].start;
        let mut end = tokens[past - 1].end;
        let instead = stands_for(tokens, first, past);
        let line_start = source[..start].rfind('\n').map_or(0, |n| n + 1);
        let line_end = source[end..].find('\n').map_or(source.len(), |n| end + n);
        if instead.is_empty() && source[line_start..start].trim().is_empty() && source[end..line_end].trim().is_empty() {
            start = line_start;
            end = (line_end + 1).min(source.len());
        } else if source[end..].trim_start_matches([' ', '\t']).starts_with(';') {
            // A clause that ends a declaration: its `;` joins the signature again.
            start = kept.max(source[..start].trim_end().len());
        }
        out.push_str(&source[kept..start.max(kept)]);
        out.push_str(instead);
        if out.ends_with(['(', '[', '<']) {
            end += source[end..].len() - source[end..].trim_start_matches([' ', '\t']).len();
        }
        let joins = |c: char| c.is_alphanumeric() || c == '_';
        let before = out.chars().last().is_some_and(joins);
        let after = source[end..].chars().next().is_some_and(joins);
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
        left.extend(lex(stands_for(tokens, first, past)).unwrap().into_iter().map(|t| (t.kind, t.text)));
        at = past;
    }
    left.extend(tokens[at..].iter().map(|t| (t.kind.clone(), t.text.clone())));
    left
}

/// What `erase --root` puts first in a crate's root.
const ROOT_HEADER: &str = "#![no_std]\n";

fn run(args: &[String]) -> Result<(), String> {
    let (root, rest) = match args {
        [command, flag, rest @ ..] if flag == "--root" => (true, [&[command.clone()][..], rest].concat()),
        _ => (false, args.to_vec()),
    };
    let [command, input, output] = &rest[..] else {
        return Err("usage: rt2rs erase|check [--root] IN.rt OUT.rs".to_string());
    };
    let source = std::fs::read_to_string(input).map_err(|e| format!("{input}: {e}"))?;
    let tokens = lex(&source).map_err(|e| format!("{input}: {e}"))?;
    let spans = annotations(&tokens).map_err(|e| format!("{input}: {e}"))?;
    match command.as_str() {
        "erase" => {
            let header = format!(
                "// Generated by tools/rt2rs from {input}. Do not edit.\n{}\n",
                if root { ROOT_HEADER } else { "" }
            );
            let text = header + &erase(&source, &tokens, &spans);
            std::fs::write(output, text).map_err(|e| format!("{output}: {e}"))
        }
        "check" => {
            let mut expected = without_annotations(&tokens, &spans);
            if root {
                let header = lex(ROOT_HEADER)?.into_iter().map(|t| (t.kind, t.text));
                expected = header.chain(expected).collect();
            }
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
    fn erases_drop_bounds() {
        assert_eq!(erased("fn f<H: Hal + Drop, T: A + Drop + B>(h: H) {}\n"), "fn f<H: Hal , T: A + Drop + B>(h: H) {}\n");
        assert_eq!(erased("impl<F: Fn(u8) -> u8 + Drop> S<F> {}\n"), "impl<F: Fn(u8) -> u8 > S<F> {}\n");
    }

    #[test]
    fn keeps_drop_elsewhere() {
        for source in ["fn f<T: A>() { g(a + Drop, b); let c = a < b + Drop; }", "fn f<T: Into<dyn A + Drop>>() {}", "struct S<T: A + Drop>(T);"] {
            assert_eq!(erased(source), source);
        }
    }

    #[test]
    fn keeps_drop_after_a_function_pointer() {
        let source = "fn f(g: fn(<dyn A + Drop>::X) -> u8) {}";
        assert_eq!(erased(source), source);
    }

    #[test]
    fn keeps_tokens_apart() {
        assert_eq!(erased("fn f() -> u8 ensures { result ≡ 1 }{ 1 }"), "fn f() -> u8 { 1 }");
        assert_eq!(erased("fn f() -> u8 requires { true }where u8: Copy {}"), "fn f() -> u8 where u8: Copy {}");
    }

    #[test]
    fn erases_ghost_parameters() {
        let source = "pub fn below(value: u8) -> u8\n    ghost limit: { ℕ }\n    requires { value < limit }\n{\n    value\n}\n";
        assert_eq!(erased(source), "pub fn below(value: u8) -> u8\n{\n    value\n}\n");
    }

    #[test]
    fn erases_trait_ghost_members() {
        let source = "pub trait Hal {\n    ghost mem: { Self → ℕ → ℕ };\n\n    fn time(&mut self) -> u64\n        ensures { mem self.new ≡ mem self.old };\n}\n";
        assert_eq!(erased(source), "pub trait Hal {\n\n    fn time(&mut self) -> u64;\n}\n");
    }

    #[test]
    fn erases_models() {
        let source = "use core::marker::Model;\nstruct E {\n    n: u8,\n}\nimpl Model for E {\n    ghost Value = { ℕ };\n    ghost E = { λ n. n };\n}\nimpl<T> Model for W<T> {\n    ghost Value = { T };\n}\nimpl E {}\n";
        assert_eq!(erased(source), "struct E {\n    n: u8,\n}\nimpl E {}\n");
    }

    #[test]
    fn erases_derived_drop() {
        assert_eq!(erased("#[derive(Drop)]\nstruct A;\n"), "struct A;\n");
        assert_eq!(erased("#[derive(Clone, Drop)]\nstruct B;\n"), "#[derive(Clone)]\nstruct B;\n");
        assert_eq!(erased("#[derive(Drop, Clone)]\nstruct C;\n"), "#[derive(Clone)]\nstruct C;\n");
    }

    mod seen {
        include!("seen.rs");

        #[test]
        fn evaluates_its_argument_and_keeps_nothing() {
            let calls = core::cell::Cell::new(0);
            let made = || {
                calls.set(calls.get() + 1);
                String::from("x")
            };
            let mut owned = String::from("y");
            let first = (Seen::of(&made()), Seen::of(&owned));
            owned.push('z');
            assert_eq!((calls.get(), owned.as_str()), (1, "yz"));
            let _again = first.0.clone();
            assert!(std::panic::catch_unwind(|| Seen::of(&[1, 2][std::hint::black_box(2)])).is_err());
            assert_eq!((size_of::<Seen<String>>(), align_of::<Seen<u64>>(), size_of::<Option<(Seen<u64>, Seen<String>)>>()), (0, 1, 1));
            assert!(!std::mem::needs_drop::<Seen<String>>());
            fn shared<T: Send + Sync>(_: T) {}
            shared(Seen::of(&(&raw const owned)));
        }
    }

    /// The errors of rustc when it compiles the erased file as a library.
    fn errors(name: &str, source: &str) -> Vec<String> {
        let file = std::env::temp_dir().join(format!("rt2rs-{}-{name}.rs", std::process::id()));
        std::fs::write(&file, erased(source)).unwrap();
        let result = std::process::Command::new("rustc").args(["--edition", "2024", "--crate-type", "lib", "--emit", "metadata", "-D", "warnings", "-o"])
            .args([&file.with_extension("rmeta"), &file]).output().unwrap();
        let _ = (std::fs::remove_file(&file), std::fs::remove_file(file.with_extension("rmeta")));
        let said = String::from_utf8(result.stderr).unwrap();
        let errors: Vec<String> = said.lines().filter(|l| l.starts_with("error") && !l.starts_with("error: aborting")).map(String::from).collect();
        assert_eq!(result.status.success(), errors.is_empty(), "{name}: {said}");
        errors
    }

    #[test]
    fn replaces_the_import_of_seen() {
        let source = "#![dialect(Rust)]\n\nuse ::core::cell::Seen;\nuse a::B;\nfn f(x: u8) -> Seen<u8> { Seen::of(&g(x)) }\n";
        assert_eq!(erased(source), format!("\n{}\nuse a::B;\nfn f(x: u8) -> Seen<u8> {{ Seen::of(&g(x)) }}\n", SEEN.trim_end()));
        assert!(erased("#![allow(unused)] use ::core::cell::Seen;").starts_with("#![allow(unused)] /// Stands"));
        let tokens = lex(source).unwrap();
        let words = |t: Vec<Token>| t.into_iter().map(|t| (t.kind, t.text)).collect::<Vec<_>>();
        assert_eq!(without_annotations(&tokens, &annotations(&tokens).unwrap()), words(lex(&erased(source)).unwrap()));
        assert_eq!(errors("used", "use ::core::cell::Seen;\npub struct S { a: Seen<u64>, b: Option<Seen<S>> }\npub fn f(s: &S) -> S { S { a: Seen::of(&1), b: Some(Seen::of(s)) } }\npub fn g(s: &S) -> bool { let _ = s.a.clone(); s.b.is_some() }"), [""; 0]);
        assert_eq!(errors("unused", "use ::core::cell::Seen;\npub struct S(#[allow(dead_code)] Option<Seen<u8>>);"), [""; 0]);
        assert_eq!(errors("places", "pub mod a {\n use ::core::cell::Seen;\n pub struct A(#[allow(dead_code)] Seen<u8>);\n}\npub fn f() {\n use ::core::cell::Seen;\n let _ = Seen::of(&1);\n}\nuse ::core::cell::Seen;\npub struct B(#[allow(dead_code)] Seen<u8>);"), [""; 0]);
    }

    #[test]
    fn keeps_other_types_named_seen() {
        for (name, source) in [
            ("own", "pub struct Seen<T>(pub T);\npub fn f(x: u8) -> Seen<u8> { Seen(x) }"),
            ("local", "pub mod core { pub mod cell { pub struct Seen; } }\npub use self::core::cell::Seen;"),
            ("shadow", "pub mod core { pub mod cell { pub struct Seen; } }\npub mod a { use super::core;\n use core::cell::Seen;\n pub fn f() -> Seen { Seen } }"),
            ("other", "pub mod a { pub struct Seen; }\npub use a::Seen;\npub use ::core::cell::Cell;"),
            ("text", "// use ::core::cell::Seen;\npub const S: &str = \"use ::core::cell::Seen;\";"),
        ] {
            assert_eq!(erased(source), source);
            assert_eq!(errors(name, source), [""; 0], "{name}");
        }
    }

    #[test]
    fn refuses_other_imports_of_seen() {
        for source in ["use ::core::cell::Seen as S;", "use ::core::cell::{Cell, Seen};", "use ::core::cell::Seen::X;", "use ::core::{cell::Seen};",
                       "use ::core::cell::*;", "pub use ::core::cell::Seen;", "pub(crate) use ::core::cell::Seen;", "pub(in a::b) use ::core::cell::Seen;",
                       "#[cfg(a)] use ::core::cell::Seen;", "#[cfg(a)] #[allow(b)] use ::core::cell::Seen;", "#![a] #[derive(b)] use ::core::cell::Seen;",
                       "#[cfg(a)] use ::core::cell::Seen as S;", "use ::core::cell::Seen", "use ::core::cell::Seen use a;", "use ::core::cell Seen;"] {
            assert!(annotations(&lex(source).unwrap()).is_err(), "{source}");
        }
        for (name, error, source) in [
            ("path", "error[E0425]", "pub struct S(pub ::core::cell::Seen<u8>);"),
            ("relative", "error[E0432]", "use core::cell::Seen;\npub struct S(Seen<u8>);"),
            ("moved", "error[E0382]", "use ::core::cell::Seen;\npub fn f() { let a = Seen::of(&1); let _b = a; let _c = a; }"),
            ("variance", "error: lifetime may not live long enough", "use ::core::cell::Seen;\nstruct S<'a>(Seen<&'a u8>);\npub fn f<'a>() { fn g<'a>(s: S<'static>) -> S<'a> { s } let _: fn(S<'static>) -> S<'a> = g; }"),
            ("mixed", "error[E0308]", "mod a { use ::core::cell::Seen;\n pub struct A(Seen<u8>);\n impl A { pub fn set(&mut self, s: Seen<u8>) { self.0 = s; } } }\nuse ::core::cell::Seen;\npub fn f(a: &mut a::A) { a.set(Seen::of(&1)); }"),
        ] {
            let found = errors(name, source);
            assert!(found.len() == 1 && found[0].starts_with(error), "{name}: {found:?}");
        }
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
