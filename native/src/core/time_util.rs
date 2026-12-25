use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_epoch() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

pub fn round_n(value: f64, digits: i32) -> f64 {
    let scale = 10_f64.powi(digits);
    (value * scale).round() / scale
}

/// Seconds from the start for events in [start, end), at the precision of saved cut marks.
pub(crate) fn event_time(at: f64, start: f64, end: f64) -> Option<f64> {
    let at = round_n(at, 6);
    let start = round_n(start, 6);
    (start..round_n(end, 6)).contains(&at).then(|| round_n(at - start, 6))
}

pub fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

pub fn valid_date(year: i32, month: u32, day: u32) -> bool {
    (1..=9999).contains(&year) && (1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month)
}

pub fn valid_iso_date(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let Ok(y) = s[0..4].parse::<i32>() else { return false };
    let Ok(m) = s[5..7].parse::<u32>() else { return false };
    let Ok(d) = s[8..10].parse::<u32>() else { return false };
    valid_date(y, m, d)
}

/// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Howard Hinnant's days-to-civil algorithm (inverse of `days_from_civil`).
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + i64::from(m <= 2)) as i32;
    (year, m as u32, d as u32)
}

pub fn utc_ymdhms_to_epoch(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> Option<f64> {
    if !valid_date(year, month, day) || hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some((days * 86_400 + i64::from(hour * 3600 + min * 60 + sec)) as f64)
}

pub fn epoch_to_utc_ymdhms(secs: i64) -> (i32, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400) as u32;
    let (y, m, d) = civil_from_days(days);
    (y, m, d, rem / 3600, (rem % 3600) / 60, rem % 60)
}

#[cfg(unix)]
pub fn local_ymdhms_to_epoch(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> Option<f64> {
    if !valid_date(year, month, day) || hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = year - 1900;
    tm.tm_mon = month as i32 - 1;
    tm.tm_mday = day as i32;
    tm.tm_hour = hour as i32;
    tm.tm_min = min as i32;
    tm.tm_sec = sec as i32;
    tm.tm_isdst = -1;
    let ts = unsafe { libc::mktime(&mut tm) };
    if ts == -1 {
        let mut check: libc::tm = unsafe { std::mem::zeroed() };
        let res = unsafe { libc::localtime_r(&ts, &mut check) };
        if res.is_null()
            || check.tm_year != year - 1900
            || check.tm_mon != month as i32 - 1
            || check.tm_mday != day as i32
            || check.tm_hour != hour as i32
            || check.tm_min != min as i32
            || check.tm_sec != sec as i32
        {
            return None;
        }
    }
    Some(ts as f64)
}

#[cfg(not(unix))]
pub fn local_ymdhms_to_epoch(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> Option<f64> {
    utc_ymdhms_to_epoch(year, month, day, hour, min, sec)
}

#[cfg(unix)]
pub fn epoch_to_local_ymdhms(secs: i64) -> (i32, u32, u32, u32, u32, u32) {
    let t = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let res = unsafe { libc::localtime_r(&t, &mut tm) };
    if res.is_null() {
        return epoch_to_utc_ymdhms(secs);
    }
    (
        tm.tm_year + 1900,
        (tm.tm_mon + 1) as u32,
        tm.tm_mday as u32,
        tm.tm_hour as u32,
        tm.tm_min as u32,
        tm.tm_sec as u32,
    )
}

#[cfg(not(unix))]
pub fn epoch_to_local_ymdhms(secs: i64) -> (i32, u32, u32, u32, u32, u32) {
    epoch_to_utc_ymdhms(secs)
}

pub fn local_year(epoch: f64) -> i32 {
    epoch_to_local_ymdhms(epoch.floor() as i64).0
}

/// Parses `YYYY-MM-DD_HH-MM-SS` (first 19 bytes) in local time.
pub fn parse_session_stamp(name: &str) -> Option<f64> {
    if name.len() < 19 {
        return None;
    }
    let s = &name[..19];
    let b = s.as_bytes();
    if b[4] != b'-' || b[7] != b'-' || b[10] != b'_' || b[13] != b'-' || b[16] != b'-' {
        return None;
    }
    let y: i32 = s[0..4].parse().ok()?;
    let m: u32 = s[5..7].parse().ok()?;
    let d: u32 = s[8..10].parse().ok()?;
    let hh: u32 = s[11..13].parse().ok()?;
    let mm: u32 = s[14..16].parse().ok()?;
    let ss: u32 = s[17..19].parse().ok()?;
    local_ymdhms_to_epoch(y, m, d, hh, mm, ss)
}

/// Parses `MM/DD/YYYY HH:MM:SS` (or `M/D/YYYY HH:MM:SS`) in local or UTC time.
pub fn parse_wow_head(head: &str, utc: bool) -> Option<f64> {
    let (date_part, time_part) = head.split_once(' ')?;
    let mut d = date_part.split('/');
    let month: u32 = d.next()?.parse().ok()?;
    let day: u32 = d.next()?.parse().ok()?;
    let year: i32 = d.next()?.parse().ok()?;
    if d.next().is_some() {
        return None;
    }
    let mut t = time_part.split(':');
    let hour: u32 = t.next()?.parse().ok()?;
    let min: u32 = t.next()?.parse().ok()?;
    let sec: u32 = t.next()?.parse().ok()?;
    if t.next().is_some() {
        return None;
    }
    if utc {
        utc_ymdhms_to_epoch(year, month, day, hour, min, sec)
    } else {
        local_ymdhms_to_epoch(year, month, day, hour, min, sec)
    }
}

/// Parses `MMDDYY_HHMMSS` from `WoWCombatLog-MMDDYY_HHMMSS.txt` in local time.
pub fn parse_wow_logfile_stamp(stamp: &str) -> Option<f64> {
    let b = stamp.as_bytes();
    if b.len() != 13 || b[6] != b'_' || !b[..6].iter().chain(&b[7..]).all(u8::is_ascii_digit) {
        return None;
    }
    let month: u32 = stamp[0..2].parse().ok()?;
    let day: u32 = stamp[2..4].parse().ok()?;
    let yy: i32 = stamp[4..6].parse().ok()?;
    let year = if yy >= 69 { 1900 + yy } else { 2000 + yy };
    let hour: u32 = stamp[7..9].parse().ok()?;
    let min: u32 = stamp[9..11].parse().ok()?;
    let sec: u32 = stamp[11..13].parse().ok()?;
    local_ymdhms_to_epoch(year, month, day, hour, min, sec)
}

pub fn format_local_session_stamp(secs: i64) -> String {
    let (y, m, d, hh, mm, ss) = epoch_to_local_ymdhms(secs);
    format!("{y:04}-{m:02}-{d:02}_{hh:02}-{mm:02}-{ss:02}")
}

pub fn format_local_iso_secs(secs: i64) -> String {
    let (y, m, d, hh, mm, ss) = epoch_to_local_ymdhms(secs);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}")
}

pub fn format_now_local_session_stamp() -> String {
    format_local_session_stamp(now_epoch().floor() as i64)
}

pub fn format_now_local_iso_secs() -> String {
    format_local_iso_secs(now_epoch().floor() as i64)
}

pub fn format_now_utc_iso_micros() -> String {
    let dur = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let (y, m, d, hh, mm, ss) = epoch_to_utc_ymdhms(dur.as_secs() as i64);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}.{:06}Z", dur.subsec_micros())
}

