use crate::config::{app_data_path, XAccountConfig};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tokio::sync::oneshot;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tweet {
    pub id: String,
    pub handle: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub text: String,
    pub timestamp: String,
    pub url: String,
    #[serde(default)]
    pub media_urls: Vec<String>,
    #[serde(default)]
    pub is_repost: bool,
    pub social_context: Option<String>,
    pub quote_author: Option<String>,
    pub quote_text: Option<String>,
    pub likes: Option<String>,
    pub reposts: Option<String>,
    pub replies: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedSnapshot {
    pub tweets: Vec<Tweet>,
    pub updated_at: String,
    pub logged_in: bool,
    pub syncing: bool,
    pub mode_used: String,
    pub error: Option<String>,
}

impl Default for FeedSnapshot {
    fn default() -> Self {
        Self {
            tweets: Vec::new(),
            updated_at: String::new(),
            logged_in: false,
            syncing: false,
            mode_used: String::new(),
            error: None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct PageProbe {
    href: String,
    tweet_count: usize,
    empty_state: bool,
    login_wall: bool,
    rate_limited: bool,
}

fn cache_path(app: &AppHandle) -> PathBuf {
    app_data_path(app).join("tweets_cache.json")
}

pub fn load_feed_cache(app: &AppHandle) -> FeedSnapshot {
    if let Ok(raw) = fs::read_to_string(cache_path(app)) {
        if let Ok(mut snap) = serde_json::from_str::<FeedSnapshot>(&raw) {
            snap.syncing = false;
            return snap;
        }
    }
    FeedSnapshot::default()
}

pub fn save_feed_cache(app: &AppHandle, snap: &FeedSnapshot) {
    if let Ok(json) = serde_json::to_string(snap) {
        let _ = fs::write(cache_path(app), json);
    }
}

#[cfg(target_os = "windows")]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
pub async fn check_x_auth(app: &AppHandle) -> bool {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_2;
    use webview2_com::{take_pwstr, GetCookiesCompletedHandler};
    use windows::core::{Interface, PCWSTR, PWSTR};

    let Some(win) = app
        .get_webview_window("x-worker")
        .or_else(|| app.get_webview_window("main"))
    else {
        return false;
    };

    let (tx, rx) = oneshot::channel::<bool>();
    let tx_cell = Arc::new(std::sync::Mutex::new(Some(tx)));

    let res = win.with_webview(move |wv| unsafe {
        let send_result = |cell: &Arc<std::sync::Mutex<Option<oneshot::Sender<bool>>>>, val: bool| {
            if let Ok(mut guard) = cell.lock() {
                if let Some(sender) = guard.take() {
                    let _ = sender.send(val);
                }
            }
        };

        let Ok(core) = wv.controller().CoreWebView2() else {
            send_result(&tx_cell, false);
            return;
        };
        let Ok(core2) = core.cast::<ICoreWebView2_2>() else {
            send_result(&tx_cell, false);
            return;
        };
        let Ok(manager) = core2.CookieManager() else {
            send_result(&tx_cell, false);
            return;
        };

        let uri = to_wide_null("https://x.com");
        let cb_cell = Arc::clone(&tx_cell);
        let handler = GetCookiesCompletedHandler::create(Box::new(move |hr, list| {
            let mut has_auth = false;
            if hr.is_ok() {
                if let Some(cookie_list) = list {
                    let mut count = 0u32;
                    if cookie_list.Count(&mut count).is_ok() {
                        for i in 0..count {
                            if let Ok(cookie) = cookie_list.GetValueAtIndex(i) {
                                let mut name_pw = PWSTR::null();
                                let mut val_pw = PWSTR::null();
                                if cookie.Name(&mut name_pw).is_ok()
                                    && cookie.Value(&mut val_pw).is_ok()
                                {
                                    let name = take_pwstr(name_pw);
                                    let val = take_pwstr(val_pw);
                                    if name == "auth_token" && !val.trim().is_empty() {
                                        has_auth = true;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            send_result(&cb_cell, has_auth);
            Ok(())
        }));

        if manager
            .GetCookies(PCWSTR(uri.as_ptr()), &handler)
            .is_err()
        {
            send_result(&tx_cell, false);
        }
    });

    if res.is_err() {
        return false;
    }

    tokio::time::timeout(Duration::from_secs(4), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or(false)
}

#[cfg(not(target_os = "windows"))]
pub async fn check_x_auth(_app: &AppHandle) -> bool {
    false
}

#[cfg(target_os = "windows")]
pub async fn clear_x_cookies(app: &AppHandle) -> Result<(), String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_2;
    use webview2_com::GetCookiesCompletedHandler;
    use windows::core::{Interface, PCWSTR};

    let Some(win) = app
        .get_webview_window("x-worker")
        .or_else(|| app.get_webview_window("main"))
    else {
        return Err("WebView window not found".into());
    };

    for domain in ["https://x.com", "https://twitter.com"] {
        let (tx, rx) = oneshot::channel::<()>();
        let tx_cell = Arc::new(std::sync::Mutex::new(Some(tx)));
        let domain_str = domain.to_string();

        let _ = win.with_webview(move |wv| unsafe {
            let finish = |cell: &Arc<std::sync::Mutex<Option<oneshot::Sender<()>>>>| {
                if let Ok(mut guard) = cell.lock() {
                    if let Some(sender) = guard.take() {
                        let _ = sender.send(());
                    }
                }
            };

            let Ok(core) = wv.controller().CoreWebView2() else {
                finish(&tx_cell);
                return;
            };
            let Ok(core2) = core.cast::<ICoreWebView2_2>() else {
                finish(&tx_cell);
                return;
            };
            let Ok(manager) = core2.CookieManager() else {
                finish(&tx_cell);
                return;
            };

            let manager_clone = manager.clone();
            let uri = to_wide_null(&domain_str);
            let cb_cell = Arc::clone(&tx_cell);
            let handler = GetCookiesCompletedHandler::create(Box::new(move |hr, list| {
                if hr.is_ok() {
                    if let Some(cookie_list) = list {
                        let mut count = 0u32;
                        if cookie_list.Count(&mut count).is_ok() {
                            for i in 0..count {
                                if let Ok(cookie) = cookie_list.GetValueAtIndex(i) {
                                    let _ = manager_clone.DeleteCookie(&cookie);
                                }
                            }
                        }
                    }
                }
                finish(&cb_cell);
                Ok(())
            }));

            if manager.GetCookies(PCWSTR(uri.as_ptr()), &handler).is_err() {
                finish(&tx_cell);
            }
        });

        let _ = tokio::time::timeout(Duration::from_secs(4), rx).await;
    }

    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub async fn clear_x_cookies(_app: &AppHandle) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "windows")]
async fn eval_js_json(win: &WebviewWindow, script: &str) -> Result<String, String> {
    use webview2_com::ExecuteScriptCompletedHandler;
    use windows::core::PCWSTR;

    let (tx, rx) = oneshot::channel::<Result<String, String>>();
    let tx_cell = Arc::new(std::sync::Mutex::new(Some(tx)));
    let script_owned = script.to_string();

    win.with_webview(move |wv| unsafe {
        let send = |cell: &Arc<std::sync::Mutex<Option<oneshot::Sender<Result<String, String>>>>>, res: Result<String, String>| {
            if let Ok(mut guard) = cell.lock() {
                if let Some(sender) = guard.take() {
                    let _ = sender.send(res);
                }
            }
        };

        let Ok(core) = wv.controller().CoreWebView2() else {
            send(&tx_cell, Err("CoreWebView2 is unavailable".into()));
            return;
        };

        let wide = to_wide_null(&script_owned);
        let cb_cell = Arc::clone(&tx_cell);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, result_str| {
            match hr {
                Ok(()) => send(&cb_cell, Ok(result_str)),
                Err(e) => send(&cb_cell, Err(e.to_string())),
            }
            Ok(())
        }));

        if let Err(e) = core.ExecuteScript(PCWSTR(wide.as_ptr()), &handler) {
            send(&tx_cell, Err(e.to_string()));
        }
    })
    .map_err(|e| e.to_string())?;

    tokio::time::timeout(Duration::from_secs(10), rx)
        .await
        .map_err(|_| "WebView script timed out".to_string())?
        .map_err(|_| "WebView script channel closed".to_string())?
}

#[cfg(not(target_os = "windows"))]
async fn eval_js_json(_win: &WebviewWindow, _script: &str) -> Result<String, String> {
    Err("Only Windows WebView2 is supported".into())
}

#[cfg(target_os = "windows")]
fn mute_worker_audio(win: &WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
    use windows::core::Interface;

    let _ = win.with_webview(|wv| unsafe {
        if let Ok(core) = wv.controller().CoreWebView2() {
            if let Ok(core8) = core.cast::<ICoreWebView2_8>() {
                let _ = core8.SetIsMuted(true);
            }
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn mute_worker_audio(_win: &WebviewWindow) {}

fn ensure_worker_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    if let Some(existing) = app.get_webview_window("x-worker") {
        mute_worker_audio(&existing);
        return Ok(existing);
    }

    let parsed_url: tauri::Url = "about:blank".parse().map_err(|e| format!("{e}"))?;
    let url = WebviewUrl::External(parsed_url);
    let win = WebviewWindowBuilder::new(app, "x-worker", url)
        .title("FX Pulse Worker")
        .inner_size(1280.0, 1400.0)
        .position(-3200.0, -3200.0)
        .visible(false)
        .skip_taskbar(true)
        .focused(false)
        .build()
        .map_err(|e| format!("Could not open the background X window: {}", e))?;

    mute_worker_audio(&win);
    Ok(win)
}

pub fn open_login_window(app: &AppHandle) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("x-login") {
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let login_url: tauri::Url = "https://x.com/i/flow/login"
        .parse()
        .map_err(|e| format!("{e}"))?;
    let url = WebviewUrl::External(login_url);

    let win = WebviewWindowBuilder::new(app, "x-login", url)
        .title("Log in to X — FX Pulse")
        .inner_size(520.0, 740.0)
        .center()
        .always_on_top(true)
        .build()
        .map_err(|e| format!("Could not open the X login window: {}", e))?;

    let _ = win.set_focus();

    // Background watcher: detect login completion automatically and pull tweets immediately
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        for _ in 0..180 {
            tokio::time::sleep(Duration::from_secs(2)).await;
            if handle.get_webview_window("x-login").is_none() {
                break;
            }
            if check_x_auth(&handle).await {
                // Give X a brief moment to finish redirecting and settling cookies
                tokio::time::sleep(Duration::from_millis(1200)).await;
                if let Some(login_win) = handle.get_webview_window("x-login") {
                    let _ = login_win.close();
                }
                crate::refresh_x_feed_inner(handle.clone()).await;
                break;
            }
        }
    });

    Ok(())
}

const PROBE_JS: &str = r#"
(() => {
  const href = window.location.href || "";
  const tweets = document.querySelectorAll('[role="article"][data-href*="/status/"], article[data-testid="tweet"]').length;
  const empty = !!document.querySelector('[data-testid="emptyState"]');
  const bodyText = (document.body && document.body.innerText) ? document.body.innerText.slice(0, 600) : "";
  const rateLimited = /something went wrong|rate limit|try reloading/i.test(bodyText) && tweets === 0;
  const loginWall = href.includes('/i/flow/login') || href.includes('/i/jf/onboarding') || href.includes('/login');
  return {
    href,
    tweet_count: tweets,
    empty_state: empty,
    login_wall: loginWall,
    rate_limited: rateLimited
  };
})()
"#;

// X serves two layouts: the current one marks posts with role="article" + data-href and
// names their parts by id suffix (-author, -text, ...); the older one uses data-testid.
const EXTRACT_TWEETS_JS: &str = r#"
(() => {
  const posts = document.querySelectorAll('[role="article"][data-href*="/status/"], article[data-testid="tweet"]');
  const results = [];
  const seen = new Set();
  const textOf = (el) => (el ? el.innerText.trim() : '');

  for (const post of posts) {
    try {
      if (post.parentElement && post.parentElement.closest('[role="article"][data-href], article[data-testid="tweet"]')) continue;
      const isAd = Array.from(post.querySelectorAll('span')).some((s) => /^(Ad|Promoted)$/.test((s.textContent || '').trim()));
      if (isAd) continue;

      const oldTime = post.querySelector('time[datetime]');
      const oldLink = oldTime && oldTime.closest('a[href*="/status/"]');
      const path = post.getAttribute('data-href') || (oldLink && oldLink.getAttribute('href')) || '';
      const match = path.match(/^\/([^\/]+)\/status\/(\d+)/);
      if (!match || seen.has(match[2])) continue;
      const [, handle, id] = match;
      seen.add(id);

      // Post ids contain their creation time in milliseconds
      const timestamp = new Date(Number((BigInt(id) >> 22n) + 1288834974657n)).toISOString();

      // Parts of this post are listed in aria-labelledby, which keeps quoted posts apart
      const ownIds = (post.getAttribute('aria-labelledby') || '').split(/\s+/);
      const part = (name) => {
        const own = ownIds.find((x) => x.endsWith('-' + name));
        return own ? document.getElementById(own) : null;
      };
      const oldTexts = post.querySelectorAll('[data-testid="tweetText"]');
      const textEl = part('text') || oldTexts[0];
      const authorEl = part('author') || post.querySelector('[data-testid="User-Name"]');
      const socialContext = textOf(part('social') || post.querySelector('[data-testid="socialContext"]')) || null;
      const nameEl = authorEl && (authorEl.querySelector('a [dir="auto"]') || authorEl.querySelector('a span span'));

      const others = (suffix) => Array.from(post.querySelectorAll('[id$="-' + suffix + '"]')).filter((el) => !ownIds.includes(el.id));
      const quoteTextEl = others('text')[0] || oldTexts[1];
      const quoteText = textOf(quoteTextEl) || null;
      let quoteAuthor = null;
      if (quoteText) {
        const card = quoteTextEl.closest('[role="link"]');
        const el = others('author')[0] || (card && card.querySelector('[data-testid="User-Name"]'));
        quoteAuthor = textOf(el).replace(/\s+/g, ' ') || null;
      }

      const avatar = post.querySelector('img[src*="/profile_images/"]');
      const mediaUrls = Array.from(post.querySelectorAll('img[src*="pbs.twimg.com/"]'))
        .map((img) => img.getAttribute('src'))
        .filter((src) => /\/(media|ext_tw_video_thumb|amplify_video_thumb|tweet_video_thumb)\//.test(src));

      const count = (name) =>
        textOf(post.querySelector('[data-engagement-action="' + name + '"], [data-testid="' + name + '"]')) || null;

      results.push({
        id,
        handle,
        display_name: textOf(nameEl) || handle,
        avatar_url: avatar ? avatar.getAttribute('src') : null,
        text: textOf(textEl) || (quoteText ? '(Quote post)' : '(Media post)'),
        timestamp,
        url: `https://x.com/${handle}/status/${id}`,
        media_urls: Array.from(new Set(mediaUrls)).slice(0, 4),
        is_repost: /repost|retweet/i.test(socialContext || ''),
        social_context: socialContext,
        quote_author: quoteAuthor,
        quote_text: quoteText,
        likes: count('like'),
        reposts: count('retweet'),
        replies: count('reply')
      });
    } catch (_) {}
  }

  return results;
})()
"#;

const PAGE_TIMEOUT: Duration = Duration::from_secs(18);

async fn extract_tweets(worker: &WebviewWindow) -> Result<Vec<Tweet>, String> {
    let raw = eval_js_json(worker, EXTRACT_TWEETS_JS).await?;
    serde_json::from_str(&raw).map_err(|e| format!("Could not read posts from X: {e}"))
}

async fn navigate_and_extract(
    worker: &WebviewWindow,
    target_url: &str,
    scroll_once: bool,
) -> Result<(Vec<Tweet>, bool), String> {
    let parsed: tauri::Url = target_url
        .parse()
        .map_err(|e| format!("{e}"))?;
    worker.navigate(parsed).map_err(|e| e.to_string())?;

    // Wait for page transition and React render (up to ~14 seconds)
    let mut hit_login_wall = false;
    let mut loaded_count = 0usize;

    let started = std::time::Instant::now();
    for attempt in 0..24 {
        if started.elapsed() > PAGE_TIMEOUT {
            break;
        }
        tokio::time::sleep(Duration::from_millis(650)).await;
        if let Ok(raw) = eval_js_json(worker, PROBE_JS).await {
            if let Ok(probe) = serde_json::from_str::<PageProbe>(&raw) {
                if !probe.href.contains("x.com") && !probe.href.contains("twitter.com") {
                    continue;
                }
                if probe.login_wall {
                    hit_login_wall = true;
                    break;
                }
                if probe.tweet_count > 0 {
                    loaded_count = probe.tweet_count;
                    // Let remaining cards settle for one beat
                    if attempt >= 2 {
                        break;
                    }
                } else if probe.empty_state && attempt >= 4 {
                    break;
                } else if probe.rate_limited && attempt >= 4 {
                    return Err("X is limiting requests. Trying again shortly.".into());
                }
            }
        }
    }

    if hit_login_wall {
        return Ok((Vec::new(), true));
    }

    let mut tweets = extract_tweets(worker).await?;
    if scroll_once && loaded_count > 0 {
        // The list only keeps visible posts in the page, so collect again after each scroll
        for _ in 0..2 {
            let _ = eval_js_json(worker, "window.scrollBy(0, 1300); true").await;
            tokio::time::sleep(Duration::from_millis(1000)).await;
            for tweet in extract_tweets(worker).await? {
                if !tweets.iter().any(|t| t.id == tweet.id) {
                    tweets.push(tweet);
                }
            }
        }
    }
    Ok((tweets, false))
}

/// Newest first, at most 40 per account and 160 in total.
fn newest_posts(mut tweets: Vec<Tweet>) -> Vec<Tweet> {
    tweets.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    let mut per_account: HashMap<String, usize> = HashMap::new();
    tweets.retain(|t| {
        let count = per_account.entry(t.handle.to_ascii_lowercase()).or_default();
        *count += 1;
        *count <= 40
    });
    tweets.truncate(160);
    tweets
}

pub async fn fetch_tweets(
    app: &AppHandle,
    accounts: &[XAccountConfig],
    preferred_mode: &str,
    previous: &[Tweet],
) -> FeedSnapshot {
    let logged_in = check_x_auth(app).await;
    if !logged_in {
        return FeedSnapshot {
            tweets: Vec::new(),
            updated_at: Utc::now().to_rfc3339(),
            logged_in: false,
            syncing: false,
            mode_used: String::new(),
            error: None,
        };
    }

    let enabled_handles: Vec<String> = accounts
        .iter()
        .filter(|a| a.enabled)
        .map(|a| a.handle.clone())
        .collect();
    let (rss_handles, x_handles): (Vec<String>, Vec<String>) = enabled_handles
        .iter()
        .cloned()
        .partition(|h| crate::financialjuice::is_handle(h));

    if enabled_handles.is_empty() {
        return FeedSnapshot {
            tweets: Vec::new(),
            updated_at: Utc::now().to_rfc3339(),
            logged_in: true,
            syncing: false,
            mode_used: String::new(),
            error: Some("No active X accounts. Add one in Settings.".into()),
        };
    }

    let worker = match ensure_worker_window(app) {
        Ok(w) => w,
        Err(e) => {
            return FeedSnapshot {
                tweets: Vec::new(),
                updated_at: Utc::now().to_rfc3339(),
                logged_in: true,
                syncing: false,
                mode_used: String::new(),
                error: Some(e),
            };
        }
    };

    let allowed_set: HashSet<String> = enabled_handles
        .iter()
        .map(|h| h.to_ascii_lowercase())
        .collect();

    let mut collected: HashMap<String, Tweet> = HashMap::new();
    let mut mode_used = if preferred_mode == "profiles" {
        "Profiles".to_string()
    } else {
        "Combined".to_string()
    };
    let mut last_error: Option<String> = None;
    let mut login_expired = false;

    if preferred_mode != "profiles" {
        // Fast combined search mode: up to 8 accounts per query
        for chunk in x_handles.chunks(8) {
            let query = chunk
                .iter()
                .map(|h| format!("from:{}", h))
                .collect::<Vec<_>>()
                .join(" OR ");
            let wrapped = format!("({})", query);
            let encoded = urlencoding::encode(&wrapped);
            let url = format!(
                "https://x.com/search?q={}&src=typed_query&f=live",
                encoded
            );

            match navigate_and_extract(&worker, &url, true).await {
                Ok((tweets, wall)) => {
                    if wall {
                        login_expired = true;
                        break;
                    }
                    for t in tweets {
                        if allowed_set.contains(&t.handle.to_ascii_lowercase()) {
                            collected.insert(t.id.clone(), t);
                        }
                    }
                }
                Err(e) => {
                    last_error = Some(e);
                }
            }
        }
    }

    // Keep earlier posts so a busy account does not push the quieter ones out
    let found_new = !collected.is_empty();
    let has_posts = |handle: &str, collected: &HashMap<String, Tweet>| {
        collected
            .values()
            .chain(previous)
            .any(|t| t.handle.eq_ignore_ascii_case(handle))
    };

    // Visit profiles directly when chosen, when the search found nothing, or for
    // accounts that have no posts in the list yet
    let profiles: Vec<&String> = if preferred_mode == "profiles" || !found_new {
        x_handles.iter().take(12).collect()
    } else {
        x_handles.iter().filter(|h| !has_posts(h, &collected)).take(4).collect()
    };
    if !login_expired {
        if preferred_mode != "profiles" && !found_new {
            mode_used = "Profiles (backup)".to_string();
        }
        for (index, handle) in profiles.into_iter().enumerate() {
            // Nothing readable on several pages in a row: stop instead of loading them all
            if index >= 2 && collected.is_empty() {
                break;
            }
            let url = format!("https://x.com/{}", handle);
            match navigate_and_extract(&worker, &url, false).await {
                Ok((tweets, wall)) => {
                    if wall {
                        login_expired = true;
                        break;
                    }
                    for t in tweets.into_iter().take(10) {
                        // In profile mode include original tweets & reposts made by the account
                        let is_pinned = t
                            .social_context
                            .as_deref()
                            .map(|s| s.to_ascii_lowercase().contains("pinned") || s.to_ascii_lowercase().contains("sabit"))
                            .unwrap_or(false);
                        if !is_pinned || collected.len() < 3 {
                            collected.insert(t.id.clone(), t);
                        }
                    }
                }
                Err(e) => {
                    last_error = Some(e);
                }
            }
        }
    }

    // Park worker on about:blank so X's heavy SPA releases RAM/CPU while idle
    if let Ok(blank) = "about:blank".parse::<tauri::Url>() {
        let _ = worker.navigate(blank);
    }

    if login_expired {
        return FeedSnapshot {
            tweets: Vec::new(),
            updated_at: Utc::now().to_rfc3339(),
            logged_in: false,
            syncing: false,
            mode_used: String::new(),
            error: Some("Your X session has expired. Log in again.".into()),
        };
    }

    if collected.is_empty() && !x_handles.is_empty() && last_error.is_none() {
        last_error = Some("X opened, but no posts could be read. X may have changed its page.".into());
    }

    if !rss_handles.is_empty() {
        let client = &app.state::<crate::AppState>().http_client;
        match crate::financialjuice::fetch_headlines(client).await {
            Ok(posts) => collected.extend(posts.into_iter().map(|t| (t.id.clone(), t))),
            Err(e) => eprintln!("FinancialJuice refresh failed: {e}"), // Earlier headlines stay
        }
    }

    for old in previous {
        // Copies from FinancialJuice's X account would repeat its RSS headlines
        if crate::financialjuice::is_handle(&old.handle) && !old.id.starts_with("fj-") {
            continue;
        }
        if allowed_set.contains(&old.handle.to_ascii_lowercase()) {
            collected.entry(old.id.clone()).or_insert_with(|| old.clone());
        }
    }
    let tweets = newest_posts(collected.into_values().collect());

    FeedSnapshot {
        tweets,
        updated_at: Utc::now().to_rfc3339(),
        logged_in: true,
        syncing: false,
        mode_used,
        error: last_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_account_does_not_push_out_quiet_one() {
        let post = |handle: &str, n: usize| Tweet {
            id: format!("{handle}{n}"),
            handle: handle.into(),
            display_name: handle.into(),
            avatar_url: None,
            text: String::new(),
            timestamp: format!("2026-01-01T00:{:02}:{:02}.000Z", n / 60, n % 60),
            url: String::new(),
            media_urls: Vec::new(),
            is_repost: false,
            social_context: None,
            quote_author: None,
            quote_text: None,
            likes: None,
            reposts: None,
            replies: None,
        };
        let mut all: Vec<Tweet> = (10..300).map(|n| post("busy", n)).collect();
        all.push(post("quiet", 1));
        let kept = newest_posts(all);
        assert_eq!(kept.len(), 41);
        assert_eq!(kept[0].id, "busy299");
        assert_eq!(kept[40].handle, "quiet");
    }
}
