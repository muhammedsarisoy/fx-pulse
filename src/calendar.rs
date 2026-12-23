use crate::config::app_data_path;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use tauri::AppHandle;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EconomicEvent {
    pub id: String,
    pub title: String,
    pub country: String,
    pub currency: String,
    pub date: String, // ISO 8601 UTC
    pub timestamp_ms: i64,
    pub impact: String, // "high" | "medium" | "low" | "holiday"
    pub actual: Option<String>,
    pub forecast: Option<String>,
    pub previous: Option<String>,
    pub actual_status: Option<String>, // "better" | "worse" | "inline"
    pub period: Option<String>,
    pub source: Option<String>,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarSnapshot {
    pub events: Vec<EconomicEvent>,
    pub provider: String, // "ForexFactory" | "TradingView" (backup)
    pub updated_at: String,
    pub error: Option<String>,
    /// Last successful and last attempted ForexFactory request, kept across restarts
    #[serde(default)]
    pub ff_fetched_ms: i64,
    #[serde(default)]
    pub ff_tried_ms: i64,
}

impl Default for CalendarSnapshot {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            provider: String::new(),
            updated_at: String::new(),
            error: None,
            ff_fetched_ms: 0,
            ff_tried_ms: 0,
        }
    }
}

#[derive(Debug, Deserialize)]
struct TvResponse {
    result: Option<Vec<TvEvent>>,
}

#[derive(Debug, Deserialize)]
struct TvEvent {
    id: Option<String>,
    title: Option<String>,
    country: Option<String>,
    currency: Option<String>,
    date: Option<String>,
    importance: Option<i32>,
    actual: Option<f64>,
    forecast: Option<f64>,
    previous: Option<f64>,
    scale: Option<String>,
    unit: Option<String>,
    period: Option<String>,
    source: Option<String>,
    comment: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FfEvent {
    title: Option<String>,
    country: Option<String>,
    date: Option<String>,
    impact: Option<String>,
    forecast: Option<String>,
    previous: Option<String>,
}

fn cache_path(app: &AppHandle) -> PathBuf {
    app_data_path(app).join("calendar_cache.json")
}

pub fn load_calendar_cache(app: &AppHandle) -> CalendarSnapshot {
    if let Ok(raw) = fs::read_to_string(cache_path(app)) {
        if let Ok(snap) = serde_json::from_str::<CalendarSnapshot>(&raw) {
            return snap;
        }
    }
    CalendarSnapshot::default()
}

pub fn save_calendar_cache(app: &AppHandle, snap: &CalendarSnapshot) {
    if let Ok(json) = serde_json::to_string(snap) {
        let _ = fs::write(cache_path(app), json);
    }
}

fn format_number(val: f64, scale: Option<&str>, unit: Option<&str>) -> String {
    let formatted_num = if val.fract().abs() < 1e-9 {
        format!("{:.0}", val)
    } else {
        let s = format!("{:.3}", val);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };

    let scale_str = scale.unwrap_or("").trim();
    let unit_str = unit.unwrap_or("").trim();

    match unit_str {
        "%" => format!("{}{}%", formatted_num, scale_str),
        "$" | "€" | "£" | "¥" | "₺" => {
            if val < 0.0 {
                let abs_part = formatted_num.trim_start_matches('-');
                format!("-{}{}{}", unit_str, abs_part, scale_str)
            } else {
                format!("{}{}{}", unit_str, formatted_num, scale_str)
            }
        }
        "" => format!("{}{}", formatted_num, scale_str),
        other => format!("{}{} {}", formatted_num, scale_str, other),
    }
}

/// Same convention as ForexFactory: "better" means good for the currency, so
/// higher inflation counts as better and only labour-slack figures are inverted.
fn is_lower_better(title: &str) -> bool {
    let t = title.to_ascii_lowercase();
    ["unemployment", "jobless", "claims", "claimant", "layoffs", "job cuts"]
        .iter()
        .any(|k| t.contains(k))
}

fn compute_actual_status(title: &str, actual: Option<f64>, forecast: Option<f64>) -> Option<String> {
    let (a, f) = (actual?, forecast?);
    let diff = a - f;
    if diff.abs() <= 1e-6 * a.abs().max(f.abs()).max(1.0) {
        return Some("inline".into());
    }
    let positive = if is_lower_better(title) { diff < 0.0 } else { diff > 0.0 };
    Some(if positive { "better" } else { "worse" }.into())
}

/// Parses a displayed value such as "-0.4%", "1.68M" or "¥728B".
fn parse_value(raw: &str) -> Option<f64> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !matches!(c, '%' | '$' | '€' | '£' | '¥' | '₺' | ',' | ' '))
        .collect();
    let (number, scale) = match cleaned.chars().last()? {
        'K' => (&cleaned[..cleaned.len() - 1], 1e3),
        'M' => (&cleaned[..cleaned.len() - 1], 1e6),
        'B' => (&cleaned[..cleaned.len() - 1], 1e9),
        'T' => (&cleaned[..cleaned.len() - 1], 1e12),
        _ => (cleaned.as_str(), 1.0),
    };
    number.parse::<f64>().ok().map(|v| v * scale)
}

