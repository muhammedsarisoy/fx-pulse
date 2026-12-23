use crate::calendar::EconomicEvent;
use crate::config::AppConfig;
use chrono::{DateTime, Local, Utc};
use std::collections::HashSet;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

const RELEASE_PREFIX: &str = "released:";
const RELEASE_WINDOW_MS: i64 = 30 * 60 * 1000;
const AWAITING_WINDOW_MS: i64 = 10 * 60 * 1000;

fn is_followed(cfg: &AppConfig, ev: &EconomicEvent) -> bool {
    cfg.notify_impacts.iter().any(|i| i.eq_ignore_ascii_case(&ev.impact))
        && (cfg.currencies.is_empty() || cfg.currencies.iter().any(|c| c.eq_ignore_ascii_case(&ev.currency)))
}

/// Results already known from an earlier run must not be announced again.
pub fn known_releases(events: &[EconomicEvent]) -> HashSet<String> {
    events
        .iter()
        .filter(|e| e.actual.is_some())
        .map(|e| format!("{RELEASE_PREFIX}{}", e.id))
        .collect()
}

/// True from one calendar refresh before a followed event until its result arrives (10 minutes at most).
pub fn awaiting_release(cfg: &AppConfig, events: &[EconomicEvent], now_ms: i64) -> bool {
    let lead_ms = cfg.calendar_refresh_secs as i64 * 1000;
    cfg.notify_release
        && events.iter().any(|e| {
            e.actual.is_none()
                && (e.forecast.is_some() || e.previous.is_some())
                && (-lead_ms..AWAITING_WINDOW_MS).contains(&(now_ms - e.timestamp_ms))
                && is_followed(cfg, e)
        })
}

fn new_releases<'a>(
    cfg: &AppConfig,
    events: &'a [EconomicEvent],
    now_ms: i64,
    notified_ids: &mut HashSet<String>,
) -> Vec<&'a EconomicEvent> {
    if !cfg.notify_release {
        return Vec::new();
    }
    events
        .iter()
        .filter(|e| {
            e.actual.is_some()
                && (0..RELEASE_WINDOW_MS).contains(&(now_ms - e.timestamp_ms))
                && is_followed(cfg, e)
                && notified_ids.insert(format!("{RELEASE_PREFIX}{}", e.id))
        })
        .collect()
}

fn release_text(ev: &EconomicEvent) -> (String, String) {
    let mut details = vec![format!("Actual: {}", ev.actual.as_deref().unwrap_or("-"))];
    if let Some(fc) = &ev.forecast {
        details.push(format!("Forecast: {fc}"));
    }
    if let Some(prev) = &ev.previous {
        details.push(format!("Previous: {prev}"));
    }
    (format!("[{}] Result — {}", ev.currency, ev.title), details.join(" • "))
}

pub fn check_and_notify(
    app: &AppHandle,
    cfg: &AppConfig,
    events: &[EconomicEvent],
    notified_ids: &mut HashSet<String>,
) {
    let now_ms = Utc::now().timestamp_millis();
    let window_ms = cfg.notify_minutes_before * 60 * 1000;

    for ev in new_releases(cfg, events, now_ms, notified_ids) {
        let (title, body) = release_text(ev);
        let _ = app.notification().builder().title(title).body(body).show();
    }

    for ev in events {
        if !cfg.notify_enabled || notified_ids.contains(&ev.id) || !is_followed(cfg, ev) {
            continue;
        }

        let delta_ms = ev.timestamp_ms - now_ms;
        // Fire when event is upcoming within [30 seconds .. notify_minutes_before]
        if delta_ms > 30_000 && delta_ms <= window_ms {
            let mins_left = ((delta_ms as f64) / 60_000.0).ceil() as i64;
            let local_time = DateTime::parse_from_rfc3339(&ev.date)
                .map(|d| d.with_timezone(&Local).format("%H:%M").to_string())
                .unwrap_or_else(|_| "--:--".into());

            let impact_label = match ev.impact.as_str() {
                "high" => "High impact",
                "medium" => "Medium impact",
                _ => "Economic event",
            };

            let mut details = vec![format!("{} (in {} min)", local_time, mins_left)];
            if let Some(fc) = &ev.forecast {
                details.push(format!("Forecast: {}", fc));
            }
            if let Some(prev) = &ev.previous {
                details.push(format!("Previous: {}", prev));
            }

            let title = format!("[{}] {} — {}", ev.currency, impact_label, ev.title);
            let body = details.join(" • ");

            let _ = app.notification().builder().title(title).body(body).show();
            notified_ids.insert(ev.id.clone());
        }
    }

    // Prevent unbounded growth across long sessions
    if notified_ids.len() > 2000 {
        let active_ids: HashSet<&str> = events.iter().map(|e| e.id.as_str()).collect();
        notified_ids.retain(|id| active_ids.contains(id.strip_prefix(RELEASE_PREFIX).unwrap_or(id)));
    }
}

pub fn send_test_notification(app: &AppHandle) -> Result<(), String> {
    app.notification()
        .builder()
        .title("[USD] High impact — FX Pulse test")
        .body("Notifications work. You will be alerted here before important events.")
        .show()
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_700_000_000_000;

    fn event(impact: &str, minutes_ago: i64, actual: Option<&str>) -> EconomicEvent {
        EconomicEvent {
            id: format!("{impact}{minutes_ago}"),
            title: "CPI y/y".into(),
            country: "US".into(),
            currency: "USD".into(),
            date: String::new(),
            timestamp_ms: NOW - minutes_ago * 60_000,
            impact: impact.into(),
            actual: actual.map(Into::into),
            forecast: Some("2.9%".into()),
            previous: Some("3.0%".into()),
            actual_status: None,
            period: None,
            source: None,
            comment: None,
        }
    }

    #[test]
    fn announces_each_followed_result_once() {
        let cfg = AppConfig::default();
        let events = vec![
            event("high", 1, Some("3.1%")),
            event("high", 2, None),
            event("high", 90, Some("1%")),
            event("low", 1, Some("1%")),
        ];
        let mut seen = HashSet::new();
        let found = new_releases(&cfg, &events, NOW, &mut seen);
        assert_eq!(found.len(), 1);
        assert_eq!(release_text(found[0]).1, "Actual: 3.1% • Forecast: 2.9% • Previous: 3.0%");
        assert!(new_releases(&cfg, &events, NOW, &mut seen).is_empty());
        assert!(new_releases(&cfg, &events, NOW, &mut known_releases(&events)).is_empty());

        let off = AppConfig { notify_release: false, ..AppConfig::default() };
        assert!(new_releases(&off, &events, NOW, &mut HashSet::new()).is_empty());
    }

    #[test]
    fn waits_only_for_recent_followed_results() {
        let cfg = AppConfig::default();
        assert!(awaiting_release(&cfg, &[event("high", 2, None)], NOW));
        assert!(!awaiting_release(&cfg, &[event("high", 2, Some("1%"))], NOW));
        assert!(!awaiting_release(&cfg, &[event("high", 11, None)], NOW));
        assert!(awaiting_release(&cfg, &[event("high", -1, None)], NOW));
        assert!(!awaiting_release(&cfg, &[event("high", -5, None)], NOW));
        assert!(!awaiting_release(&cfg, &[event("low", 2, None)], NOW));
    }
}
