//! What an agent says when its plan has run out, and when it is back.

use chrono::{DateTime, Datelike, Local, NaiveTime, TimeZone};

/// How long a limit stop lasts when its message names no reset time.
const COOLDOWN_MIN: i64 = 60;

/// How long an agent whose model server refused it stays out before it is tried again.
const UNREACHABLE_MIN: i64 = 5;

/// A run that hit a usage limit: out until `until` (epoch seconds).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stop {
    pub until: i64,
    pub reason: String,
    /// Only this agent's model is out (its server answers, but does not serve it): agents on
    /// other models of the same server stay in. Otherwise the whole account is out.
    pub model_only: bool,
}

/// A usage-limit stop from a failed run's text, if it names one. The reset time is read from
/// "resets 3:45pm" / "try again at 15:00" (optionally after a weekday); without one the stop
/// lasts COOLDOWN_MIN minutes.
pub fn limit_stop(text: &str, now: DateTime<Local>) -> Option<Stop> {
    let lower = text.to_ascii_lowercase();
    // The preflight's own verdict comes first: a model id can contain quota words.
    if lower.contains(MODEL_NOT_SERVED) {
        return unreachable(text, &lower, now);
    }
    let hit = lower.contains("usage limit") || (lower.contains("hit your") && lower.contains("limit")) || lower.contains("limit reached") || lower.contains("rate_limit_exceeded") || lower.contains("rate limit exceeded") || lower.contains("quota exceeded") || lower.contains("resource_exhausted") || lower.contains("resource has been exhausted")
        // Out of paid credit (OpenAI-compatible servers: Ollama Cloud's 402, OpenAI's insufficient_quota, OpenRouter).
        || lower.contains("usage credits")
        || lower.contains("insufficient_quota")
        || lower.contains("insufficient credits")
        || lower.contains("out of credits")
        || lower.contains("payment required");
    if !hit {
        return unreachable(text, &lower, now);
    }
    let line = text.lines().find(|l| l.to_ascii_lowercase().contains("limit")).unwrap_or(text).trim();
    let reason: String = line.chars().take(100).collect();
    let reset =
        ["resets at ", "resets ", "try again at "].iter().find_map(|k| lower.find(k).and_then(|i| reset_time(&lower[i + k.len()..], now)));
    let until = reset.map(|t| t.timestamp()).unwrap_or(now.timestamp() + COOLDOWN_MIN * 60);
    Some(Stop {
        until,
        reason: if reset.is_some() { reason } else { format!("{reason} (no reset time given; retry in {COOLDOWN_MIN} min)") },
        model_only: false,
    })
}

/// What `local::preflight` says when the server answers without the agent's model.
pub const MODEL_NOT_SERVED: &str = "does not serve model ";

/// A run that failed because its model server took no connection (a local server that is not
/// running, a network that is down): out for UNREACHABLE_MIN, then tried again.
fn unreachable(text: &str, lower: &str, now: DateTime<Local>) -> Option<Stop> {
    let hit = ["econnrefused", "connection refused", "cannot connect to api"].iter().any(|k| lower.contains(k));
    if !hit {
        return None;
    }
    // The server answered but does not serve this model (`local::preflight`): only the model
    // is out, not every agent on the server.
    if lower.contains(MODEL_NOT_SERVED) {
        let name = text
            .lines()
            .find_map(|l| l.split_once(MODEL_NOT_SERVED).map(|(_, n)| n.split_whitespace().next().unwrap_or("").to_string()))
            .unwrap_or_default();
        let name: String = name.chars().take(80).collect();
        return Some(Stop {
            until: now.timestamp() + UNREACHABLE_MIN * 60,
            reason: format!("its server does not serve {name} now (retry in {UNREACHABLE_MIN} min)"),
            model_only: true,
        });
    }
    let line = text.lines().find(|l| ["refused", "connect"].iter().any(|k| l.to_ascii_lowercase().contains(k))).unwrap_or(text).trim();
    let line: String = line.chars().take(80).collect();
    Some(Stop {
        until: now.timestamp() + UNREACHABLE_MIN * 60,
        reason: format!("its model server did not answer: {line} (retry in {UNREACHABLE_MIN} min)"),
        model_only: false,
    })
}