fn same_value(a: Option<&str>, b: Option<&str>) -> bool {
    match (a.and_then(parse_value), b.and_then(parse_value)) {
        (Some(x), Some(y)) => (x - y).abs() <= 1e-6 * x.abs().max(1.0),
        _ => false,
    }
}

/// Reduces both providers' naming styles to a comparable set of words, e.g.
/// "Final GDP q/q" and "GDP Growth Rate QoQ Final".
fn title_tokens(title: &str) -> BTreeSet<String> {
    const ALIASES: &[(&str, &str)] = &[
        ("m/m", "mom"),
        ("q/q", "qoq"),
        ("y/y", "yoy"),
        ("non-farm employment change", "nonfarm payrolls"),
        ("non farm payrolls", "nonfarm payrolls"),
        ("unemployment claims", "initial jobless claims"),
        ("ex transp", "core"),
        ("inflation rate", "cpi"),
        ("official bank rate", "interest decision"),
        ("official cash rate", "interest decision"),
        ("cash rate", "interest decision"),
        ("overnight rate", "interest decision"),
        ("federal funds rate", "interest decision"),
        ("main refinancing rate", "interest decision"),
        ("policy rate", "interest decision"),
        ("stocks change", "inventories"),
        ("storage", "inventories"),
        ("uom", "michigan"),
        ("revised", "final"),
        ("preliminary", "prelim"),
    ];
    const NOISE: &[&str] = &[
        "growth", "rate", "index", "change", "the", "of", "s", "p", "global", "monthly", "eia",
        "german", "french", "italian", "spanish", "fed", "ecb", "boe", "boj", "boc", "rba", "rbnz", "snb",
    ];
    let mut t = title.to_lowercase();
    for (from, to) in ALIASES {
        t = t.replace(from, to);
    }
    t.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !NOISE.contains(w))
        .map(|w| if w.len() > 3 { w.trim_end_matches('s') } else { w }.to_string())
        .collect()
}

/// Finds the TradingView row for a ForexFactory event. A wrong "actual" is worse than a
/// missing one, so loosely similar names also need the same previous value.
fn find_match<'a>(ff: &EconomicEvent, tv: &'a [EconomicEvent]) -> Option<&'a EconomicEvent> {
    const PERIODS: [&str; 3] = ["mom", "qoq", "yoy"];
    let want = title_tokens(&ff.title);
    let period = |t: &BTreeSet<String>| PERIODS.iter().copied().find(|p| t.contains(*p));

    let candidates: Vec<(&EconomicEvent, BTreeSet<String>)> = tv
        .iter()
        .filter(|e| e.timestamp_ms == ff.timestamp_ms && e.country == ff.country)
        .map(|e| (e, title_tokens(&e.title)))
        .collect();

    let exact: Vec<&EconomicEvent> = candidates.iter().filter(|(_, t)| *t == want).map(|(e, _)| *e).collect();
    if exact.len() == 1 {
        return Some(exact[0]);
    }

    let mut best: Option<(f64, &EconomicEvent)> = None;
    let mut tied = false;
    for (event, tokens) in &candidates {
        if tokens.contains("core") != want.contains("core") {
            continue;
        }
        if let (Some(a), Some(b)) = (period(tokens), period(&want)) {
            if a != b {
                continue;
            }
        }
        if !same_value(ff.previous.as_deref(), event.previous.as_deref()) {
            continue;
        }
        let shared = want.intersection(tokens).filter(|t| !PERIODS.contains(&t.as_str())).count();
        let score = shared as f64 / want.union(tokens).count() as f64;
        if shared == 0 || score < 0.4 {
            continue;
        }
        match best {
            Some((top, _)) if score < top => {}
            Some((top, _)) if score == top => tied = true,
            _ => {
                best = Some((score, *event));
                tied = false;
            }
        }
    }
    if tied { None } else { best.map(|(_, e)| e) }
}

