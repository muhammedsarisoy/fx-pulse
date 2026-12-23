mod calendar;
mod config;
mod earnings;
mod financialjuice;
mod notifier;
mod window;
mod x_fetcher;

use calendar::{CalendarSnapshot, fetch_calendar, load_calendar_cache, save_calendar_cache};
use config::{AppConfig, XAccountConfig, load_config, sanitize_handle, save_config};
use serde::Serialize;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex as StdMutex;
use std::time::Duration;
use tauri::menu::CheckMenuItem;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_opener::OpenerExt;
use tokio::sync::{Mutex, RwLock};
use x_fetcher::{FeedSnapshot, check_x_auth, clear_x_cookies, fetch_tweets, load_feed_cache, save_feed_cache};

/// Passed by the Windows startup entry so the popup stays in the tray after sign-in
const HIDDEN_ARG: &str = "--hidden";

pub struct AppState {
    pub config: RwLock<AppConfig>,
    pub calendar: RwLock<CalendarSnapshot>,
    pub feed: RwLock<FeedSnapshot>,
    pub http_client: reqwest::Client,
    pub x_fetch_lock: Mutex<()>,
    pub notified_ids: StdMutex<HashSet<String>>,
    pub pinned_flag: AtomicBool,
    pub last_show_ms: AtomicU64,
    pub last_blur_hide_ms: AtomicU64,
    pub tray_pin_item: StdMutex<Option<CheckMenuItem<tauri::Wry>>>,
}

#[derive(Serialize)]
struct InitialState {
    config: AppConfig,
    calendar: CalendarSnapshot,
    feed: FeedSnapshot,
}

#[tauri::command]
async fn get_initial_state(state: State<'_, AppState>) -> Result<InitialState, String> {
    let config = state.config.read().await.clone();
    let calendar = state.calendar.read().await.clone();
    let feed = state.feed.read().await.clone();
    Ok(InitialState {
        config,
        calendar,
        feed,
    })
}

#[tauri::command]
async fn get_config(state: State<'_, AppState>) -> Result<AppConfig, String> {
    Ok(state.config.read().await.clone())
}

#[tauri::command]
async fn update_config(
    app: AppHandle,
    state: State<'_, AppState>,
    new_config: AppConfig,
) -> Result<AppConfig, String> {
    let mut sanitized = new_config;
    sanitized.x_refresh_secs = sanitized.x_refresh_secs.clamp(45, 600);
    sanitized.calendar_refresh_secs = sanitized.calendar_refresh_secs.clamp(60, 900);
    sanitized.notify_minutes_before = sanitized.notify_minutes_before.clamp(1, 120);

    save_config(&app, &sanitized)?;
    state.pinned_flag.store(sanitized.pinned, Ordering::Relaxed);
    {
        let mut guard = state.config.write().await;
        *guard = sanitized.clone();
    }

    if let Ok(pin_guard) = state.tray_pin_item.lock() {
        if let Some(pin_item) = pin_guard.as_ref() {
            let _ = pin_item.set_checked(sanitized.pinned);
        }
    }

    Ok(sanitized)
}

#[tauri::command]
async fn add_x_account(
    app: AppHandle,
    state: State<'_, AppState>,
    handle: String,
) -> Result<AppConfig, String> {
    let Some(clean) = sanitize_handle(&handle) else {
        return Err("Invalid X username. Use only letters, numbers and _.".into());
    };

    let updated = {
        let mut cfg = state.config.write().await;
        if !cfg
            .x_accounts
            .iter()
            .any(|a| a.handle.eq_ignore_ascii_case(&clean))
        {
            cfg.x_accounts.push(XAccountConfig {
                handle: clean,
                enabled: true,
                label: None,
            });
            save_config(&app, &cfg)?;
        }
        cfg.clone()
    };

    Ok(updated)
}

