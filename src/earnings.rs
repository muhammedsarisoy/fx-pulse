//! US company earnings from TradingView's public stock screener.

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// Wide enough to hold every company's latest and next quarterly report
const PAST_DAYS: i64 = 95;
const FUTURE_DAYS: i64 = 101;
/// Only the most traded technology companies are listed, such as NVDA and MU. Measured in dollars, because share counts
/// would put sub-cent stocks at the top.
const MIN_DAILY_DOLLAR_VOLUME: f64 = 2_000_000_000.0;

/// Technology companies that TradingView files under other sectors (retail, cars, machinery...).
const EXTRA_TECH: [&str; 7] = ["AMZN", "TSLA", "SHOP", "AMAT", "LRCX", "LITE", "SPCX"];

fn is_tech(ticker: &str, sector: &str, industry: &str) -> bool {
    EXTRA_TECH.contains(&ticker)
        || sector == "Technology Services"
        || (sector == "Electronic Technology" && industry != "Aerospace & Defense")
}

#[derive(Debug, Clone, Serialize)]
pub struct EarningsReport {
    pub symbol: String, // "NASDAQ:MU"
    pub ticker: String,
    pub company: String,
    pub dollar_volume: f64, // Average per day over 30 days
    pub timestamp_ms: i64,
    pub session: String, // "before" | "after" | "unknown"
    pub reported: bool,
    pub eps_actual: Option<f64>,
    pub eps_forecast: Option<f64>,
    pub revenue_actual: Option<f64>,
    pub revenue_forecast: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EarningsSnapshot {
    pub reports: Vec<EarningsReport>,
    pub updated_at: String,
}

#[derive(Deserialize)]
struct ScanResponse {
    data: Option<Vec<ScanRow>>,
}

#[derive(Deserialize)]
struct ScanRow {
    s: String,
    d: Vec<Value>,
}

// The order here is the order of values in each row; see `parse_row`.
const COLUMNS: [&str; 16] = [
    "name",
    "description",
    "close",
    "earnings_release_date",
    "earnings_release_time",
    "earnings_per_share_fq",
    "earnings_per_share_forecast_fq",
    "revenue_fq",
    "revenue_forecast_fq",
    "earnings_release_next_date",
    "earnings_release_next_time",
    "earnings_per_share_forecast_next_fq",
    "revenue_forecast_next_fq",
    "average_volume_30d_calc",
    "sector",
    "industry",
];

fn session_name(value: Option<f64>) -> String {
    match value {
        Some(v) if v < 0.0 => "before",
        Some(v) if v > 0.0 => "after",
        _ => "unknown",
    }
    .into()
}

/// A company can appear twice: its latest report and its next scheduled one.
fn parse_row(row: &ScanRow, from: i64, to: i64) -> Vec<EarningsReport> {
    let text = |i: usize| row.d.get(i).and_then(Value::as_str).unwrap_or_default().to_string();
    let number = |i: usize| row.d.get(i).and_then(Value::as_f64);
    let in_range = |i: usize| number(i).map(|v| v as i64).filter(|t| (from..=to).contains(t));

    let dollar_volume = number(2).unwrap_or(0.0) * number(13).unwrap_or(0.0);
    if dollar_volume < MIN_DAILY_DOLLAR_VOLUME || !is_tech(&text(0), &text(14), &text(15)) {
        return Vec::new();
    }

    let base = EarningsReport {
        symbol: row.s.clone(),
        ticker: text(0),
        company: text(1),
        dollar_volume,
        timestamp_ms: 0,
        session: String::new(),
        reported: false,
        eps_actual: None,
        eps_forecast: None,
        revenue_actual: None,
        revenue_forecast: None,
    };
    let mut reports = Vec::new();
    if let Some(released) = in_range(3) {
        reports.push(EarningsReport {
            timestamp_ms: released * 1000,
            session: session_name(number(4)),
            reported: true,
            eps_actual: number(5),
            eps_forecast: number(6),
            revenue_actual: number(7),
            revenue_forecast: number(8),
            ..base.clone()
        });
    }
    if let Some(next) = in_range(9) {
        reports.push(EarningsReport {
            timestamp_ms: next * 1000,
            session: session_name(number(10)),
            eps_forecast: number(11),
            revenue_forecast: number(12),
            ..base
        });
    }
    reports
}

pub async fn fetch_earnings(client: &reqwest::Client) -> Result<EarningsSnapshot, String> {
    let now = Utc::now();
    let from = (now - Duration::days(PAST_DAYS)).timestamp();
    let to = (now + Duration::days(FUTURE_DAYS)).timestamp();
    let body = json!({
        "filter": [
            { "left": "earnings_release_date,earnings_release_next_date", "operation": "in_range", "right": [from, to] },
            { "left": "is_primary", "operation": "equal", "right": true }
        ],
        "options": { "lang": "en" },
        "markets": ["america"],
        "symbols": { "query": { "types": ["stock", "dr"] } },
        "columns": COLUMNS,
        "sort": { "sortBy": "market_cap_basic", "sortOrder": "desc" },
        "range": [0, 2000]
    });

    let response = client
        .post("https://scanner.tradingview.com/america/scan")
        .header("Origin", "https://www.tradingview.com")
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .json(&body)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let scan: ScanResponse = response.json().await.map_err(|e| e.to_string())?;

    Ok(EarningsSnapshot {
        reports: scan.data.unwrap_or_default().iter().flat_map(|row| parse_row(row, from, to)).collect(),
        updated_at: Utc::now().to_rfc3339(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_latest_and_next_report() {
        let row = ScanRow {
            s: "NASDAQ:MU".into(),
            d: vec![
                json!("MU"), json!("Micron Technology, Inc."), json!(770.0),
                json!(1000), json!(1), json!(39.93), json!(38.51), json!(63.6e9), json!(62.3e9),
                json!(2000), json!(-1), json!(43.38), Value::Null, json!(38.8e6),
                json!("Electronic Technology"), json!("Semiconductors"),
            ],
        };
        let both = parse_row(&row, 0, 5000);
        assert_eq!(both.len(), 2);
        assert!(both[0].reported && both[0].session == "after" && both[0].eps_actual == Some(39.93));
        assert!(!both[1].reported && both[1].session == "before" && both[1].eps_forecast == Some(43.38));
        assert_eq!(both[1].revenue_forecast, None);
        assert_eq!(parse_row(&row, 1500, 5000).len(), 1);

        let mut penny_stock = row;
        penny_stock.d[2] = json!(0.004);
        penny_stock.d[13] = json!(108.6e6);
        assert!(parse_row(&penny_stock, 0, 5000).is_empty());
    }

    #[test]
    fn keeps_only_technology_companies() {
        assert!(is_tech("NVDA", "Electronic Technology", "Semiconductors"));
        assert!(is_tech("AMZN", "Retail Trade", "Internet Retail"));
        assert!(!is_tech("GE", "Electronic Technology", "Aerospace & Defense"));
        assert!(!is_tech("JPM", "Finance", "Major Banks"));
    }

    #[tokio::test]
    async fn live_earnings_fetch() {
        let snap = fetch_earnings(&reqwest::Client::new()).await.expect("live earnings fetch");
        assert!(!snap.reports.is_empty());
        assert!(snap.reports.iter().any(|r| r.reported && r.eps_actual.is_some()));
    }
}
