// SPDX-License-Identifier: GPL-3.0-only
//! Number, size and time formatting (Common.kt, Format.kt). Synapse gives times in milliseconds;
//! everything here takes milliseconds too. Sizes use decimal units like Android's file sizes.

use gtk::glib;

use crate::i18n::{p, t};

pub fn now_ms() -> i64 {
    glib::real_time() / 1_000
}

/// The phone's decimal separator (a comma in Dutch, French and German).
pub fn decimal(s: &str) -> String {
    if matches!(crate::i18n::language(), "nl" | "fr" | "de") { s.replace('.', ",") } else { s.to_string() }
}

/// 1,234,567 with the language's grouping.
pub fn count(n: i64) -> String {
    let neg = n < 0;
    let digits = n.unsigned_abs().to_string();
    let sep = match crate::i18n::language() {
        "nl" | "de" => ".",
        "fr" => "\u{202f}",
        _ => ",",
    };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push_str(sep);
        }
        out.push(c);
    }
    if neg { format!("-{out}") } else { out }
}

/// 1.2 GB, 830 kB (decimal units, as Android's Formatter.formatShortFileSize).
pub fn bytes(n: i64) -> String {
    let n = n.max(0) as f64;
    if n < 1000.0 {
        return format!("{} B", n as i64);
    }
    let units = ["kB", "MB", "GB", "TB", "PB"];
    let mut d = n / 1000.0;
    let mut i = 0;
    while d >= 1000.0 && i < units.len() - 1 {
        d /= 1000.0;
        i += 1;
    }
    let s = if d >= 100.0 { format!("{:.0} {}", d, units[i]) } else if d >= 10.0 { format!("{:.0} {}", d, units[i]) } else { format!("{:.1} {}", d, units[i]) };
    decimal(&s)
}

/// "just now", "5 minutes ago", "in 3 hours", or a date further away.
pub fn relative(ms: i64) -> String {
    let diff = (now_ms() - ms) / 1000;
    let future = diff < 0;
    let d = diff.abs();
    if d < 60 {
        return t("just now").to_string();
    }
    if d >= 7 * 86_400 {
        return date(ms);
    }
    match (d < 3600, d < 86_400, future) {
        (true, _, false) => p("{n} minute ago", "{n} minutes ago", d / 60, &[]),
        (true, _, true) => p("in {n} minute", "in {n} minutes", d / 60, &[]),
        (false, true, false) => p("{n} hour ago", "{n} hours ago", d / 3600, &[]),
        (false, true, true) => p("in {n} hour", "in {n} hours", d / 3600, &[]),
        (false, false, false) => p("{n} day ago", "{n} days ago", d / 86_400, &[]),
        (false, false, true) => p("in {n} day", "in {n} days", d / 86_400, &[]),
    }
}

fn local(ms: i64) -> Option<glib::DateTime> {
    glib::DateTime::from_unix_local(ms.div_euclid(1000)).ok()
}

/// "12/03/2026" style dates, in the order the language uses.
pub fn date(ms: i64) -> String {
    let f = if crate::i18n::language() == "en" { "%e %b %Y" } else { "%d-%m-%Y" };
    let f = if crate::i18n::language() == "de" { "%d.%m.%Y" } else if crate::i18n::language() == "fr" { "%d/%m/%Y" } else { f };
    local(ms).and_then(|d| d.format(f).ok()).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// Date and time: "12 Mar 2026 14:02".
pub fn date_time(ms: i64) -> String {
    let time = local(ms).and_then(|d| d.format("%H:%M").ok()).map(|s| s.to_string()).unwrap_or_default();
    format!("{} {time}", date(ms))
}

/// An ISO-8601 timestamp for files (backups).
pub fn iso_now() -> String {
    glib::DateTime::now_local().ok().and_then(|d| d.format_iso8601().ok()).map(|s| s.to_string()).unwrap_or_default()
}

/// "2026-03-12" for file names.
pub fn file_date() -> String {
    glib::DateTime::now_local().ok().and_then(|d| d.format("%Y-%m-%d").ok()).map(|s| s.to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn grouping() {
        assert_eq!(super::count(1234567), "1,234,567");
        assert_eq!(super::count(12), "12");
        assert_eq!(super::bytes(999), "999 B");
        assert_eq!(super::bytes(1_200_000_000), "1.2 GB");
        assert_eq!(super::bytes(50_000_000_000), "50 GB");
    }
}