#[tauri::command]
async fn remove_x_account(
    app: AppHandle,
    state: State<'_, AppState>,
    handle: String,
) -> Result<AppConfig, String> {
    let updated = {
        let mut cfg = state.config.write().await;
        cfg.x_accounts
            .retain(|a| !a.handle.eq_ignore_ascii_case(&handle));
        save_config(&app, &cfg)?;
        cfg.clone()
    };
    Ok(updated)
}

#[tauri::command]
async fn toggle_x_account(
    app: AppHandle,
    state: State<'_, AppState>,
    handle: String,
    enabled: bool,
) -> Result<AppConfig, String> {
    let updated = {
        let mut cfg = state.config.write().await;
        for acct in &mut cfg.x_accounts {
            if acct.handle.eq_ignore_ascii_case(&handle) {
                acct.enabled = enabled;
            }
        }
        save_config(&app, &cfg)?;
        cfg.clone()
    };
    Ok(updated)
}

#[tauri::command]
async fn toggle_pin(app: AppHandle, state: State<'_, AppState>) -> Result<bool, String> {
    let new_pinned = {
        let mut cfg = state.config.write().await;
        cfg.pinned = !cfg.pinned;
        state.pinned_flag.store(cfg.pinned, Ordering::Relaxed);
        save_config(&app, &cfg)?;
        cfg.pinned
    };
    if let Ok(pin_guard) = state.tray_pin_item.lock() {
        if let Some(pin_item) = pin_guard.as_ref() {
            let _ = pin_item.set_checked(new_pinned);
        }
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_always_on_top(true);
    }
    Ok(new_pinned)
}

#[tauri::command]
fn hide_popup(app: AppHandle) {
    window::hide_main_window(&app);
}

#[tauri::command]
fn dock_popup(app: AppHandle) {
    window::show_main_window(&app, true);
}

// Must stay async: creating a window from a sync command deadlocks WebView2 on Windows.
#[tauri::command]
async fn open_x_login(app: AppHandle) -> Result<(), String> {
    x_fetcher::open_login_window(&app)
}

#[tauri::command]
async fn logout_x(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    clear_x_cookies(&app).await?;
    let snap = FeedSnapshot {
        tweets: Vec::new(),
        updated_at: chrono::Utc::now().to_rfc3339(),
        logged_in: false,
        syncing: false,
        mode_used: String::new(),
        error: None,
    };
    save_feed_cache(&app, &snap);
    {
        let mut guard = state.feed.write().await;
        *guard = snap.clone();
    }
    let _ = app.emit("feed-updated", &snap);
    Ok(())
}

#[tauri::command]
async fn refresh_calendar(app: AppHandle) -> Result<(), String> {
    refresh_calendar_inner(app).await;
    Ok(())
}

#[tauri::command]
async fn refresh_x_feed(app: AppHandle) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        refresh_x_feed_inner(handle).await;
    });
    Ok(())
}

#[tauri::command]
async fn refresh_all(app: AppHandle) -> Result<(), String> {
    trigger_full_refresh(app).await;
    Ok(())
}

#[tauri::command]
async fn get_earnings(state: State<'_, AppState>) -> Result<earnings::EarningsSnapshot, String> {
    earnings::fetch_earnings(&state.http_client).await.map_err(|err| {
        eprintln!("earnings refresh failed: {err}");
        "Couldn't load earnings. Check your connection and refresh.".into()
    })
}

