use crate::AppState;
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, MenuBuilder, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn dock_bottom_right(window: &WebviewWindow) {
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten());

    let Some(monitor) = monitor else {
        return;
    };

    let work = monitor.work_area();
    let scale = monitor.scale_factor();
    let size = window.outer_size().unwrap_or(tauri::PhysicalSize {
        width: (470.0 * scale) as u32,
        height: (690.0 * scale) as u32,
    });

    let margin = (12.0 * scale).round() as i32;
    let x = work.position.x + (work.size.width as i32) - (size.width as i32) - margin;
    let y = work.position.y + (work.size.height as i32) - (size.height as i32) - margin;

    let _ = window.set_position(PhysicalPosition::new(x.max(work.position.x), y.max(work.position.y)));
}

pub fn show_main_window(app: &AppHandle, force_dock: bool) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let pinned = app
        .try_state::<AppState>()
        .map(|s| s.pinned_flag.load(Ordering::Relaxed))
        .unwrap_or(false);

    if force_dock || !pinned {
        dock_bottom_right(&window);
    }
    if let Some(state) = app.try_state::<AppState>() {
        state.last_show_ms.store(now_ms(), Ordering::Relaxed);
    }
    let _ = window.unminimize();
    let _ = window.set_always_on_top(true);
    let _ = window.show();
    let _ = window.set_focus();
}

pub fn hide_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
}

pub fn toggle_main_window(app: &AppHandle, from_tray_click: bool) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    if from_tray_click {
        if let Some(state) = app.try_state::<AppState>() {
            let last_hide = state.last_blur_hide_ms.load(Ordering::Relaxed);
            if now_ms().saturating_sub(last_hide) < 320 {
                // Popup just auto-hid because the user clicked the tray icon; keep it hidden.
                return;
            }
        }
    }

    let is_visible = window.is_visible().unwrap_or(false);
    if is_visible {
        let _ = window.hide();
    } else {
        show_main_window(app, false);
    }
}

pub fn setup_tray(app: &AppHandle, initial_pinned: bool) -> Result<CheckMenuItem<tauri::Wry>, String> {
    let toggle_item = MenuItemBuilder::with_id("toggle", "Show / hide FX Pulse  (Ctrl+Shift+F)")
        .build(app)
        .map_err(|e| e.to_string())?;
    let pin_item = CheckMenuItem::with_id(app, "pin", "Keep open", true, initial_pinned, None::<&str>)
        .map_err(|e| e.to_string())?;
    let dock_item = MenuItemBuilder::with_id("dock", "Move to bottom right")
        .build(app)
        .map_err(|e| e.to_string())?;
    let sep1 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let refresh_item = MenuItemBuilder::with_id("refresh", "Refresh")
        .build(app)
        .map_err(|e| e.to_string())?;
    let login_item = MenuItemBuilder::with_id("x_login", "Log in to X")
        .build(app)
        .map_err(|e| e.to_string())?;
    let sep2 = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let quit_item = MenuItemBuilder::with_id("quit", "Quit")
        .build(app)
        .map_err(|e| e.to_string())?;

    let menu = MenuBuilder::new(app)
        .items(&[
            &toggle_item,
            &pin_item,
            &dock_item,
            &sep1,
            &refresh_item,
            &login_item,
            &sep2,
            &quit_item,
        ])
        .build()
        .map_err(|e| e.to_string())?;

    let icon_bytes = include_bytes!("../icons/32x32.png");
    let icon = Image::from_bytes(icon_bytes).map_err(|e| e.to_string())?;

    TrayIconBuilder::with_id("fx-pulse-tray")
        .icon(icon)
        .tooltip("FX Pulse (Ctrl+Shift+F)")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_main_window(tray.app_handle(), true);
            }
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            "toggle" => toggle_main_window(app, false),
            "dock" => show_main_window(app, true),
            "pin" => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let new_pinned = {
                        let state = handle.state::<AppState>();
                        let mut cfg = state.config.write().await;
                        cfg.pinned = !cfg.pinned;
                        state.pinned_flag.store(cfg.pinned, Ordering::Relaxed);
                        let _ = crate::config::save_config(&handle, &cfg);
                        cfg.pinned
                    };
                    if let Some(pin_menu) = handle.state::<AppState>().tray_pin_item.lock().ok().and_then(|g| g.clone()) {
                        let _ = pin_menu.set_checked(new_pinned);
                    }
                    if let Some(win) = handle.get_webview_window("main") {
                        let _ = win.set_always_on_top(true);
                        if new_pinned {
                            let _ = win.show();
                        }
                    }
                    let _ = handle.emit("config-updated", new_pinned);
                });
            }
            "refresh" => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    crate::trigger_full_refresh(handle).await;
                });
            }
            "x_login" => {
                // Off the main thread: creating a window inside an event handler deadlocks on Windows
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = crate::x_fetcher::open_login_window(&handle) {
                        eprintln!("{err}");
                    }
                });
            }
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .build(app)
        .map_err(|e| e.to_string())?;

    Ok(pin_item)
}

pub fn setup_global_shortcut(app: &AppHandle) {
    let shortcut = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyF);
    let _ = app.global_shortcut().on_shortcut(shortcut, |app, _shortcut, event| {
        if event.state() == ShortcutState::Pressed {
            toggle_main_window(app, false);
        }
    });
}
