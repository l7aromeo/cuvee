//! Wine's registry files (`user.reg`, `system.reg`) as text, edited in
//! place: a key is a `[name] time` line followed by its lines up to a blank
//! line or the next key; a value is a `"name"=data` line, continued on the
//! next line while it ends in `\`. Every byte outside what an edit touches
//! is kept, so the file reads back as Wine wrote it.

use crate::fsx::fs;
use std::ops::Range;
use std::path::Path;

use crate::fsx;

/// Opens a key line.
const KEY_START: u8 = b'[';
/// Ends a value line that continues on the next one.
const CONTINUED: u8 = b'\\';
/// A line of hex data is wrapped, with `\` after this column, before a
/// pair that would pass it, as Wine writes it (measured) and the scripts
/// copy.
const WRAP_COLUMNS: usize = 77;
/// Indent of a continuation line, as Wine writes it.
const CONTINUATION_INDENT: &str = "  ";

/// A registry file as lines, without their `\n`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RegFile {
    lines: Vec<Vec<u8>>,
}

/// Where a key is: its `[name]` line and the lines after it that are its
/// own, up to the blank line or next key that ends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Key {
    header: usize,
    /// The line after the header, where the key's own lines start.
    body: usize,
    end: usize,
}

impl RegFile {
    /// The file at `path`, or `None` when there is none.
    pub(crate) fn read(path: &Path) -> Result<Option<RegFile>, String> {
        match fs::read(path) {
            Ok(bytes) => Ok(Some(RegFile::parse(&bytes))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{} could not be read: {e}", path.display())),
        }
    }

    pub(crate) fn parse(bytes: &[u8]) -> RegFile {
        RegFile {
            lines: bytes.split(|&b| b == b'\n').map(<[u8]>::to_vec).collect(),
        }
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        self.lines.join(&b'\n')
    }

    /// Writes the file to `path` in one rename.
    pub(crate) fn write(&self, path: &Path) -> Result<(), String> {
        fsx::write_atomically(path, &self.bytes(), None).map_err(|e| e.to_string())
    }

    /// Every key named `name` (as written in a path, single backslashes),
    /// compared without regard to ASCII case as the registry does.
    pub(crate) fn keys(&self, name: &str) -> Vec<Key> {
        let wanted = escape_key(name);
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, line)| {
                key_name(line).is_some_and(|n| n.eq_ignore_ascii_case(wanted.as_bytes()))
            })
            .map(|(header, _)| {
                let body = header + 1;
                Key {
                    header,
                    body,
                    end: self.key_end(body),
                }
            })
            .collect()
    }

    /// The first key named `name`.
    pub(crate) fn key(&self, name: &str) -> Option<Key> {
        self.keys(name).into_iter().next()
    }

    /// Where the key whose lines start at `start` ends.
    fn key_end(&self, start: usize) -> usize {
        self.lines[start..]
            .iter()
            .position(|line| line.is_empty() || line.first() == Some(&KEY_START))
            .map_or(self.lines.len(), |i| start + i)
    }

    /// The lines of `key`'s value `name`, the first with its `"name"=` and
    /// any continuation lines after it; `None` when the key has no such
    /// value. Names compare without regard to ASCII case.
    pub(crate) fn value(&self, key: &Key, name: &str) -> Option<Range<usize>> {
        let prefix = format!("\"{}\"=", escape_value(name));
        // Continuation lines of the value just passed, which are never
        // values themselves.
        let mut continuation = 0;
        for index in key.body..key.end {
            if continuation > 0 {
                continuation -= 1;
                continue;
            }
            let span = self.value_span(index, key.end);
            let named = self.lines[index]
                .get(..prefix.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(prefix.as_bytes()));
            if named {
                return Some(span);
            }
            continuation = span.len() - 1;
        }
        None
    }

    /// The line at `start` and the continuation lines after it, within
    /// `end`.
    fn value_span(&self, start: usize, end: usize) -> Range<usize> {
        let continued = self.lines[start..end]
            .iter()
            .take_while(|line| line.last() == Some(&CONTINUED))
            .count();
        start..end.min(start + continued + 1)
    }

    /// The text of the lines in `span`, one per line.
    pub(crate) fn lines(&self, span: Range<usize>) -> &[Vec<u8>] {
        &self.lines[span]
    }

    /// Bytes of a `hex:` value spanning `span`; `None` when it is not one.
    pub(crate) fn hex_value(&self, span: Range<usize>) -> Option<Vec<u8>> {
        let mut text = Vec::new();
        for line in &self.lines[span] {
            let line = line.strip_suffix(&[CONTINUED]).unwrap_or(line);
            text.extend(line.iter().filter(|b| !b.is_ascii_whitespace()));
        }
        let at = text.windows(5).position(|w| w == b"=hex:")?;
        let data = &text[at + 5..];
        if data.is_empty() {
            return Some(Vec::new());
        }
        data.split(|&b| b == b',')
            .map(|pair| {
                let pair = std::str::from_utf8(pair).ok()?;
                (pair.len() == 2).then(|| u8::from_str_radix(pair, 16).ok())?
            })
            .collect()
    }

    /// Adds `line` as the last line of `key`.
    pub(crate) fn add_line(&mut self, key: &Key, line: Vec<u8>) {
        self.lines.insert(key.end, line);
    }

    /// Removes the lines in `span`.
    pub(crate) fn remove(&mut self, span: Range<usize>) {
        self.lines.drain(span);
    }

    /// Adds a key `name` with `lines` at the end of the file, after a blank
    /// line, as `regedit` and the scripts add one; Wine sorts keys when it
    /// next saves the file.
    pub(crate) fn append_key(&mut self, name: &str, lines: &[String]) {
        if self.lines.last().is_some_and(|line| line.is_empty()) {
            self.lines.pop();
        }
        self.lines.push(Vec::new());
        self.lines
            .push(format!("[{}] 0", escape_key(name)).into_bytes());
        self.lines
            .extend(lines.iter().map(|line| line.as_bytes().to_vec()));
        self.lines.push(Vec::new());
    }

    /// Removes `key` and the blank line before it.
    pub(crate) fn remove_key(&mut self, key: &Key) {
        let start = if key.header > 0 && self.lines[key.header - 1].is_empty() {
            key.header - 1
        } else {
            key.header
        };
        self.lines.drain(start..key.end);
    }

    #[cfg(test)]
    pub(crate) fn key_lines(&self, key: &Key) -> &[Vec<u8>] {
        &self.lines[key.body..key.end]
    }
}