/// ForexFactory decides which events are shown and how important they are;
/// TradingView only supplies released values. TRY is not covered by ForexFactory.
fn merge_events(mut ff: Vec<EconomicEvent>, tv: &[EconomicEvent]) -> Vec<EconomicEvent> {
    for event in &mut ff {
        let Some(found) = find_match(event, tv) else { continue };
        if found.actual.is_some() {
            event.actual = found.actual.clone();
            event.actual_status = compute_actual_status(
                &event.title,
                found.actual.as_deref().and_then(parse_value),
                event.forecast.as_deref().and_then(parse_value),
            );
        }
        event.period = found.period.clone();
        event.source = found.source.clone();
        event.comment = found.comment.clone();
    }
    ff.extend(tv.iter().filter(|e| e.currency == "TRY").cloned());
    ff.sort_by_key(|e| (e.timestamp_ms, impact_rank(&e.impact)));
    ff
}

fn country_to_currency(country: &str) -> String {
    match country.to_ascii_uppercase().as_str() {
        "US" => "USD",
        "EU" | "DE" | "FR" | "IT" | "ES" => "EUR",
        "GB" | "UK" => "GBP",
        "JP" => "JPY",
        "TR" => "TRY",
        "AU" => "AUD",
        "CA" => "CAD",
        "CH" => "CHF",
        "CN" => "CNY",
        "NZ" => "NZD",
        other => other,
    }
    .to_string()
}

const FF_REFRESH_MS: i64 = 15 * 60 * 1000;
/// Pause after a failed request; ForexFactory answers 429 to quick retries
const FF_RETRY_MS: i64 = 5 * 60 * 1000;

/// `previous` lets the ForexFactory list survive short outages. The list rarely changes,
/// so it is requested every 15 minutes while released values refresh each time.
fn within(then_ms: i64, now_ms: i64, span_ms: i64) -> bool {
    (0..span_ms).contains(&(now_ms - then_ms))
}

