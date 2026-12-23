use crate::calendar::EconomicEvent;
use crate::config::AppConfig;
use chrono::{DateTime, Local, Utc};
use std::collections::HashSet;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

pub fn check_and_notify(
    app: &AppHandle,
    cfg: &AppConfig,
    events: &[EconomicEvent],
    notified_ids: &mut HashSet<String>,
) {
    if !cfg.notify_enabled {
        return;
    }

    let now_ms = Utc::now().timestamp_millis();
    let window_ms = cfg.notify_minutes_before * 60 * 1000;

    for ev in events {
        if notified_ids.contains(&ev.id) {
            continue;
        }
        if !cfg.notify_impacts.iter().any(|i| i.eq_ignore_ascii_case(&ev.impact)) {
            continue;
        }
        if !cfg.currencies.is_empty()
            && !cfg
                .currencies
                .iter()
                .any(|c| c.eq_ignore_ascii_case(&ev.currency))
        {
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
        notified_ids.retain(|id| active_ids.contains(id.as_str()));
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