#[tauri::command]
fn get_autostart(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_autostart(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let autostart = app.autolaunch();
    if enabled { autostart.enable() } else { autostart.disable() }.map_err(|e| e.to_string())?;
    autostart.is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn test_notification(app: AppHandle) -> Result<(), String> {
    notifier::send_test_notification(&app)
}

#[tauri::command]
fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only http/https links can be opened".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

pub async fn refresh_calendar_inner(app: AppHandle) {
    let state = app.state::<AppState>();
    let previous = state.calendar.read().await.clone();
    match fetch_calendar(&state.http_client, &previous).await {
        Ok(snap) => {
            save_calendar_cache(&app, &snap);
            {
                let mut guard = state.calendar.write().await;
                *guard = snap.clone();
            }
            let _ = app.emit("calendar-updated", &snap);

            let cfg = state.config.read().await.clone();
            if let Ok(mut notified) = state.notified_ids.lock() {
                notifier::check_and_notify(&app, &cfg, &snap.events, &mut notified);
            }
        }
        Err(err) => {
            eprintln!("calendar refresh failed: {err}");
            let mut snap = previous;
            snap.error = Some("Couldn't update the calendar. Check your connection and refresh.".into());
            {
                let mut guard = state.calendar.write().await;
                *guard = snap.clone();
            }
            let _ = app.emit("calendar-updated", &snap);
        }
    }
}

pub async fn refresh_x_feed_inner(app: AppHandle) {
    let state = app.state::<AppState>();
    let Ok(_lock) = state.x_fetch_lock.try_lock() else {
        return;
    };

    loop {
        let (accounts, mode) = {
            let cfg = state.config.read().await;
            (cfg.x_accounts.clone(), cfg.x_fetch_mode.clone())
        };

        // Emit syncing indicator preserving existing tweets
        {
            let mut guard = state.feed.write().await;
            guard.syncing = true;
            guard.error = None;
            let _ = app.emit("feed-updated", &*guard);
        }

        let previous = state.feed.read().await.tweets.clone();
        let mut snap = fetch_tweets(&app, &accounts, &mode, &previous).await;

        // Keep cached tweets if a transient error occurred while logged in
        if snap.logged_in && snap.tweets.is_empty() && snap.error.is_some() {
            let prev = state.feed.read().await.clone();
            if !prev.tweets.is_empty() {
                snap.tweets = prev.tweets;
            }
        }

        save_feed_cache(&app, &snap);
        {
            let mut guard = state.feed.write().await;
            *guard = snap.clone();
        }
        let _ = app.emit("feed-updated", &snap);

        // Accounts added or removed during this refresh are picked up right away
        if !snap.logged_in || state.config.read().await.x_accounts == accounts {
            break;
        }
    }
}

pub async fn trigger_full_refresh(app: AppHandle) {
    let app_cal = app.clone();
    let app_x = app.clone();
    let cal_task = tauri::async_runtime::spawn(async move {
        refresh_calendar_inner(app_cal).await;
    });
    let x_task = tauri::async_runtime::spawn(async move {
        refresh_x_feed_inner(app_x).await;
    });
    let _ = tokio::join!(cal_task, x_task);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be the first plugin: a second launch only brings up the running window
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            window::show_main_window(app, false);
        }))
        .plugin(tauri_plugin_autostart::Builder::new().arg(HIDDEN_ARG).build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let mut cfg = load_config(&handle);
            if !cfg!(debug_assertions) && !cfg.autostart_initialized && handle.autolaunch().enable().is_ok() {
                cfg.autostart_initialized = true;
                let _ = save_config(&handle, &cfg);
            }
            let cached_cal = load_calendar_cache(&handle);
            let cached_feed = load_feed_cache(&handle);

            let http_client = reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .expect("failed to create HTTP client");

            let initial_pinned = cfg.pinned;
            let known_releases = notifier::known_releases(&cached_cal.events);
            let state = AppState {
                config: RwLock::new(cfg),
                calendar: RwLock::new(cached_cal),
                feed: RwLock::new(cached_feed),
                http_client,
                x_fetch_lock: Mutex::new(()),
                notified_ids: StdMutex::new(known_releases),
                pinned_flag: AtomicBool::new(initial_pinned),
                last_show_ms: AtomicU64::new(window::now_ms()),
                last_blur_hide_ms: AtomicU64::new(0),
                tray_pin_item: StdMutex::new(None),
            };
            app.manage(state);

            // System Tray & Global Shortcut (Ctrl+Shift+F)
            if let Ok(pin_item) = window::setup_tray(&handle, initial_pinned) {
                if let Ok(mut guard) = handle.state::<AppState>().tray_pin_item.lock() {
                    *guard = Some(pin_item);
                }
            }
            window::setup_global_shortcut(&handle);

            // Position popup at bottom-right above Windows taskbar and configure auto-hide on focus loss
            if let Some(main_win) = app.get_webview_window("main") {
                window::dock_bottom_right(&main_win);
                let _ = main_win.set_always_on_top(true);
                if !std::env::args().any(|a| a == HIDDEN_ARG) {
                    let _ = main_win.show();
                    let _ = main_win.set_focus();
                }

                let win_app = handle.clone();
                main_win.on_window_event(move |event| match event {
                    WindowEvent::Focused(false) => {
                        let is_login_open = win_app.get_webview_window("x-login").is_some();
                        if is_login_open {
                            return;
                        }
                        let state = win_app.state::<AppState>();
                        // Ignore spurious blur events right after startup or show
                        let shown_at = state.last_show_ms.load(Ordering::Relaxed);
                        if window::now_ms().saturating_sub(shown_at) < 2500 {
                            return;
                        }
                        let pinned = state.pinned_flag.load(Ordering::Relaxed);
                        if !pinned {
                            state
                                .last_blur_hide_ms
                                .store(window::now_ms(), Ordering::Relaxed);
                            if let Some(w) = win_app.get_webview_window("main") {
                                let _ = w.hide();
                            }
                        }
                    }
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        window::hide_main_window(&win_app);
                    }
                    _ => {}
                });
            }

            // Background Loop 1: Economic Calendar Refresh
            let cal_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                refresh_calendar_inner(cal_handle.clone()).await;
                loop {
                    let secs = {
                        let state = cal_handle.state::<AppState>();
                        let cfg = state.config.read().await.clone();
                        let calendar = state.calendar.read().await;
                        // Look for a just-released result more often so its notification is timely
                        if notifier::awaiting_release(&cfg, &calendar.events, window::now_ms() as i64) {
                            20
                        } else {
                            cfg.calendar_refresh_secs
                        }
                    };
                    tokio::time::sleep(Duration::from_secs(secs)).await;
                    refresh_calendar_inner(cal_handle.clone()).await;
                }
            });

            // Background Loop 2: High-Impact Pre-Release Windows Toast Notifier (checks every 20s)
            let notif_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(6)).await;
                loop {
                    {
                        let state = notif_handle.state::<AppState>();
                        let cfg = state.config.read().await.clone();
                        let events = state.calendar.read().await.events.clone();
                        if let Ok(mut notified) = state.notified_ids.lock() {
                            notifier::check_and_notify(&notif_handle, &cfg, &events, &mut notified);
                        };
                    }
                    tokio::time::sleep(Duration::from_secs(20)).await;
                }
            });

            // Background Loop 3: X Session Check + Multi-Account Feed Auto-Sync
            let x_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                // Short delay so main WebView2 finishes initializing before checking cookies
                tokio::time::sleep(Duration::from_millis(1200)).await;
                let logged_in = check_x_auth(&x_handle).await;
                {
                    let state = x_handle.state::<AppState>();
                    let mut guard = state.feed.write().await;
                    guard.logged_in = logged_in;
                    let _ = x_handle.emit("feed-updated", &*guard);
                }
                if logged_in {
                    refresh_x_feed_inner(x_handle.clone()).await;
                }

                loop {
                    let secs = {
                        let state = x_handle.state::<AppState>();
                        let guard = state.config.read().await;
                        guard.x_refresh_secs
                    };
                    tokio::time::sleep(Duration::from_secs(secs)).await;
                    if check_x_auth(&x_handle).await {
                        refresh_x_feed_inner(x_handle.clone()).await;
                    }
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_initial_state,
            get_config,
            update_config,
            add_x_account,
            remove_x_account,
            toggle_x_account,
            toggle_pin,
            hide_popup,
            dock_popup,
            open_x_login,
            logout_x,
            refresh_calendar,
            refresh_x_feed,
            refresh_all,
            get_earnings,
            get_autostart,
            set_autostart,
            test_notification,
            open_external_url
        ])
        .run(tauri::generate_context!())
        .expect("error while running FX Pulse");
}