pub async fn fetch_calendar(
    client: &reqwest::Client,
    previous: &CalendarSnapshot,
) -> Result<CalendarSnapshot, String> {
    let now = Utc::now().timestamp_millis();
    let saved: Vec<EconomicEvent> = previous
        .events
        .iter()
        .filter(|e| e.id.starts_with("ff-"))
        .cloned()
        .collect();
    let saved_is_current = saved.iter().any(|e| e.timestamp_ms > now);
    let ff_fresh = saved_is_current && within(previous.ff_fetched_ms, now, FF_REFRESH_MS);
    let ff_waiting = !ff_fresh && within(previous.ff_tried_ms, now, FF_RETRY_MS);
    let ff_requested = !ff_fresh && !ff_waiting;

    let ff_task = async {
        if ff_fresh {
            return Ok(saved.clone());
        }
        if ff_waiting {
            return Err("ForexFactory was asked moments ago".to_string());
        }
        let events = fetch_forexfactory(client).await?;
        if events.is_empty() {
            return Err("ForexFactory returned no events".to_string());
        }
        // Keep results already received in case TradingView is down right now
        Ok(events
            .into_iter()
            .map(|mut e| {
                if let Some(old) = saved.iter().find(|o| o.id == e.id) {
                    e.actual = old.actual.clone();
                    e.actual_status = old.actual_status.clone();
                }
                e
            })
            .collect())
    };
    let (ff, tv) = tokio::join!(ff_task, fetch_tradingview(client));

    let ff_tried_ms = if ff_requested { now } else { previous.ff_tried_ms };
    let ff_fetched_ms = if ff_requested && ff.is_ok() { now } else { previous.ff_fetched_ms };

    let ff = match ff {
        Err(_) if saved_is_current => Ok(saved.clone()),
        other => other,
    };
    let snapshot = |events, provider: &str, error: Option<&str>| CalendarSnapshot {
        events,
        provider: provider.into(),
        updated_at: Utc::now().to_rfc3339(),
        error: error.map(Into::into),
        ff_fetched_ms,
        ff_tried_ms,
    };

    match (ff, tv) {
        (Ok(ff), Ok(tv)) => Ok(snapshot(merge_events(ff, &tv), "ForexFactory", None)),
        (Ok(ff), Err(_)) => Ok(snapshot(
            ff,
            "ForexFactory",
            Some("Live results are unavailable right now. Actual values may be missing."),
        )),
        (Err(_), Ok(tv)) if !tv.is_empty() => Ok(snapshot(
            tv,
            "TradingView",
            Some("ForexFactory is unavailable. Showing TradingView events and impact levels."),
        )),
        (Err(e), _) => Err(e),
    }
}

async fn fetch_tradingview(client: &reqwest::Client) -> Result<Vec<EconomicEvent>, String> {
    let now = Utc::now();
    let from = (now - Duration::days(7)).format("%Y-%m-%dT%H:%M:%S.000Z");
    let to = (now + Duration::days(7)).format("%Y-%m-%dT%H:%M:%S.000Z");
    let url = format!(
        "https://economic-calendar.tradingview.com/events?from={}&to={}&countries=US,EU,GB,JP,TR,AU,CA,CH,CN,NZ,DE,FR,IT,ES",
        from, to
    );

    let resp = client
        .get(&url)
        .header("Origin", "https://www.tradingview.com")
        .header("Referer", "https://www.tradingview.com/")
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
        )
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }

    let payload: TvResponse = resp.json().await.map_err(|e| e.to_string())?;
    let raw_events = payload.result.unwrap_or_default();

    let mut events = Vec::with_capacity(raw_events.len());
    for item in raw_events {
        let Some(title) = item.title.filter(|t| !t.trim().is_empty()) else {
            continue;
        };
        let Some(date_str) = item.date else {
            continue;
        };
        let Ok(parsed_dt) = DateTime::parse_from_rfc3339(&date_str) else {
            continue;
        };
        let utc_dt = parsed_dt.with_timezone(&Utc);
        let country = item.country.unwrap_or_else(|| "US".into()).to_ascii_uppercase();
        let currency = item
            .currency
            .filter(|c| !c.trim().is_empty())
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or_else(|| country_to_currency(&country));

        let impact = match item.importance.unwrap_or(-1) {
            1 => "high",
            0 => "medium",
            _ => "low",
        }
        .to_string();

        let scale = item.scale.as_deref();
        let unit = item.unit.as_deref();

        let actual = item.actual.map(|v| format_number(v, scale, unit));
        let forecast = item.forecast.map(|v| format_number(v, scale, unit));
        let previous = item.previous.map(|v| format_number(v, scale, unit));
        let actual_status = compute_actual_status(&title, item.actual, item.forecast);

        let id = item
            .id
            .unwrap_or_else(|| format!("tv-{}-{}-{}", currency, utc_dt.timestamp(), title));

        events.push(EconomicEvent {
            id,
            title,
            country,
            currency,
            date: utc_dt.to_rfc3339(),
            timestamp_ms: utc_dt.timestamp_millis(),
            impact,
            actual,
            forecast,
            previous,
            actual_status,
            period: item.period,
            source: item.source,
            comment: item.comment,
        });
    }

    events.sort_by_key(|e| (e.timestamp_ms, impact_rank(&e.impact)));
    Ok(events)
}