pub fn format_utc_clock_ms(epoch: f64) -> String {
    let total_us = (epoch * 1_000_000.0).round() as i64;
    let secs = total_us.div_euclid(1_000_000);
    let ms = (total_us.rem_euclid(1_000_000) / 1000) as u32;
    let (y, m, d, hh, mm, ss) = epoch_to_utc_ymdhms(secs);
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}.{ms:03}")
}

pub const MIN_UTC_EPOCH: f64 = -62_135_596_800.0; // 0001-01-01T00:00:00Z
pub const MAX_UTC_EPOCH: f64 = 253_402_300_800.0; // 10000-01-01T00:00:00Z

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_round_trip_and_formatting() {
        let ts = utc_ymdhms_to_epoch(2025, 6, 14, 20, 0, 8).unwrap();
        assert_eq!(epoch_to_utc_ymdhms(ts as i64), (2025, 6, 14, 20, 0, 8));
        assert_eq!(format_utc_clock_ms(ts + 0.1234), "2025-06-14 20:00:08.123");
        assert_eq!(parse_wow_head("6/14/2025 20:00:08", true), Some(ts));
        assert_eq!(parse_wow_head("06/14/2025 20:00:08", true), Some(ts));
        assert!(valid_iso_date("2026-12-23"));
        assert!(!valid_iso_date("2026-02-29"));
        assert!(valid_iso_date("2024-02-29"));
    }

    #[test]
    fn session_stamp_round_trip() {
        let ts = parse_session_stamp("2026-11-20_20-00-00").unwrap();
        assert_eq!(format_local_session_stamp(ts as i64), "2026-11-20_20-00-00");
        assert!(parse_wow_logfile_stamp("112026_200000").is_some());
        assert_eq!(parse_wow_logfile_stamp("112026_200000"), Some(ts));
    }
}
