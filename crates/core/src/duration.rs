//! Typing and showing durations: task estimates (SPEC.md 3, Tasks) and the
//! `2h 10m` totals.

/// Parses an estimate as typed by the user: `90m`, `1h30m`, `1h 30m`, `1.5h`,
/// `2h`, or a bare number of hours (`2`, `1.5`). A comma works as the decimal
/// separator too. Returns whole seconds, or `None` for anything else,
/// including zero.
pub fn parse_duration(input: &str) -> Option<i64> {
    let s: String = input
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| {
            if c == ',' {
                '.'
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect();
    if s.is_empty() {
        return None;
    }
    // A bare number means hours.
    if let Ok(hours) = s.parse::<f64>() {
        return to_secs(hours * 3600.0);
    }
    let mut total = 0.0;
    let mut rest = s.as_str();
    let mut seen_h = false;
    let mut seen_m = false;
    while !rest.is_empty() {
        let split = rest.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
        if split == 0 {
            return None;
        }
        let value: f64 = rest[..split].parse().ok()?;
        rest = &rest[split..];
        let unit_len = rest
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(rest.len());
        match &rest[..unit_len] {
            "h" | "hr" | "hrs" | "hour" | "hours" if !seen_h && !seen_m => {
                seen_h = true;
                total += value * 3600.0;
            }
            "m" | "min" | "mins" | "minute" | "minutes" if !seen_m => {
                seen_m = true;
                total += value * 60.0;
            }
            _ => return None,
        }
        rest = &rest[unit_len..];
    }
    to_secs(total)
}

fn to_secs(value: f64) -> Option<i64> {
    let secs = value.round();
    (1.0..1e12).contains(&secs).then_some(secs as i64)
}

/// Formats seconds as `2h 10m`, `45m` or `0m`, rounding down to the minute.
/// Negative values format as `0m`.
pub fn format_hm(secs: i64) -> String {
    let minutes = secs.max(0) / 60;
    let (h, m) = (minutes / 60, minutes % 60);
    match (h, m) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// Formats seconds as a clock-style `1:23` (hours:minutes), rounding down,
/// as in the tray tooltip (SPEC.md 4.1).
pub fn format_clock(secs: i64) -> String {
    let minutes = secs.max(0) / 60;
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_spec_examples() {
        assert_eq!(parse_duration("90m"), Some(90 * 60));
        assert_eq!(parse_duration("1h30m"), Some(90 * 60));
        assert_eq!(parse_duration("1.5h"), Some(90 * 60));
    }

    #[test]
    fn parses_variants() {
        assert_eq!(parse_duration(" 1h 30m "), Some(90 * 60));
        assert_eq!(parse_duration("1,5h"), Some(90 * 60));
        assert_eq!(parse_duration("2"), Some(2 * 3600));
        assert_eq!(parse_duration("0.25"), Some(15 * 60));
        assert_eq!(parse_duration("2H"), Some(2 * 3600));
        assert_eq!(parse_duration("45min"), Some(45 * 60));
        assert_eq!(parse_duration("3 hours"), Some(3 * 3600));
    }

    #[test]
    fn rejects_nonsense() {
        for bad in [
            "", "h", "m", "1x", "1m1h", "1h1h", "-1h", "0", "0m", "abc", "1..5h", "h1",
        ] {
            assert_eq!(parse_duration(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn formats() {
        assert_eq!(format_hm(0), "0m");
        assert_eq!(format_hm(59), "0m");
        assert_eq!(format_hm(45 * 60), "45m");
        assert_eq!(format_hm(3 * 3600), "3h");
        assert_eq!(format_hm(2 * 3600 + 10 * 60 + 59), "2h 10m");
        assert_eq!(format_hm(-5), "0m");
        assert_eq!(format_clock(83 * 60 + 30), "1:23");
        assert_eq!(format_clock(0), "0:00");
    }
}
