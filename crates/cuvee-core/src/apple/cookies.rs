//! The Apple session cookies the app hands in for one call. The engine
//! sends them, adds what Apple sets along the way, and keeps nothing after
//! the call. A value never appears in a message or in `Debug`.

use std::fmt;

use super::AppleError;

/// Part of the name of Apple's device-trust cookie (`DES…`), whose value
/// Apple accepts in a raw `Cookie` header only inside double quotes. The
/// scripts quote every cookie whose name contains it, as spaceship does.
const QUOTED_NAME_PART: &str = "DES";

/// The `Set-Cookie` attribute that, at zero or below, deletes the cookie.
const MAX_AGE: &str = "max-age";

/// Cookies to send to Apple, by name, in the order they were handed in.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AppleCookies {
    pairs: Vec<(String, String)>,
}

impl AppleCookies {
    /// Cookies as the sign-in left them. Each must be sendable as it is: a
    /// name made of token characters, and a value of cookie characters,
    /// bare or in double quotes. A name handed in twice is refused, since
    /// which one Apple expects cannot be told.
    pub fn new<N, V>(pairs: impl IntoIterator<Item = (N, V)>) -> Result<AppleCookies, AppleError>
    where
        N: Into<String>,
        V: Into<String>,
    {
        let mut cookies = AppleCookies::default();
        for (name, value) in pairs {
            let (name, value) = (name.into(), value.into());
            if !is_sendable(&name, &value) {
                return Err(AppleError::InvalidCookie { name });
            }
            if cookies.value(&name).is_some() {
                return Err(AppleError::DuplicateCookie { name });
            }
            cookies.pairs.push((name, value));
        }
        Ok(cookies)
    }

    /// The names held, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.pairs.iter().map(|(name, _)| name.as_str())
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(held, _)| held == name)
            .map(|(_, value)| value.as_str())
    }

    /// The `Cookie` header: `name=value` pairs joined by `; `, a `DES…`
    /// value in double quotes. `None` when there are no cookies.
    pub(crate) fn header(&self) -> Option<String> {
        if self.pairs.is_empty() {
            return None;
        }
        let pairs: Vec<String> = self
            .pairs
            .iter()
            .map(|(name, value)| {
                if name.contains(QUOTED_NAME_PART) && !is_quoted(value) {
                    format!("{name}=\"{value}\"")
                } else {
                    format!("{name}={value}")
                }
            })
            .collect();
        Some(pairs.join("; "))
    }

    /// Takes in one `Set-Cookie` header, as curl's cookie engine does for
    /// the scripts: a new name is added, a known one replaced, and one with
    /// `Max-Age` at zero or below removed. `Err` when the header cannot be
    /// read as a cookie.
    pub(crate) fn absorb(&mut self, set_cookie: &str) -> Result<(), ()> {
        let mut parts = set_cookie.split(';');
        let first = parts.next().ok_or(())?;
        let (name, value) = first.split_once('=').ok_or(())?;
        let (name, value) = (name.trim(), value.trim());
        if !is_sendable(name, value) {
            return Err(());
        }
        let expired = parts.any(|attribute| {
            attribute
                .split_once('=')
                .filter(|(key, _)| key.trim().eq_ignore_ascii_case(MAX_AGE))
                .and_then(|(_, age)| age.trim().parse::<i64>().ok())
                .is_some_and(|age| age <= 0)
        });
        self.pairs.retain(|(held, _)| held != name);
        if !expired {
            self.pairs.push((name.to_owned(), value.to_owned()));
        }
        Ok(())
    }
}

/// Names only: a value is never printed.
impl fmt::Debug for AppleCookies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("AppleCookies")
            .field(&self.names().collect::<Vec<_>>())
            .finish()
    }
}

/// A name of RFC 6265 token characters and a value of cookie characters,
/// bare or wrapped in one pair of double quotes.
fn is_sendable(name: &str, value: &str) -> bool {
    let bare = if is_quoted(value) {
        &value[1..value.len() - 1]
    } else {
        value
    };
    !name.is_empty() && name.bytes().all(is_token) && bare.bytes().all(is_cookie_octet)
}

fn is_quoted(value: &str) -> bool {
    value.len() >= 2 && value.starts_with('"') && value.ends_with('"')
}

/// RFC 7230 `tchar`.
fn is_token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// RFC 6265 `cookie-octet`: visible ASCII but `"`, `,`, `;` and `\`.
fn is_cookie_octet(b: u8) -> bool {
    b.is_ascii_graphic() && !b"\",;\\".contains(&b)
}

#[cfg(test)]
mod tests;
