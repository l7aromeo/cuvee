//! A `Set-Cookie` `Expires` date, read with RFC 6265's cookie-date
//! algorithm (section 5.1.1), which takes every form servers send:
//! `Thu, 01 Jan 1970 00:00:00 GMT`, `Thursday, 01-Jan-70 00:00:00 GMT` and
//! the like.

/// Month names as the algorithm matches them: a token's first three
/// letters, in any case.
const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
/// Two-digit years below this are 20xx, the rest 19xx.
const CENTURY_PIVOT: u32 = 70;
/// The earliest year the algorithm accepts.
const MIN_YEAR: u32 = 1601;
const SECONDS_PER_DAY: i64 = 86_400;

/// Seconds since the Unix epoch of a cookie date, or `None` when the text
/// is not one, which leaves the attribute ignored.
pub(super) fn cookie_date(text: &str) -> Option<i64> {
    let mut time = None;
    let mut day = None;
    let mut month = None;
    let mut year = None;
    for token in text.split(is_delimiter).filter(|t| !t.is_empty()) {
        if time.is_none()
            && let Some(found) = hms(token)
        {
            time = Some(found);
        } else if day.is_none()
            && let Some(found) = digits(token, 1, 2)
        {
            day = Some(found);
        } else if month.is_none()
            && let Some(found) = month_of(token)
        {
            month = Some(found);
        } else if year.is_none()
            && let Some(found) = digits(token, 2, 4)
        {
            year = Some(found);
        }
    }
    let (hour, minute, second) = time?;
    let (day, month, mut year) = (day?, month?, year?);
    if year < CENTURY_PIVOT {
        year += 2000;
    } else if year < 100 {
        year += 1900;
    }
    let valid = year >= MIN_YEAR
        && (1..=days_in_month(year, month)).contains(&day)
        && hour <= 23
        && minute <= 59
        && second <= 59;
    valid.then(|| {
        days_from_civil(i64::from(year), month, day) * SECONDS_PER_DAY
            + i64::from(hour * 3600 + minute * 60 + second)
    })
}

/// RFC 6265's `delimiter`: tab, space to `/`, `;` to `@`, `[` to `` ` ``,
/// `{` to `~`.
fn is_delimiter(c: char) -> bool {
    matches!(c, '\t' | ' '..='/' | ';'..='@' | '['..='`' | '{'..='~')
}

/// `min` to `max` digits at the start of `token`, followed by nothing or by
/// a non-digit and anything.
fn digits(token: &str, min: usize, max: usize) -> Option<u32> {
    let count = token.bytes().take_while(u8::is_ascii_digit).count();
    (min..=max)
        .contains(&count)
        .then(|| token[..count].parse().ok())
        .flatten()
}

/// `h:m:s`, each one or two digits, followed by nothing or by a non-digit
/// and anything.
fn hms(token: &str) -> Option<(u32, u32, u32)> {
    let mut fields = token.splitn(3, ':');
    let hour = fields.next()?;
    let minute = fields.next()?;
    let rest = fields.next()?;
    let whole = |field: &str| {
        (field.len() == field.bytes().take_while(u8::is_ascii_digit).count())
            .then(|| digits(field, 1, 2))
            .flatten()
    };
    Some((whole(hour)?, whole(minute)?, digits(rest, 1, 2)?))
}

/// The month a token starts with, 1 to 12.
fn month_of(token: &str) -> Option<u32> {
    let start = token.get(..3)?.to_ascii_lowercase();
    let index = MONTHS.iter().position(|name| *name == start)?;
    u32::try_from(index + 1).ok()
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days from 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's
/// `days_from_civil`).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let shifted_month = i64::from((month + 9) % 12);
    let day_of_year = (153 * shifted_month + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}