/// ForexFactory only gives a currency; euro-area members are named in the title.
fn event_country(title: &str, currency: &str) -> String {
    match (currency, title.split_whitespace().next().unwrap_or("")) {
        ("EUR", "German") => "DE",
        ("EUR", "French") => "FR",
        ("EUR", "Italian") => "IT",
        ("EUR", "Spanish") => "ES",
        ("EUR", _) => "EU",
        ("USD", _) => "US",
        ("GBP", _) => "GB",
        ("JPY", _) => "JP",
        ("AUD", _) => "AU",
        ("CAD", _) => "CA",
        ("CHF", _) => "CH",
        ("CNY", _) => "CN",
        ("NZD", _) => "NZ",
        (other, _) => other,
    }
    .to_string()
}

async fn fetch_forexfactory(client: &reqwest::Client) -> Result<Vec<EconomicEvent>, String> {
    let url = "https://nfs.faireconomy.media/ff_calendar_thisweek.json";
    let resp = client
        .get(url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }

    let raw_events: Vec<FfEvent> = resp.json().await.map_err(|e| e.to_string())?;
    let mut events = Vec::with_capacity(raw_events.len());
    for item in raw_events {
        let Some(title) = item.title.filter(|t| !t.trim().is_empty()) else {
            continue;
        };
        let Some(date_str) = item.date else {
            continue;
        };
        let Ok(parsed_dt) = DateTime::parse_from_rfc3339(&date_str) else {
            continue;
        };
        let utc_dt = parsed_dt.with_timezone(&Utc);
        let currency = item
            .country
            .unwrap_or_else(|| "USD".into())
            .to_ascii_uppercase();
        let impact = match item.impact.unwrap_or_default().to_ascii_lowercase().as_str() {
            "high" => "high",
            "medium" => "medium",
            "holiday" => "holiday",
            _ => "low",
        }
        .to_string();

        events.push(EconomicEvent {
            id: format!("ff-{}-{}-{}", currency, utc_dt.timestamp(), title),
            country: event_country(&title, &currency),
            title,
            currency,
            date: utc_dt.to_rfc3339(),
            timestamp_ms: utc_dt.timestamp_millis(),
            impact,
            actual: None,
            forecast: item.forecast.filter(|s| !s.trim().is_empty()),
            previous: item.previous.filter(|s| !s.trim().is_empty()),
            actual_status: None,
            period: None,
            source: None,
            comment: None,
        });
    }

    events.sort_by_key(|e| (e.timestamp_ms, impact_rank(&e.impact)));
    Ok(events)
}

