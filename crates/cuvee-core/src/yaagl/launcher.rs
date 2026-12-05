//! What Yaagl's launcher runs games with, read from its own bundle.
//!
//! The launcher keeps a list of Wine builds in its script, each an object
//! literal starting with its id, and runs the build whose id the data
//! folder stores as its Wine tag. The build's `renderBackend` attribute
//! decides whether DXMT's settings are passed to games at all.

use crate::fsx::fs;
use std::path::PathBuf;

use crate::bottle::Backend;

/// The launcher's bundled web app, inside its app bundle: a Neutralino
/// resource archive whose files, the minified script among them, are
/// stored uncompressed.
pub(crate) const RESOURCES: &str = "Contents/Resources/resources.neu";
/// How the script starts one Wine build's entry.
const ENTRY_START: &[u8] = b"{id:\"";
/// The attribute naming a Wine build's render backend.
const BACKEND_KEY: &[u8] = b"renderBackend:\"";

/// The backend the launchers at `launchers` run the Wine build `wine_tag`
/// with. `None` unless every entry for that build, in every launcher found,
/// names one backend as a plain string, and all of them name the same.
pub(crate) fn render_backend(launchers: &[PathBuf], wine_tag: &str) -> Option<Backend> {
    let mut found: Option<String> = None;
    for app in launchers {
        let Ok(script) = fs::read(app.join(RESOURCES)) else {
            continue;
        };
        for name in backends_in(&script, wine_tag)? {
            match &found {
                Some(seen) if *seen != name => return None,
                _ => found = Some(name),
            }
        }
    }
    found.map(|name| Backend::from_name(&name))
}

/// The backend each entry for `wine_tag` names; `None` when one entry
/// names none, or more than one, as a plain string.
fn backends_in(script: &[u8], wine_tag: &str) -> Option<Vec<String>> {
    let mut needle = ENTRY_START.to_vec();
    needle.extend(wine_tag.as_bytes());
    needle.push(b'"');
    let mut names = Vec::new();
    for at in find_all(script, &needle) {
        let entry = object_at(&script[at..])?;
        let values: Vec<Option<&[u8]>> = find_all(entry, BACKEND_KEY)
            .map(|v| plain_string(&entry[v + BACKEND_KEY.len()..]))
            .collect();
        let [Some(value)] = values.as_slice() else {
            return None;
        };
        names.push(String::from_utf8_lossy(value).into_owned());
    }
    Some(names)
}

/// A string's text up to its closing quote, when it is a name alone and
/// the value ends there, not part of an expression such as `"dx"+"mt"`.
fn plain_string(rest: &[u8]) -> Option<&[u8]> {
    let end = rest.iter().position(|&b| b == b'"')?;
    let value = &rest[..end];
    let named = !value.is_empty()
        && value
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    let ends_value = matches!(rest.get(end + 1), Some(b',' | b'}'));
    (named && ends_value).then_some(value)
}

fn find_all<'a>(haystack: &'a [u8], needle: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    haystack
        .windows(needle.len())
        .enumerate()
        .filter(move |(_, w)| *w == needle)
        .map(|(at, _)| at)
}

/// The object literal starting at the first byte of `text`, up to its
/// matching brace, skipping braces inside strings; `None` when it does not
/// close.
fn object_at(text: &[u8]) -> Option<&[u8]> {
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    for (at, &b) in text.iter().enumerate() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
            continue;
        }
        match b {
            b'"' | b'\'' | b'`' => quote = Some(b),
            b'{' => depth += 1,
            b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(&text[..=at]);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests;
