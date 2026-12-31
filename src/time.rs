//! Clock times as text. Times are kept as seconds since 1970 in UTC and shown in local time.
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

// shortcut: one offset for every time shown, so times from before a clock change are an hour off
// until the next one; use a time zone library if that ever matters
static OFFSET: AtomicI64 = AtomicI64::new(0);

pub fn set_offset(seconds: i64) {
    OFFSET.store(seconds, Ordering::Relaxed);
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Year, month, day of a day number, counted from 1970-01-01.
/// The method is Howard Hinnant's civil_from_days: years start in March, so the leap day is last.
fn date_of(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (month <= 2) as i64, month, doy - (153 * mp + 2) / 5 + 1)
}

fn local(at: i64) -> i64 {
    at + OFFSET.load(Ordering::Relaxed)
}

pub fn date(at: i64) -> String {
    let (y, m, d) = date_of(local(at).div_euclid(86_400));
    format!("{y}-{m:02}-{d:02}")
}

pub fn clock(at: i64) -> String {
    let secs = local(at).rem_euclid(86_400);
    format!("{:02}:{:02}", secs / 3600, secs / 60 % 60)
}

pub fn full(at: i64) -> String {
    format!("{} {}", date(at), clock(at))
}

/// Just the time for today, otherwise the date too.
pub fn short(at: i64, now: i64) -> String {
    if date(at) == date(now) { clock(at) } else { full(at) }
}

pub fn length(seconds: i64) -> String {
    match seconds.max(0) {
        s if s < 60 => "under 1 min".into(),
        s if s < 3600 => format!("{} min", s / 60),
        s if s < 86_400 => format!("{} h {} min", s / 3600, s / 60 % 60),
        s => format!("{} d {} h", s / 86_400, s / 3600 % 24),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(date_of(0), (1970, 1, 1));
        assert_eq!(date_of(11_016), (2000, 2, 29));
        assert_eq!(date_of(20_818), (2026, 12, 31));
        assert_eq!(full(1_798_761_599), "2026-12-31 23:59");
        assert_eq!(length(3_700), "1 h 1 min");
        assert_eq!(length(-5), "under 1 min");
    }
}
