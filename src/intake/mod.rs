//! Issue intake abstractions and implementations.

pub mod fixture;
pub mod github;

use crate::error::IntakeError;
use crate::model::Issue;

/// Parameters controlling an intake fetch operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FetchRequest {
    /// Only include issues updated at or after this RFC3339 timestamp.
    pub since: Option<String>,
    /// Optional ETag sent as `If-None-Match` on conditional requests.
    pub etag: Option<String>,
    /// Optional cap on the number of issues returned.
    pub max_issues: Option<usize>,
}

/// Output of an intake fetch operation, including incremental metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchResult {
    /// Fetched issues. Empty when `not_modified` is true.
    pub issues: Vec<Issue>,
    /// Latest `updated_at` cursor observed (or the prior `since` cursor when unchanged).
    pub cursor: Option<String>,
    /// ETag returned by the source when available.
    pub etag: Option<String>,
    /// True when a conditional request returned HTTP 304 Not Modified.
    pub not_modified: bool,
}

/// Read-only source of normalized issues.
pub trait IssueSource {
    /// Fetch issues according to `request`.
    fn fetch(&self, request: &FetchRequest) -> Result<FetchResult, IntakeError>;
}

/// Parsed RFC3339 instant normalized to UTC seconds and nanoseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Rfc3339Timestamp {
    unix_secs: i64,
    nanos: u32,
}

impl Rfc3339Timestamp {
    /// UTC seconds since the Unix epoch (negative for instants before 1970).
    pub(crate) fn unix_secs(&self) -> i64 {
        self.unix_secs
    }
}

/// Parse and validate an RFC3339 timestamp string into a UTC instant.
pub(crate) fn parse_rfc3339(value: &str) -> Result<Rfc3339Timestamp, &'static str> {
    let bytes = value.as_bytes();
    if bytes.len() < 20 {
        return Err("expected format like YYYY-MM-DDTHH:MM:SSZ");
    }

    let year = parse_digits(&bytes[0..4])? as i64;
    expect_byte(bytes, 4, b'-', "expected '-' after year")?;
    let month = parse_digits(&bytes[5..7])?;
    expect_byte(bytes, 7, b'-', "expected '-' after month")?;
    let day = parse_digits(&bytes[8..10])?;

    if !matches!(bytes[10], b'T' | b't') {
        return Err("expected 'T' separator between date and time");
    }

    let hour = parse_digits(&bytes[11..13])?;
    expect_byte(bytes, 13, b':', "expected ':' after hour")?;
    let minute = parse_digits(&bytes[14..16])?;
    expect_byte(bytes, 16, b':', "expected ':' after minute")?;
    let second = parse_digits(&bytes[17..19])?;

    if !(1..=12).contains(&month) {
        return Err("month must be between 01 and 12");
    }
    let max_day = days_in_month(year, month);
    if day < 1 || day > max_day {
        return Err("day is out of range for month");
    }
    if hour > 23 {
        return Err("hour must be between 00 and 23");
    }
    if minute > 59 {
        return Err("minute must be between 00 and 59");
    }
    if second > 59 {
        return Err("second must be between 00 and 59");
    }

    let mut idx = 19;
    let mut nanos = 0u32;
    if idx < bytes.len() && bytes[idx] == b'.' {
        idx += 1;
        let frac_start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
        if idx == frac_start {
            return Err("fractional seconds must include at least one digit");
        }
        let mut scale = 100_000_000u32;
        for &digit in &bytes[frac_start..idx] {
            if scale > 0 {
                nanos += u32::from(digit - b'0') * scale;
                scale /= 10;
            }
        }
    }

    let offset_secs = match bytes.get(idx) {
        Some(b'Z') | Some(b'z') => {
            if idx + 1 != bytes.len() {
                return Err("unexpected trailing characters after 'Z'");
            }
            0i64
        }
        Some(b'+') | Some(b'-') => {
            let sign = if bytes[idx] == b'+' { 1i64 } else { -1i64 };
            if bytes.len() != idx + 6 {
                return Err("timezone offset must be formatted as +HH:MM or -HH:MM");
            }
            let off_hour = parse_digits(&bytes[idx + 1..idx + 3])? as i64;
            expect_byte(bytes, idx + 3, b':', "expected ':' in timezone offset")?;
            let off_min = parse_digits(&bytes[idx + 4..idx + 6])? as i64;
            if off_hour > 23 || off_min > 59 {
                return Err("timezone offset is out of range");
            }
            sign * (off_hour * 3600 + off_min * 60)
        }
        _ => return Err("missing timezone suffix ('Z' or +HH:MM/-HH:MM)"),
    };

    let days = days_from_civil(year, month, day);
    let local_secs =
        days * 86_400 + i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second);
    Ok(Rfc3339Timestamp {
        unix_secs: local_secs - offset_secs,
        nanos,
    })
}

/// Select the latest `updated_at` string across issues, falling back to `prior`.
pub(crate) fn latest_updated_at(issues: &[Issue], prior: Option<&str>) -> Option<String> {
    let mut best: Option<(Option<Rfc3339Timestamp>, &str)> = None;

    for issue in issues {
        let candidate_ts = parse_rfc3339(&issue.updated_at).ok();
        let replace = match best {
            None => true,
            Some((best_ts, best_str)) => match (candidate_ts, best_ts) {
                (Some(c), Some(b)) => c > b,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => issue.updated_at.as_str() > best_str,
            },
        };
        if replace {
            best = Some((candidate_ts, issue.updated_at.as_str()));
        }
    }

    best.map(|(_, s)| s.to_string())
        .or_else(|| prior.map(str::to_string))
}

fn parse_digits(slice: &[u8]) -> Result<u32, &'static str> {
    let mut acc = 0u32;
    for &b in slice {
        if !b.is_ascii_digit() {
            return Err("expected ASCII digit in timestamp");
        }
        acc = acc * 10 + u32::from(b - b'0');
    }
    Ok(acc)
}

fn expect_byte(
    bytes: &[u8],
    index: usize,
    expected: u8,
    err: &'static str,
) -> Result<(), &'static str> {
    if bytes.get(index) == Some(&expected) {
        Ok(())
    } else {
        Err(err)
    }
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
