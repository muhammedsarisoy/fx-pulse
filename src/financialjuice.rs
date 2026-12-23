//! FinancialJuice headlines from its public RSS feed. Its X account only repeats a few
//! of them, so the "financialjuice" account in the feed is filled from here instead.

use crate::x_fetcher::Tweet;
use chrono::{DateTime, SecondsFormat, Utc};

pub const HANDLE: &str = "financialjuice";
const FEED_URL: &str = "https://www.financialjuice.com/feed.ashx?xy=rss";

pub fn is_handle(handle: &str) -> bool {
    handle.eq_ignore_ascii_case(HANDLE)
}

fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = xml.split_once(&format!("<{name}>"))?;
    let (value, _) = rest.split_once(&format!("</{name}>"))?;
    Some(value.trim().trim_start_matches("<![CDATA[").trim_end_matches("]]>"))
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn parse_feed(xml: &str) -> Vec<Tweet> {
    xml.split("<item>")
        .skip(1)
        .filter_map(|item| {
            let title = unescape(tag(item, "title")?);
            let url = unescape(tag(item, "link")?);
            let time = DateTime::parse_from_rfc2822(tag(item, "pubDate")?).ok()?;
            let news_id = url.split("/News/").nth(1)?.split('/').next()?;
            Some(Tweet {
                id: format!("fj-{news_id}"),
                handle: HANDLE.into(),
                display_name: "FinancialJuice".into(),
                avatar_url: None,
                text: title.trim_start_matches("FinancialJuice:").trim().into(),
                timestamp: time.with_timezone(&Utc).to_rfc3339_opts(SecondsFormat::Millis, true),
                url,
                media_urls: Vec::new(),
                is_repost: false,
                social_context: None,
                quote_author: None,
                quote_text: None,
                likes: None,
                reposts: None,
                replies: None,
            })
        })
        .collect()
}

pub async fn fetch_headlines(client: &reqwest::Client) -> Result<Vec<Tweet>, String> {
    let xml = client
        .get(FEED_URL)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    Ok(parse_feed(&xml))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rss_items() {
        let xml = "<rss><channel><title>FinancialJuice</title><item><title>FinancialJuice: S&amp;P 500 up</title>\
            <link>https://www.financialjuice.com/News/123/SP-500-up.aspx?xy=rss</link>\
            <pubDate>Wed, 23 Dec 2026 09:17:56 GMT</pubDate></item><item><title>broken</title></item></channel></rss>";
        let posts = parse_feed(xml);
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].id, "fj-123");
        assert_eq!(posts[0].text, "S&P 500 up");
        assert_eq!(posts[0].timestamp, "2026-12-23T09:17:56.000Z");
    }

    #[tokio::test]
    async fn live_financialjuice_fetch() {
        let posts = fetch_headlines(&reqwest::Client::new()).await.expect("live RSS fetch");
        assert!(posts.len() > 10);
    }
}
