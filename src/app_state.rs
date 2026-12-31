use crate::asr::{ActiveDictation, DictationUpdate};
use crate::config::{AUTO_LANGUAGE, AppConfig, TriggerConfig};
use crate::hud::{HudPhase, HudState, update_waveform_bars};
use crate::inject::{self, DeliveryOutcome};
use crate::models::{self, BUNDLED_PACK_ID, ModelProgress, ModelStore};
use crate::tray_icon::build_tray_icon;
use rune::{
    AppHandle, GlobalShortcutEvent, Key, KeyEvent, Live, OverlayHandle, Shortcut, ShortcutError,
    ShortcutId, ShortcutPhase, TextEdit, Tray, TrayEvent, TrayItem, TraySpec, Tx,
};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum ModelStatus {
    /// Bundled or selected pack is loaded and idle (no noisy banner shown in UI).
    Ready,
    /// Loading bundled models at launch or downloading an extra on-demand language pack.
    Busy {
        stage: String,
        fraction: Option<f32>,
    },
    /// Download or load error with retry action.
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DictationPhase {
    Idle,
    Listening,
    Finishing,
}

/// Shared handles bridging the UI state, global shortcuts, system tray, floating HUD overlay,
/// and background TinyASR/audio worker threads.
pub struct RuntimeBridge {
    pub app: Mutex<Option<AppHandle<AppState>>>,
    pub hud: Mutex<Option<OverlayHandle<HudState>>>,
    pub hud_bars: [Live<f32>; 5],
    pub tray: Mutex<Option<Tray>>,
    pub shortcut_id: Mutex<Option<ShortcutId>>,
    pub store: Mutex<Option<Arc<ModelStore>>>,
    pub active: Mutex<Option<ActiveDictation>>,
    pub started_once: AtomicBool,
    pub pack_loading: AtomicBool,
    pub toast_seq: Arc<AtomicU64>,
    pub level_tick: AtomicU32,
}

impl RuntimeBridge {
    pub fn new(hud_bars: [Live<f32>; 5]) -> Arc<Self> {
        Arc::new(Self {
            app: Mutex::new(None),
            hud: Mutex::new(None),
            hud_bars,
            tray: Mutex::new(None),
            shortcut_id: Mutex::new(None),
            store: Mutex::new(None),
            active: Mutex::new(None),
            started_once: AtomicBool::new(false),
            pack_loading: AtomicBool::new(false),
            toast_seq: Arc::new(AtomicU64::new(0)),
            level_tick: AtomicU32::new(0),
        })
    }

    pub fn app_handle(&self) -> Option<AppHandle<AppState>> {
        self.app.lock().ok().and_then(|g| g.clone())
    }

    pub fn hud_handle(&self) -> Option<OverlayHandle<HudState>> {
        self.hud.lock().ok().and_then(|g| g.clone())
    }

    pub fn model_store(&self) -> Option<Arc<ModelStore>> {
        self.store.lock().ok().and_then(|g| g.clone())
    }

    /// Initializes the system tray, registers the hold-to-talk global shortcut, and unpacks
    /// the bundled TinyASR + TinyLID + Silero VAD models straight from executable memory.
    pub fn bootstrap_once(self: &Arc<Self>, initial_config: AppConfig) {
        if self.started_once.swap(true, Ordering::AcqRel) {
            return;
        }
        self.init_tray(&initial_config);
        if let Err(err) = self.register_trigger(&initial_config.trigger) {
            if let Some(app) = self.app_handle() {
                app.update(move |s, _| {
                    s.shortcut_error = Some(err);
                });
            }
        }
        self.spawn_initial_load(initial_config.language);
    }

    fn init_tray(self: &Arc<Self>, cfg: &AppConfig) {
        let Some(app) = self.app_handle() else {
            return;
        };
        let spec = TraySpec::new("dev.dictate.app", "Dictate", build_tray_icon(false))
            .tooltip(format!("Dictate · Hold {}", cfg.trigger.display_label()))
            .menu(build_tray_menu(&cfg.trigger.display_label()));

        match Tray::new(spec, move |event| match event {
            TrayEvent::Activate { .. } => {
                app.open();
                app.focus();
            }
            TrayEvent::Menu(id) => match id.as_str() {
                "open" => {
                    app.open();
                    app.focus();
                }
                "quit" => {
                    app.quit();
                }
                _ => {}
            },
            _ => {}
        }) {
            Ok(tray) => {
                if let Ok(mut slot) = self.tray.lock() {
                    *slot = Some(tray);
                }
            }
            Err(err) => {
                eprintln!("system tray unavailable: {err}");
            }
        }
    }

    pub fn update_tray(&self, listening: bool, shortcut_label: &str) {
        if let Ok(slot) = self.tray.lock() {
            if let Some(tray) = slot.as_ref() {
                let _ = tray.set_icon(build_tray_icon(listening));
                tray.set_tooltip(if listening {
                    "Dictate · Listening…".to_string()
                } else {
                    format!("Dictate · Hold {shortcut_label}")
                });
                tray.set_menu(build_tray_menu(shortcut_label));
            }
        }
    }

    /// Always registers the shortcut in hold-to-talk mode.
    pub fn register_trigger(self: &Arc<Self>, trigger: &TriggerConfig) -> Result<(), String> {
        let Some(app) = self.app_handle() else {
            return Ok(());
        };

        if let Ok(mut slot) = self.shortcut_id.lock() {
            if let Some(prev) = slot.take() {
                let _ = app.unregister_shortcut(prev);
            }
        }

        let res: Result<ShortcutId, ShortcutError> = match trigger {
            TriggerConfig::Chord(raw) => {
                let shortcut: Shortcut = raw.parse().map_err(|e: ShortcutError| e.to_string())?;
                app.register_hold_shortcut(
                    shortcut,
                    |s: &mut AppState, ev: GlobalShortcutEvent, tx: &mut Tx| {
                        if s.recording_shortcut {
                            return;
                        }
                        match ev.phase {
                            ShortcutPhase::Pressed => s.start_dictation(tx),
                            ShortcutPhase::Released => s.finish_dictation(tx),
                        }
                    },
                )
            }
            TriggerConfig::DoublePress(key) => app.register_double_press_hold(
                key.to_double_press(),
                |s: &mut AppState, ev: GlobalShortcutEvent, tx: &mut Tx| {
                    if s.recording_shortcut {
                        return;
                    }
                    match ev.phase {
                        ShortcutPhase::Pressed => s.start_dictation(tx),
                        ShortcutPhase::Released => s.finish_dictation(tx),
                    }
                },
            ),
        };

        match res {
            Ok(id) => {
                if let Ok(mut slot) = self.shortcut_id.lock() {
                    *slot = Some(id);
                }
                self.update_tray(false, &trigger.display_label());
                Ok(())
            }
            Err(ShortcutError::Conflict) => Err(
                "That shortcut is already in use by another app. Pick another key combination."
                    .into(),
            ),
            Err(err) => Err(format!("Could not bind shortcut: {err}")),
        }
    }

    /// Loads bundled models directly from the executable (offline, ~0.35s), and if the user's
    /// saved language uses an extra non-bundled pack, loads or downloads that pack too.
    fn spawn_initial_load(self: &Arc<Self>, initial_language: String) {
        let bridge = Arc::clone(self);
        let _ = thread::Builder::new()
            .name("tinyasr-init".into())
            .spawn(move || match ModelStore::load_bundled() {
                Ok(store) => {
                    if let Ok(mut slot) = bridge.store.lock() {
                        *slot = Some(Arc::clone(&store));
                    }
                    let pack = models::pack_for_language(&initial_language);
                    if pack != BUNDLED_PACK_ID {
                        bridge.spawn_ensure_pack(pack.to_string());
                    } else if let Some(app) = bridge.app_handle() {
                        app.update(|s, _| {
                            s.model_status = ModelStatus::Ready;
                        });
                    }
                }
                Err(err) => {
                    if let Some(app) = bridge.app_handle() {
                        app.update(move |s, _| {
                            s.model_status = ModelStatus::Error(err);
                        });
                    }
                }
            });
    }

    pub fn spawn_ensure_pack(self: &Arc<Self>, pack_id: String) {
        if pack_id == BUNDLED_PACK_ID {
            if let Some(app) = self.app_handle() {
                app.update(|s, _| s.model_status = ModelStatus::Ready);
            }
            return;
        }
        let Some(store) = self.model_store() else {
            return;
        };
        if store.cached_pack(&pack_id).is_some() {
            if let Some(app) = self.app_handle() {
                app.update(|s, _| s.model_status = ModelStatus::Ready);
            }
            return;
        }
        if self.pack_loading.swap(true, Ordering::AcqRel) {
            return;
        }

        let bridge = Arc::clone(self);
        if let Some(app) = bridge.app_handle() {
            let local = models::pack_is_local(&pack_id);
            let label = pack_id.clone();
            app.update(move |s, _| {
                s.model_status = ModelStatus::Busy {
                    stage: if local {
                        format!("Loading {label}…")
                    } else {
                        format!("Downloading {label}…")
                    },
                    fraction: if local { Some(1.0) } else { Some(0.0) },
                };
            });
        }

        let spawned = thread::Builder::new()
            .name("tinyasr-pack-loader".into())
            .spawn(move || {
                let app_progress = bridge.app_handle();
                let res = store.ensure_pack(&pack_id, |prog: ModelProgress| {
                    if let Some(app) = &app_progress {
                        let stage = prog.stage;
                        let fraction = prog.fraction;
                        app.update(move |s, _| {
                            s.model_status = ModelStatus::Busy { stage, fraction };
                        });
                    }
                });
                bridge.pack_loading.store(false, Ordering::Release);
                match res {
                    Ok(_) => {
                        if let Some(app) = bridge.app_handle() {
                            app.update(|s, _| {
                                s.model_status = ModelStatus::Ready;
                            });
                        }
                    }
                    Err(err) => {
                        if let Some(app) = bridge.app_handle() {
                            app.update(move |s, _| {
                                s.model_status = ModelStatus::Error(err);
                            });
                        }
                    }
                }
            });

        if spawned.is_err() {
            self.pack_loading.store(false, Ordering::Release);
        }
    }

    pub fn show_hud_listening(&self) {
        self.toast_seq.fetch_add(1, Ordering::AcqRel);
        if let Some(hud) = self.hud_handle() {
            hud.update(|h, _| {
                h.phase = HudPhase::Listening;
                h.partial.clear();
            });
            hud.show();
        }
    }

    pub fn update_hud_partial(&self, text: String) {
        if let Some(hud) = self.hud_handle() {
            hud.update(move |h, _| {
                if matches!(h.phase, HudPhase::Listening) {
                    h.partial = text;
                }
            });
        }
    }

    pub fn show_hud_finishing(&self, status: String) {
        self.toast_seq.fetch_add(1, Ordering::AcqRel);
        if let Some(hud) = self.hud_handle() {
            hud.update(move |h, _| {
                h.phase = HudPhase::Finishing { status };
            });
            hud.show();
        }
    }

    pub fn show_hud_toast(&self, message: String, is_clipboard: bool, is_error: bool) {
        let seq = self.toast_seq.fetch_add(1, Ordering::AcqRel) + 1;
        let Some(hud) = self.hud_handle() else {
            return;
        };
        hud.update(move |h, _| {
            h.phase = HudPhase::Toast {
                message,
                is_clipboard,
                is_error,
            };
        });
        hud.show();

        let hud_clone = hud.clone();
        let toast_seq = Arc::clone(&self.toast_seq);
        let hide_delay = if is_clipboard || is_error {
            Duration::from_millis(1600)
        } else {
            Duration::from_millis(1000)
        };
        let _ = thread::Builder::new()
            .name("hud-toast-hide".into())
            .spawn(move || {
                thread::sleep(hide_delay);
                if toast_seq.load(Ordering::Acquire) != seq {
                    return;
                }
                hud_clone.update_if(move |h, _| {
                    if matches!(h.phase, HudPhase::Toast { .. }) {
                        h.phase = HudPhase::Hidden;
                        true
                    } else {
                        false
                    }
                });
                hud_clone.fade_out(Duration::from_millis(180));
            });
    }

    pub fn hide_hud_now(&self) {
        self.toast_seq.fetch_add(1, Ordering::AcqRel);
        if let Some(hud) = self.hud_handle() {
            hud.update(|h, _| {
                h.phase = HudPhase::Hidden;
                h.partial.clear();
            });
            hud.fade_out(Duration::from_millis(140));
        }
    }
}

fn build_tray_menu(shortcut_label: &str) -> Vec<TrayItem> {
    vec![
        TrayItem::Action {
            id: "open".into(),
            label: format!("Open Dictate ({shortcut_label})"),
            enabled: true,
        },
        TrayItem::Separator,
        TrayItem::Action {
            id: "quit".into(),
            label: "Quit Dictate".into(),
            enabled: true,
        },
    ]
}

pub struct AppState {
    pub config: AppConfig,
    pub model_status: ModelStatus,
    pub dictation_phase: DictationPhase,
    pub recording_shortcut: bool,
    pub shortcut_error: Option<String>,
    pub lang_picker_open: bool,
    pub lang_search: TextEdit,
    pub persist_config: bool,
    pub bridge: Arc<RuntimeBridge>,
}

impl AppState {
    pub fn new(config: AppConfig, bridge: Arc<RuntimeBridge>) -> Self {
        Self {
            config,
            model_status: ModelStatus::Ready,
            dictation_phase: DictationPhase::Idle,
            recording_shortcut: false,
            shortcut_error: None,
            lang_picker_open: false,
            lang_search: TextEdit::default(),
            persist_config: true,
            bridge,
        }
    }

    fn save_if_enabled(&self) {
        if self.persist_config {
            let _ = self.config.save();
        }
    }

    pub fn apply_trigger(&mut self, new_trigger: TriggerConfig) {
        let prev = self.config.trigger.clone();
        match self.bridge.register_trigger(&new_trigger) {
            Ok(()) => {
                self.config.trigger = new_trigger;
                self.shortcut_error = None;
                self.recording_shortcut = false;
                self.save_if_enabled();
            }
            Err(err) => {
                let _ = self.bridge.register_trigger(&prev);
                self.shortcut_error = Some(err);
                self.recording_shortcut = false;
            }
        }
    }

    pub fn select_language(&mut self, code: &str) {
        self.config.language = code.to_string();
        self.lang_picker_open = false;
        self.lang_search.text.clear();
        self.lang_search.anchor = 0;
        self.lang_search.focus = 0;
        self.save_if_enabled();

        let pack = models::pack_for_language(code);
        if pack == BUNDLED_PACK_ID {
            self.model_status = ModelStatus::Ready;
        } else if self.bridge.app_handle().is_some() {
            self.bridge.spawn_ensure_pack(pack.to_string());
        }
    }

    pub fn retry_language_pack(&mut self) {
        let pack = models::pack_for_language(&self.config.language);
        self.model_status = ModelStatus::Busy {
            stage: format!("Retrying {pack}…"),
            fraction: Some(0.0),
        };
        if self.bridge.app_handle().is_some() {
            self.bridge.spawn_ensure_pack(pack.to_string());
        }
    }

    pub fn start_dictation(&mut self, _tx: &mut Tx) {
        if self.dictation_phase != DictationPhase::Idle {
            return;
        }

        let Some(store) = self.bridge.model_store() else {
            self.bridge
                .show_hud_toast("Starting speech engine…".into(), false, false);
            return;
        };

        let target_pack = models::pack_for_language(&self.config.language);
        let (active_models, active_pack) = if self.config.language.eq_ignore_ascii_case(AUTO_LANGUAGE) {
            (store.bundled_models(), BUNDLED_PACK_ID.to_string())
        } else if let Some(cached) = store.cached_pack(target_pack) {
            (cached, target_pack.to_string())
        } else {
            self.bridge.spawn_ensure_pack(target_pack.to_string());
            self.bridge.show_hud_toast(
                format!(
                    "Downloading {}…",
                    models::language_display_name(&self.config.language)
                ),
                false,
                false,
            );
            return;
        };

        let bridge = Arc::clone(&self.bridge);
        let bars = self.bridge.hud_bars.clone();
        let level_bridge = Arc::clone(&self.bridge);

        let on_level = move |level: f32| {
            let tick = level_bridge.level_tick.fetch_add(1, Ordering::Relaxed);
            update_waveform_bars(&bars, level, tick);
        };

        let on_update = move |update: DictationUpdate| match update {
            DictationUpdate::Partial(text) => {
                bridge.update_hud_partial(text);
            }
            DictationUpdate::Status(status) => {
                bridge.show_hud_finishing(status);
            }
            DictationUpdate::Finished(text) => {
                if text.is_empty() {
                    bridge.hide_hud_now();
                    if let Some(app) = bridge.app_handle() {
                        app.update(|s, _| {
                            s.dictation_phase = DictationPhase::Idle;
                            let label = s.config.trigger.display_label();
                            s.bridge.update_tray(false, &label);
                        });
                    }
                    return;
                }

                let outcome = inject::deliver_text(&text);
                let toast = outcome.hud_toast().to_string();
                let is_clipboard = matches!(outcome, DeliveryOutcome::CopiedToClipboard { .. });
                let is_error = matches!(outcome, DeliveryOutcome::Failed(_));
                bridge.show_hud_toast(toast, is_clipboard, is_error);

                if let Some(app) = bridge.app_handle() {
                    app.update(move |s, _| {
                        s.dictation_phase = DictationPhase::Idle;
                        let label = s.config.trigger.display_label();
                        s.bridge.update_tray(false, &label);
                    });
                }
            }
            DictationUpdate::Error(err) => {
                bridge.show_hud_toast(err, false, true);
                if let Some(app) = bridge.app_handle() {
                    app.update(move |s, _| {
                        s.dictation_phase = DictationPhase::Idle;
                        let label = s.config.trigger.display_label();
                        s.bridge.update_tray(false, &label);
                    });
                }
            }
        };

        match ActiveDictation::start(
            store,
            active_models,
            active_pack,
            self.config.language.clone(),
            on_level,
            on_update,
        ) {
            Ok(session) => {
                if let Ok(mut slot) = self.bridge.active.lock() {
                    *slot = Some(session);
                }
                self.dictation_phase = DictationPhase::Listening;
                self.bridge.show_hud_listening();
                let label = self.config.trigger.display_label();
                self.bridge.update_tray(true, &label);
            }
            Err(err) => {
                self.bridge.show_hud_toast(err, false, true);
            }
        }
    }

    pub fn finish_dictation(&mut self, _tx: &mut Tx) {
        if self.dictation_phase != DictationPhase::Listening {
            return;
        }
        self.dictation_phase = DictationPhase::Finishing;
        self.bridge.show_hud_finishing("Transcribing…".into());
        if let Ok(mut slot) = self.bridge.active.lock() {
            if let Some(mut session) = slot.take() {
                session.finish();
            }
        }
    }

    pub fn cancel_dictation(&mut self) {
        if let Ok(mut slot) = self.bridge.active.lock() {
            if let Some(mut session) = slot.take() {
                session.cancel();
            }
        }
        self.dictation_phase = DictationPhase::Idle;
        self.bridge.hide_hud_now();
        let label = self.config.trigger.display_label();
        self.bridge.update_tray(false, &label);
    }
}

/// Converts a captured Rune `KeyEvent` (during shortcut recording) into a canonical Rune
/// global-shortcut string (e.g. `"ctrl+shift+space"`, `"f8"`, `"alt+d"`).
pub fn key_event_to_shortcut(ev: &KeyEvent) -> Result<Option<String>, String> {
    if matches!(ev.key, Key::Escape) && ev.mods.is_empty() {
        return Ok(None);
    }
    if matches!(ev.key, Key::Modifier { .. }) {
        return Ok(None);
    }

    let key_name: Option<String> = match &ev.key {
        Key::Function(n) if (1..=24).contains(n) => Some(format!("f{n}")),
        Key::PrintScreen => Some("printscreen".into()),
        Key::Command(c) => char_to_key_name(*c),
        Key::Text(s) => {
            let mut chars = s.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => char_to_key_name(c),
                _ => None,
            }
        }
        Key::Enter => Some("enter".into()),
        Key::Tab => Some("tab".into()),
        Key::Backspace => Some("backspace".into()),
        Key::Delete => Some("delete".into()),
        Key::Insert => Some("insert".into()),
        Key::Home => Some("home".into()),
        Key::End => Some("end".into()),
        Key::PageUp => Some("pageup".into()),
        Key::PageDown => Some("pagedown".into()),
        Key::Left => Some("left".into()),
        Key::Right => Some("right".into()),
        Key::Up => Some("up".into()),
        Key::Down => Some("down".into()),
        _ => None,
    };

    let Some(key_name) = key_name else {
        return Err("Unsupported key. Try F1–F12 or Ctrl/Alt + a key.".into());
    };

    let has_ctrl = ev.mods.ctrl || ev.mods.cmd;
    let has_alt = ev.mods.alt;
    let has_shift = ev.mods.shift;
    let has_super = ev.mods.logo;

    let is_standalone_ok = matches!(ev.key, Key::Function(_) | Key::PrintScreen);
    let has_non_shift_mod = has_ctrl || has_alt || has_super;

    if !is_standalone_ok && !has_non_shift_mod {
        return Err(
            "Include Ctrl, Alt, or Win with regular keys (or press F1–F12 / PrintScreen alone)."
                .into(),
        );
    }

    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if has_ctrl {
        parts.push("ctrl");
    }
    if has_alt {
        parts.push("alt");
    }
    if has_shift {
        parts.push("shift");
    }
    if has_super {
        parts.push("super");
    }
    parts.push(&key_name);
    let chord = parts.join("+");

    chord
        .parse::<Shortcut>()
        .map_err(|e| format!("Invalid shortcut: {e}"))?;

    Ok(Some(chord))
}

