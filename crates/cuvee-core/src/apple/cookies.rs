//! The Apple session cookies the app hands in for a call and keeps between
//! calls. The engine sends those not yet expired, takes in what Apple sets
//! along the way, renewals included, and hands them all back, so the app's
//! session lasts as long as a browser's would. A value never appears in a
//! message or in `Debug`.

use std::fmt;

use super::AppleError;

mod date;

/// Part of the name of Apple's device-trust cookie (`DES…`), whose value
/// Apple accepts in a raw `Cookie` header only inside double quotes. The
/// scripts quote every cookie whose name contains it, as spaceship does.
const QUOTED_NAME_PART: &str = "DES";

/// The `Set-Cookie` attribute giving a lifetime in seconds; at zero or
/// below it deletes the cookie.
const MAX_AGE: &str = "max-age";
/// The `Set-Cookie` attribute giving the time the cookie expires; in the
/// past it deletes the cookie. A `Max-Age` given too wins.
const EXPIRES: &str = "expires";
/// The `Set-Cookie` attribute naming the domain a cookie is for; without
/// it, the cookie is for the host that set it. The app keeps domain and
/// path to store a cookie; the engine sends every cookie to every hop.
const DOMAIN: &str = "domain";
/// The `Set-Cookie` attribute naming the path a cookie is for.
const PATH: &str = "path";
/// The path of a cookie set without one: every path, as Apple's session
/// cookies are.
const ROOT_PATH: &str = "/";

/// One cookie of Apple's session.
#[derive(Clone, PartialEq, Eq)]
pub struct AppleCookie {
    pub name: String,
    pub value: String,
    /// The host it is for, or the domain it is for with every host under
    /// it, without a leading dot.
    pub domain: String,
    pub path: String,
    /// When it expires, in seconds since the Unix epoch; `None` for a
    /// session cookie, which lasts until the app drops it.
    pub expires: Option<i64>,
}

/// Everything but the value, which is never printed.
impl fmt::Debug for AppleCookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleCookie")
            .field("name", &self.name)
            .field("domain", &self.domain)
            .field("path", &self.path)
            .field("expires", &self.expires)
            .finish_non_exhaustive()
    }
}

/// Cookies to send to Apple, by name, in the order they were handed in.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AppleCookies {
    cookies: Vec<AppleCookie>,
}

impl AppleCookies {
    /// Cookies as the app kept them. Each must be sendable as it is: a name
    /// made of token characters, and a value of cookie characters, bare or
    /// in double quotes. A name handed in twice is refused, since which one
    /// Apple expects cannot be told.
    pub fn new(cookies: impl IntoIterator<Item = AppleCookie>) -> Result<AppleCookies, AppleError> {
        let mut jar = AppleCookies::default();
        for cookie in cookies {
            if !is_sendable(&cookie.name, &cookie.value) {
                return Err(AppleError::InvalidCookie { name: cookie.name });
            }
            if jar.names().any(|held| held == cookie.name) {
                return Err(AppleError::DuplicateCookie { name: cookie.name });
            }
            jar.cookies.push(cookie);
        }
        Ok(jar)
    }

    /// The cookies held, in order, to keep for the next call.
    pub fn iter(&self) -> impl Iterator<Item = &AppleCookie> {
        self.cookies.iter()
    }

    /// The names held, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.cookies.iter().map(|cookie| cookie.name.as_str())
    }

    /// The `Cookie` header at `now` (seconds since the Unix epoch):
    /// `name=value` pairs of the cookies not expired before `now`, joined by
    /// `; `, a `DES…` value in double quotes. `None` when none is left.
    pub(crate) fn header(&self, now: i64) -> Option<String> {
        let pairs: Vec<String> = self
            .cookies
            .iter()
            .filter(|cookie| cookie.expires.is_none_or(|at| at >= now))
            .map(|AppleCookie { name, value, .. }| {
                if name.contains(QUOTED_NAME_PART) && !is_quoted(value) {
                    format!("{name}=\"{value}\"")
                } else {
                    format!("{name}={value}")
                }
            })
            .collect();
        (!pairs.is_empty()).then(|| pairs.join("; "))
    }

    /// Takes in one `Set-Cookie` header that `host` sent, as curl's cookie
    /// engine does for the scripts: a new name is added, a known one
    /// replaced with its new value, domain, path and expiry, and one that
    /// has expired by `now` (seconds since the Unix epoch) removed, as RFC
    /// 6265 reads `Max-Age` and `Expires`. A cookie for a domain `host` is
    /// not part of is ignored, as RFC 6265 has it. `Err` when the header
    /// cannot be read as a cookie.
    pub(crate) fn absorb(&mut self, set_cookie: &str, host: &str, now: i64) -> Result<(), ()> {
        let mut parts = set_cookie.split(';');
        let first = parts.next().ok_or(())?;
        let (name, value) = first.split_once('=').ok_or(())?;
        let (name, value) = (name.trim(), value.trim());
        if !is_sendable(name, value) {
            return Err(());
        }
        let mut max_age = None;
        let mut expires = None;
        let mut domain = None;
        let mut path = None;
        for attribute in parts {
            let Some((key, text)) = attribute.split_once('=') else {
                continue;
            };
            let (key, text) = (key.trim(), text.trim());
            if key.eq_ignore_ascii_case(MAX_AGE) {
                max_age = max_age_expiry(text, now).or(max_age);
            } else if key.eq_ignore_ascii_case(EXPIRES) {
                expires = date::cookie_date(text).or(expires);
            } else if key.eq_ignore_ascii_case(DOMAIN) {
                let text = text.strip_prefix('.').unwrap_or(text);
                domain = (!text.is_empty()).then(|| text.to_ascii_lowercase());
            } else if key.eq_ignore_ascii_case(PATH) {
                path = text.starts_with('/').then(|| text.to_owned());
            }
        }
        let host = host.to_ascii_lowercase();
        let domain = domain.unwrap_or_else(|| host.clone());
        let under = host
            .strip_suffix(domain.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
        if !under {
            return Ok(());
        }
        let expires = max_age.or(expires);
        self.cookies.retain(|held| held.name != name);
        if expires.is_none_or(|at| at >= now) {
            self.cookies.push(AppleCookie {
                name: name.to_owned(),
                value: value.to_owned(),
                domain,
                path: path.unwrap_or_else(|| ROOT_PATH.to_owned()),
                expires,
            });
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

/// When a cookie with this `Max-Age` expires, given `now`. RFC 6265 reads
/// an optional `-` then digits: zero or below expires it at once (the
/// earliest time there is), a lifetime too long to count lasts as long as
/// any; anything else leaves the attribute ignored (`None`).
fn max_age_expiry(text: &str, now: i64) -> Option<i64> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seconds: i64 = digits.parse().unwrap_or(i64::MAX);
    Some(if text.starts_with('-') || seconds == 0 {
        i64::MIN
    } else {
        now.saturating_add(seconds)
    })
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

/// Session cookies for apple.com from pairs, for tests.
#[cfg(test)]
pub(crate) fn session<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<AppleCookie> {
    pairs
        .into_iter()
        .map(|(name, value)| AppleCookie {
            name: name.into(),
            value: value.into(),
            domain: "apple.com".into(),
            path: ROOT_PATH.into(),
            expires: None,
        })
        .collect()
}

#[cfg(test)]
mod tests;