/// "3:45pm", "3pm", "15:00", "3:45 pm", "mon 9am" -> the next such local time after `now`.
/// "nov 25th, 2026 12:05 am" (how Codex names a reset on another day) -> that time.
fn reset_time(s: &str, now: DateTime<Local>) -> Option<DateTime<Local>> {
    let mut words = s.split_whitespace();
    let mut w = words.next()?.trim_end_matches([',', '.', ')']);
    let day = w.parse::<chrono::Weekday>().ok();
    let mut on: Option<chrono::NaiveDate> = None;
    if day.is_some() {
        w = words.next()?.trim_end_matches([',', '.', ')']);
    } else if let Ok(month) = w.parse::<chrono::Month>() {
        let d = words.next()?.trim_end_matches(',').trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<u32>().ok()?;
        w = words.next()?.trim_end_matches([',', '.', ')']);
        // "Dec 1 2026 9am", or with no year "Dec 1, 9am": this year, else next if it has passed.
        let year = w.parse::<i32>().ok().filter(|y| *y > 1000);
        if year.is_some() {
            w = words.next()?.trim_end_matches([',', '.', ')']);
        }
        let y = year.unwrap_or(now.year());
        let mut date = chrono::NaiveDate::from_ymd_opt(y, month.number_from_month(), d)?;
        if year.is_none() && date < now.date_naive() {
            date = chrono::NaiveDate::from_ymd_opt(y + 1, month.number_from_month(), d)?;
        }
        on = Some(date);
    }
    if w == "at" {
        w = words.next()?.trim_end_matches([',', '.', ')']);
    }
    let mut t = w.to_string();
    let mut words = words.map(|n| n.trim_start_matches('(').trim_end_matches([',', '.', ')']));
    let mut next = words.next();
    if !t.ends_with("am")
        && !t.ends_with("pm")
        && let Some(n) = next.filter(|n| *n == "am" || *n == "pm")
    {
        t.push_str(n);
        next = words.next();
    }
    let utc = next.is_some_and(|n| ["utc", "gmt", "z"].contains(&n));
    let (num, pm) = match (t.strip_suffix("am"), t.strip_suffix("pm")) {
        (Some(x), _) => (x, Some(false)),
        (_, Some(x)) => (x, Some(true)),
        _ => (t.as_str(), None),
    };
    // A bare number ("resets 5") is not a time.
    if pm.is_none() && !num.contains(':') {
        return None;
    }
    let (h, m) = match num.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None => (num.parse::<u32>().ok()?, 0),
    };
    let h = match pm {
        Some(true) if h < 12 => h + 12,
        Some(false) if h == 12 => 0,
        _ => h,
    };
    let time = NaiveTime::from_hms_opt(h, m, 0)?;
    let make = |d: chrono::NaiveDate| {
        if utc {
            Some(chrono::Utc.from_utc_datetime(&d.and_time(time)).with_timezone(&Local))
        } else {
            Local.from_local_datetime(&d.and_time(time)).earliest()
        }
    };
    if let Some(date) = on {
        return make(date);
    }
    let mut date = if utc { now.with_timezone(&chrono::Utc).date_naive() } else { now.date_naive() };
    if let Some(d) = day {
        while date.weekday() != d {
            date = date.succ_opt()?;
        }
    }
    let at = make(date)?;
    // Days on the calendar: one of them can have 23 or 25 hours.
    if at <= now { make(date.checked_add_days(chrono::Days::new(if day.is_some() { 7 } else { 1 }))?) } else { Some(at) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 11, 24, h, m, 0).single().unwrap()
    }

    fn clock(epoch: i64) -> String {
        Local.timestamp_opt(epoch, 0).single().map(|d| d.format("%Y-%m-%dT%H:%M").to_string()).unwrap_or_default()
    }

    #[test]
    fn limit_messages_give_a_stop_until_the_named_reset() {
        let now = at(13, 0);
        let s = limit_stop("You've hit your session limit \u{b7} resets 3:45pm", now).unwrap();
        assert_eq!(clock(s.until), "2026-11-24T15:45");
        let s = limit_stop("Error: usage limit reached. Try again at 9:05 AM.", now).unwrap();
        assert_eq!(clock(s.until), "2026-11-25T09:05", "already past today: tomorrow");
        // In another zone, whatever this computer's is: the next such time, within a day.
        for text in ["resets 8:15 PM UTC", "resets 8:15pm (UTC)", "resets 20:15 GMT."] {
            let s = limit_stop(&format!("Usage limit reached, {text}"), now).unwrap();
            let t = chrono::DateTime::from_timestamp(s.until, 0).unwrap();
            assert_eq!(t.format("%H:%M").to_string(), "20:15", "{text}");
            assert!((1..=86_400).contains(&(s.until - now.timestamp())), "{text}");
        }
        let s = limit_stop("You've hit your weekly limit \u{b7} resets Mon 9am", now).unwrap();
        assert_eq!(clock(s.until), "2026-11-30T09:00");
        let late = Local.with_ymd_and_hms(2026, 11, 24, 23, 58, 0).single().unwrap();
        let s = limit_stop("You\u{2019}ve hit your usage limit. Upgrade to Pro, or try again at Nov 25th, 2026 12:05 AM.", late).unwrap();
        assert_eq!(clock(s.until), "2026-11-25T00:05", "a reset on another day names its date");
        let s = limit_stop("You\u{2019}ve hit your usage limit. Try again at Dec 1st, 2026 9:30 AM.", now).unwrap();
        assert_eq!(clock(s.until), "2026-12-01T09:30");
        let s = limit_stop("You've hit your weekly limit \u{b7} resets Dec 1, 9am", now).unwrap();
        assert_eq!(clock(s.until), "2026-12-01T09:00", "no year: this year");
        let s = limit_stop("Usage limit reached; resets Nov 25 at 2pm", now).unwrap();
        assert_eq!(clock(s.until), "2026-11-25T14:00", "'at' before the time");
        let s = limit_stop("Usage limit reached; resets Jan 3, 9am", now).unwrap();
        assert_eq!(clock(s.until), "2027-01-03T09:00", "a date already past this year is next year's");
        assert!(limit_stop("429: Rate limit exceeded", now).is_some());
        let s = limit_stop("stream error: usage limit exceeded", now).unwrap();
        assert_eq!(s.until, now.timestamp() + 3600, "no time named: a cooldown");
        assert!(s.reason.contains("retry in 60 min"));
        assert_eq!(limit_stop("tests failed: 3 of 70", now), None);
        // Out of paid credit, as an ACP agent on Ollama Cloud reported it.
        let s = limit_stop(r#"session/prompt: Internal error ({"details":"402 Add usage credits or subscribe and save up to 66%: https://ollama.com/plans"})"#, now).unwrap();
        assert_eq!(s.until, now.timestamp() + 3600);
        assert!(limit_stop("Error 429: insufficient_quota", now).is_some());
        // A local server that is not running: out for a few minutes, not an hour.
        let m = limit_stop(
            "Cannot connect to API: the local server on 127.0.0.1:8000 (trio-x) does not serve model rate_limit_exceeded-7b now",
            now,
        )
        .unwrap();
        assert!(m.model_only, "a model id with quota words is still only that model: {m:?}");
        let s = limit_stop("session/prompt: Internal error (Cannot connect to API: connect ECONNREFUSED 127.0.0.1:11434)", now).unwrap();
        assert_eq!(s.until, now.timestamp() + 300);
        assert!(s.reason.starts_with("its model server did not answer"), "{}", s.reason);
    }
}