fn impact_rank(impact: &str) -> u8 {
    match impact {
        "high" => 0,
        "medium" => 1,
        "low" => 2,
        _ => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_economic_numbers() {
        assert_eq!(format_number(4.3, None, Some("%")), "4.3%");
        assert_eq!(format_number(4.0, None, Some("%")), "4%");
        assert_eq!(format_number(-14.013, Some("B"), Some("£")), "-£14.013B");
        assert_eq!(format_number(215.0, Some("K"), None), "215K");
    }

    #[test]
    fn computes_surprise_direction_correctly() {
        assert_eq!(
            compute_actual_status("GDP Growth Rate QoQ", Some(4.3), Some(2.2)),
            Some("better".into())
        );
        assert_eq!(
            compute_actual_status("Unemployment Rate", Some(3.9), Some(4.1)),
            Some("better".into())
        );
        assert_eq!(
            compute_actual_status("Core CPI YoY", Some(3.2), Some(3.0)),
            Some("better".into())
        );
        assert_eq!(
            compute_actual_status("Retail Sales MoM", Some(0.3), Some(0.3)),
            Some("inline".into())
        );
    }

    #[tokio::test]
    async fn live_calendar_fetches_events() {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(12))
            .build()
            .unwrap();
        let snap = fetch_calendar(&client, &CalendarSnapshot::default())
            .await
            .expect("live calendar fetch");
        assert_eq!(snap.provider, "ForexFactory", "{:?}", snap.error);
        for e in &snap.events {
            println!("{} {} {:8} {} | {:?} {:?} {:?} {:?}", e.date, e.country, e.impact, e.title, e.actual, e.forecast, e.previous, e.period);
        }
        assert!(!snap.events.is_empty(), "expected non-empty economic events");
        assert!(snap.events.iter().all(|e| !e.title.is_empty() && !e.currency.is_empty()));
    }

    fn event(title: &str, previous: Option<&str>, actual: Option<&str>) -> EconomicEvent {
        EconomicEvent {
            id: title.into(),
            title: title.into(),
            country: "US".into(),
            currency: "USD".into(),
            date: String::new(),
            timestamp_ms: 0,
            impact: "high".into(),
            actual: actual.map(Into::into),
            forecast: None,
            previous: previous.map(Into::into),
            actual_status: None,
            period: None,
            source: None,
            comment: None,
        }
    }

    #[test]
    fn matches_event_names_across_providers() {
        let tv = vec![
            event("GDP Growth Rate QoQ Final", Some("2.2%"), None),
            event("GDP Price Index QoQ Final", Some("6.1%"), None),
            event("Core PCE Price Index MoM", Some("0.3%"), None),
            event("PCE Price Index MoM", Some("0.3%"), None),
            event("Core PCE Price Index YoY", Some("3.3%"), None),
            event("Durable Goods Orders MoM", Some("0.2%"), None),
            event("Durable Goods Orders Ex Transp MoM", Some("0.5%"), None),
            event("Initial Jobless Claims", Some("181K"), None),
        ];
        let matched = |title: &str, prev: &str| find_match(&event(title, Some(prev), None), &tv).map(|e| e.title.as_str());
        assert_eq!(matched("Final GDP q/q", "4.3%"), Some("GDP Growth Rate QoQ Final"));
        assert_eq!(matched("Final GDP Price Index q/q", "1.9%"), Some("GDP Price Index QoQ Final"));
        assert_eq!(matched("Core PCE Price Index m/m", "0.3%"), Some("Core PCE Price Index MoM"));
        assert_eq!(matched("Core Durable Goods Orders m/m", "0.5%"), Some("Durable Goods Orders Ex Transp MoM"));
        assert_eq!(matched("Unemployment Claims", "181K"), Some("Initial Jobless Claims"));
        // Never guess: unrelated name, even with an equal previous value
        assert_eq!(matched("Factory Orders m/m", "0.3%"), None);
    }

    #[test]
    fn merge_keeps_forexfactory_list_and_impact() {
        let mut ff = event("Personal Spending m/m", Some("0.3%"), None);
        ff.impact = "low".into();
        ff.forecast = Some("0.3%".into());
        let tv = vec![
            event("Personal Spending MoM", Some("0.3%"), Some("0.5%")),
            event("USDA Pork Net Export Sales", Some("23.9K"), None),
        ];
        let merged = merge_events(vec![ff], &tv);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].impact, "low");
        assert_eq!(merged[0].actual.as_deref(), Some("0.5%"));
        assert_eq!(merged[0].actual_status.as_deref(), Some("better"));
    }

    #[test]
    fn old_cache_without_request_times_still_loads() {
        let raw = r#"{"events":[],"provider":"ForexFactory","updated_at":"","error":null}"#;
        let snap: CalendarSnapshot = serde_json::from_str(raw).unwrap();
        assert_eq!((snap.ff_fetched_ms, snap.ff_tried_ms), (0, 0));
        assert!(!within(snap.ff_tried_ms, 1_700_000_000_000, FF_RETRY_MS));
        assert!(within(1_000, 2_000, 5_000));
        assert!(!within(9_000, 2_000, 5_000), "a clock set back must not block requests");
    }

    #[test]
    fn parses_displayed_values() {
        assert_eq!(parse_value("-0.4%"), Some(-0.4));
        assert!(same_value(Some("1.68M"), Some("1680K")));
        assert_eq!(parse_value("4.12|2.5"), None);
    }
}