fn char_to_key_name(c: char) -> Option<String> {
    let lower = c.to_ascii_lowercase();
    match lower {
        ' ' => Some("space".into()),
        'a'..='z' | '0'..='9' => Some(lower.to_string()),
        '-' | '_' => Some("minus".into()),
        '=' | '+' => Some("equal".into()),
        ',' | '<' => Some("comma".into()),
        '.' | '>' => Some("period".into()),
        '/' | '?' => Some("slash".into()),
        ';' | ':' => Some("semicolon".into()),
        '\'' | '"' => Some("quote".into()),
        '[' | '{' => Some("bracketleft".into()),
        ']' | '}' => Some("bracketright".into()),
        '\\' | '|' => Some("backslash".into()),
        '`' | '~' => Some("backquote".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    #[test]
    fn converts_ctrl_shift_space_and_f8() {
        let ev = KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods {
                ctrl: true,
                cmd: true,
                shift: true,
                alt: false,
                logo: false,
            },
        };
        assert_eq!(
            key_event_to_shortcut(&ev).unwrap().as_deref(),
            Some("ctrl+shift+space")
        );

        let f8 = KeyEvent {
            key: Key::Function(8),
            mods: Mods::NONE,
        };
        assert_eq!(key_event_to_shortcut(&f8).unwrap().as_deref(), Some("f8"));

        let bare_a = KeyEvent {
            key: Key::Text("a".into()),
            mods: Mods::NONE,
        };
        assert!(key_event_to_shortcut(&bare_a).is_err());
    }
}