/// The name in a `[name] time` line, still escaped.
fn key_name(line: &[u8]) -> Option<&[u8]> {
    let rest = line.strip_prefix(&[KEY_START])?;
    let mut escaped = false;
    for (index, &byte) in rest.iter().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b']' => return Some(&rest[..index]),
            _ => {}
        }
    }
    None
}

/// A key name as Wine writes it: `\`, `[` and `]` behind a backslash.
fn escape_key(name: &str) -> String {
    escape(name, &['\\', '[', ']'])
}

/// A value name as Wine writes it: `\` and `"` behind a backslash.
fn escape_value(name: &str) -> String {
    escape(name, &['\\', '"'])
}

fn escape(name: &str, special: &[char]) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if special.contains(&c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `"name"=hex:` and `bytes` as comma-separated hex, wrapped with `\` at
/// [`WRAP_COLUMNS`] as Wine writes it.
pub(crate) fn hex_lines(name: &str, bytes: &[u8]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = format!("\"{}\"=hex:", escape_value(name));
    for (index, byte) in bytes.iter().enumerate() {
        let last = index + 1 == bytes.len();
        let part = if last {
            format!("{byte:02x}")
        } else {
            format!("{byte:02x},")
        };
        if current.len() + part.len() > WRAP_COLUMNS && !last {
            current.push(CONTINUED as char);
            lines.push(std::mem::replace(
                &mut current,
                format!("{CONTINUATION_INDENT}{part}"),
            ));
        } else {
            current.push_str(&part);
        }
    }
    lines.push(current);
    lines
}

#[cfg(test)]
mod tests;
