use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn git_bytes(args: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(output.stdout)
}

pub fn git_text(args: &[&str]) -> Option<String> {
    git_bytes(args).map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string())
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

fn utc_timestamp() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let days = (seconds / 86_400) as i64;
    let day_seconds = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}Z",
        year,
        month,
        day,
        day_seconds / 3_600,
        (day_seconds % 3_600) / 60
    )
}

pub fn current() -> String {
    let hash = git_text(&["rev-parse", "--short=7", "HEAD"])
        .unwrap_or_else(|| String::from("unknown"));
    let dirty = git_text(&["status", "--porcelain"])
        .map(|status| !status.is_empty())
        .unwrap_or(false);
    let suffix = if dirty { "-dirty" } else { "" };
    format!("{hash}{suffix} {}", utc_timestamp())
}
