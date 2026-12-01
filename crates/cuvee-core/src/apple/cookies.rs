//! The Apple session cookies the app hands in for one call. The engine
//! sends them, adds what Apple sets along the way, and keeps nothing after
//! the call. A value never appears in a message or in `Debug`.

use std::fmt;

use super::AppleError;

mod date;

/// Part of the name of Apple's device-trust cookie (`DES…`), whose value
/// Apple accepts in a raw `Cookie` header only inside double quotes. The
/// scripts quote every cookie whose name contains it, as spaceship does.
const QUOTED_NAME_PART: &str = "DES";

/// The `Set-Cookie` attribute that, at zero or below, deletes the cookie.
const MAX_AGE: &str = "max-age";
/// The `Set-Cookie` attribute that, in the past, deletes the cookie, unless
/// a `Max-Age` is given too, which wins.
const EXPIRES: &str = "expires";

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
    /// the scripts: a new name is added, a known one replaced, and one that
    /// has expired by `now` (seconds since the Unix epoch) removed, as RFC
    /// 6265 reads `Max-Age` and `Expires`. `Err` when the header cannot be
    /// read as a cookie.
    pub(crate) fn absorb(&mut self, set_cookie: &str, now: i64) -> Result<(), ()> {
        let mut parts = set_cookie.split(';');
        let first = parts.next().ok_or(())?;
        let (name, value) = first.split_once('=').ok_or(())?;
        let (name, value) = (name.trim(), value.trim());
        if !is_sendable(name, value) {
            return Err(());
        }
        let mut max_age = None;
        let mut expires = None;
        for attribute in parts {
            let Some((key, text)) = attribute.split_once('=') else {
                continue;
            };
            let (key, text) = (key.trim(), text.trim());
            if key.eq_ignore_ascii_case(MAX_AGE) {
                max_age = max_age_deletes(text).or(max_age);
            } else if key.eq_ignore_ascii_case(EXPIRES) {
                expires = date::cookie_date(text).or(expires);
            }
        }
        let expired = match max_age {
            Some(deletes) => deletes,
            None => expires.is_some_and(|at| at < now),
        };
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

/// Whether a `Max-Age` value deletes the cookie. RFC 6265 reads an
/// optional `-` then digits, deleting at zero or below; anything else
/// leaves the attribute ignored (`None`).
fn max_age_deletes(text: &str) -> Option<bool> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let valid = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    valid.then(|| text.starts_with('-') || digits.bytes().all(|b| b == b'0'))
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
