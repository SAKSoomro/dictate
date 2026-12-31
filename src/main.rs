#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod app_state;
mod asr;
mod audio;
mod config;
mod hud;
mod inject;
mod models;
mod tray_icon;
mod ui;

use app_state::{AppState, DictationPhase, ModelStatus, RuntimeBridge};
use config::{AppConfig, TriggerConfig};
use hud::{HudState, hud_overlay_spec};
use rune::{App, AppSpec, ColorScheme, Key, KeyEvent, Tx, WindowHandle};
use std::sync::Arc;

fn on_key_capture(s: &mut AppState, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if !s.recording_shortcut {
        if matches!(ev.key, Key::Escape) {
            if s.lang_picker_open {
                s.lang_picker_open = false;
                return true;
            }
            if s.dictation_phase != DictationPhase::Idle {
                s.cancel_dictation();
                return true;
            }
        }
        return false;
    }

    match app_state::key_event_to_shortcut(ev) {
        Ok(None) => {
            if matches!(ev.key, Key::Escape) && ev.mods.is_empty() {
                s.recording_shortcut = false;
                s.shortcut_error = None;
            }
            true
        }
        Ok(Some(chord)) => {
            s.apply_trigger(TriggerConfig::Chord(chord));
            true
        }
        Err(msg) => {
            s.shortcut_error = Some(msg);
            true
        }
    }
}

#[cfg(target_os = "windows")]
fn apply_window_icon(window: &WindowHandle) {
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTSIZE, LoadImageW, SendMessageW, WM_SETICON,
    };

    let _ = window.with_raw_handle(|raw| {
        if let RawWindowHandle::Win32(h) = raw.as_raw() {
            let hwnd = h.hwnd.get() as HWND;
            unsafe {
                let hinst = GetModuleHandleW(std::ptr::null());
                // Resource ID 1 from assets/dictate.rc (`1 ICON "dictate.ico"`).
                let res_id = 1usize as *const u16;
                let big = LoadImageW(hinst, res_id, IMAGE_ICON, 32, 32, LR_DEFAULTSIZE);
                let small = LoadImageW(hinst, res_id, IMAGE_ICON, 16, 16, 0);
                if !big.is_null() {
                    SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big as isize);
                }
                if !small.is_null() {
                    SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small as isize);
                }
            }
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn apply_window_icon(_window: &WindowHandle) {}

fn main() {
    let config = AppConfig::load();
    let hud_state = HudState::new();
    let bridge = RuntimeBridge::new(hud_state.clone_bars());

    let init_config = config.clone();
    let init_bridge = Arc::clone(&bridge);

    let spec = AppSpec::<AppState> {
        scenes: &[
            ("default", |s: &mut AppState| {
                s.model_status = ModelStatus::Ready;
                s.recording_shortcut = false;
                s.lang_picker_open = false;
            }),
            ("languages", |s: &mut AppState| {
                s.model_status = ModelStatus::Ready;
                s.lang_picker_open = true;
            }),
            ("recording", |s: &mut AppState| {
                s.model_status = ModelStatus::Ready;
                s.recording_shortcut = true;
                s.lang_picker_open = false;
            }),
            ("error", |s: &mut AppState| {
                s.model_status = ModelStatus::Error(
                    "Download failed for hi-mr-ur (Io: connection reset)".into(),
                );
                s.lang_picker_open = false;
            }),
        ],
        ..AppSpec::without_init("Dictate", (436.0, 564.0), ui::view)
    };

    let mut app = App::new_with(spec, move || AppState::new(init_config, init_bridge))
        .color_scheme(ColorScheme::Dark)
        .keep_running()
        .on_key_capture(on_key_capture)
        .on_window(|window| {
            apply_window_icon(window);
        });

    let hud_handle = app.overlay(hud_overlay_spec(), hud_state);
    let app_handle = app.handle();

    if let Ok(mut slot) = bridge.app.lock() {
        *slot = Some(app_handle);
    }
    if let Ok(mut slot) = bridge.hud.lock() {
        *slot = Some(hud_handle);
    }

    let ready_bridge = Arc::clone(&bridge);
    let ready_config = config;
    app = app.on_ready(move |_window| {
        ready_bridge.bootstrap_once(ready_config.clone());
    });

    app.run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn ui_interactions_change_shortcut_and_select_from_75_languages() {
        let hud = HudState::new();
        let bridge = RuntimeBridge::new(hud.clone_bars());
        let mut state = AppState::new(AppConfig::default(), bridge);
        state.persist_config = false;

        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(state, ui::view, (436.0, 564.0), env);
        rt.frame(0.0);

        // Default language is Auto-detect.
        assert_eq!(rt.state.config.language, "auto");

        // Toggle shortcut capture mode via the Change button.
        let (x, y) = rt.find("change-shortcut-btn").expect("change button present");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.recording_shortcut);

        // Open the 75-language picker and pick English.
        let (lx, ly) = rt.find("lang-selector-btn").expect("language button present");
        rt.pointer_down(lx, ly);
        rt.pointer_up(lx, ly);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.lang_picker_open);

        let (ex, ey) = rt.find("lang-opt-en").expect("English option present");
        rt.pointer_down(ex, ey);
        rt.pointer_up(ex, ey);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.config.language, "en");
        assert!(!rt.state.lang_picker_open);

        // Verify Retry button is visible and transitions out of Error state.
        rt.update(|s, _| {
            s.model_status = ModelStatus::Error("Download failed for hi-mr-ur".into());
        });
        rt.frame(1.0 / 60.0);
        let (rx, ry) = rt.find("retry-model-btn").expect("retry button present");
        assert!(rx < 436.0 && ry < 560.0);
        rt.pointer_down(rx, ry);
        rt.pointer_up(rx, ry);
        rt.frame(1.0 / 60.0);
        assert!(matches!(rt.state.model_status, ModelStatus::Busy { .. }));
    }
}
