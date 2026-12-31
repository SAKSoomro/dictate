use crate::audio::{AudioChunk, MicCapture};
use crate::config::AUTO_LANGUAGE;
use crate::models::{ModelStore, find_language};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use tinyasr::{DEFAULT_BEAM, Event, Models, Options, Session, Transcription, Word};

#[derive(Clone, Debug)]
pub enum DictationUpdate {
    /// Live streaming text while the user is speaking.
    Partial(String),
    /// Status text in the floating HUD (e.g. downloading a newly detected language pack).
    Status(String),
    /// Final transcription completed cleanly (may be empty if no speech detected).
    Finished(String),
    /// Microphone or ASR session error.
    Error(String),
}

/// Joins TinyASR words into natural text, respecting each word's `join` flag (e.g. CJK / punctuation).
pub fn join_words<'a>(words: impl IntoIterator<Item = &'a Word>) -> String {
    let mut out = String::new();
    for w in words {
        if w.text.is_empty() {
            continue;
        }
        if !out.is_empty() && !w.join && !out.ends_with('\n') && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out
}

/// A live dictation session capturing from the default mic and running TinyASR locally.
pub struct ActiveDictation {
    cancelled: Arc<AtomicBool>,
    mic: Option<MicCapture>,
    worker: Option<JoinHandle<()>>,
}

impl ActiveDictation {
    pub fn start(
        store: Arc<ModelStore>,
        initial_models: Arc<Models>,
        initial_pack: String,
        language: String,
        on_level: impl FnMut(f32) + Send + 'static,
        on_update: impl Fn(DictationUpdate) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<AudioChunk>();
        let mic = MicCapture::start(tx, on_level)?;
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancelled_worker = cancelled.clone();

        let worker = thread::Builder::new()
            .name("tinyasr-worker".into())
            .spawn(move || {
                run_session(
                    store,
                    initial_models,
                    &initial_pack,
                    &language,
                    rx,
                    cancelled_worker,
                    on_update,
                );
            })
            .map_err(|e| format!("Failed to spawn ASR worker: {e}"))?;

        Ok(Self {
            cancelled,
            mic: Some(mic),
            worker: Some(worker),
        })
    }

    /// Stops microphone capture and tells the TinyASR worker to finalize the open sentence.
    pub fn finish(&mut self) {
        self.mic.take();
    }

    /// Cancels dictation immediately without delivering final text.
    pub fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.mic.take();
    }
}

impl Drop for ActiveDictation {
    fn drop(&mut self) {
        self.mic.take();
        let _ = self.worker.take();
    }
}

fn run_session(
    store: Arc<ModelStore>,
    initial_models: Arc<Models>,
    initial_pack: &str,
    language: &str,
    rx: Receiver<AudioChunk>,
    cancelled: Arc<AtomicBool>,
    on_update: impl Fn(DictationUpdate) + Send + Sync + 'static,
) {
    let is_auto = language.eq_ignore_ascii_case(AUTO_LANGUAGE);
    let session_langs: Vec<&str> = if is_auto {
        // Let the active pack stream in its own languages while we also capture audio for TinyLID.
        Vec::new()
    } else {
        vec![language]
    };

    let mut session = Session::new(&initial_models, &session_langs, Options::default());

    let mut committed: Vec<Word> = Vec::new();
    let mut last_emitted = String::new();
    let mut buffered: Vec<f32> = Vec::with_capacity(3200);
    // Keep recorded audio (capped at 60 s = ~3.8 MB) when in Auto-detect so TinyLID can route
    // seamlessly across all 75 languages on release.
    const MAX_AUTO_SAMPLES: usize = 60 * tinyasr::SAMPLE_RATE as usize;
    let mut recorded_auto: Vec<f32> = if is_auto {
        Vec::with_capacity(16_000 * 6)
    } else {
        Vec::new()
    };

    const BATCH_SAMPLES: usize = 1280;

    while let Ok(AudioChunk::Samples(samples)) = rx.recv() {
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        buffered.extend_from_slice(&samples);
        while let Ok(AudioChunk::Samples(more)) = rx.try_recv() {
            buffered.extend_from_slice(&more);
        }
        if is_auto && recorded_auto.len() < MAX_AUTO_SAMPLES {
            let room = MAX_AUTO_SAMPLES - recorded_auto.len();
            recorded_auto.extend_from_slice(&buffered[..buffered.len().min(room)]);
        }
        if buffered.len() >= BATCH_SAMPLES {
            let events = session.push(&buffered);
            buffered.clear();
            apply_events(&events, &mut committed, &mut last_emitted, &on_update);
        }
    }

    if cancelled.load(Ordering::Acquire) {
        return;
    }

    if !buffered.is_empty() {
        let events = session.push(&buffered);
        buffered.clear();
        apply_events(&events, &mut committed, &mut last_emitted, &on_update);
    }

    if cancelled.load(Ordering::Acquire) {
        return;
    }

    // In Auto-detect mode, run bundled 78-language TinyLID to identify the spoken language.
    if is_auto {
        if let Some((detected, prob)) = store.detect_language(&recorded_auto) {
            let in_current_pack = detected.pack == initial_pack
                && initial_models
                    .langs()
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case(detected.code));

            if prob >= 0.45 && !in_current_pack {
                // Spoken language belongs to a different TinyASR pack — load/cache it and run
                // full-context transcription in that exact language.
                on_update(DictationUpdate::Status(format!(
                    "Detected {} · Loading…",
                    detected.name
                )));
                match store.ensure_pack(detected.pack, |prog| {
                    on_update(DictationUpdate::Status(prog.stage));
                }) {
                    Ok(target_models) => {
                        if cancelled.load(Ordering::Acquire) {
                            return;
                        }
                        let lang_slice = pick_model_lang(&target_models, detected.code);
                        let words: Vec<Word> = Transcription::new(
                            &target_models,
                            &recorded_auto,
                            &lang_slice,
                            DEFAULT_BEAM,
                        )
                        .flatten()
                        .collect();
                        let final_text = join_words(&words).trim().to_string();
                        on_update(DictationUpdate::Finished(final_text));
                        return;
                    }
                    Err(err) => {
                        on_update(DictationUpdate::Error(err));
                        return;
                    }
                }
            }
        }
    }

    let final_events = session.finish();
    for ev in final_events {
        match ev {
            Event::Commit(words) => committed.extend(words),
            Event::Replace(words) => committed = words,
            Event::Partial { .. } | Event::Eou { .. } | Event::Language(_) => {}
        }
    }

    let final_text = join_words(&committed).trim().to_string();
    on_update(DictationUpdate::Finished(final_text));
}

fn pick_model_lang<'a>(models: &'a Models, code: &str) -> Vec<&'a str> {
    let available = models.langs();
    if let Some(&exact) = available.iter().find(|c| c.eq_ignore_ascii_case(code)) {
        return vec![exact];
    }
    let base = code.split(['-', '_']).next().unwrap_or(code);
    if let Some(&matched) = available.iter().find(|c| {
        c.split(['-', '_'])
            .next()
            .is_some_and(|b| b.eq_ignore_ascii_case(base))
    }) {
        return vec![matched];
    }
    let _ = find_language(code);
    Vec::new()
}

fn apply_events(
    events: &[Event],
    committed: &mut Vec<Word>,
    last_emitted: &mut String,
    on_update: &impl Fn(DictationUpdate),
) {
    let mut preview: Option<String> = None;
    for ev in events {
        match ev {
            Event::Commit(words) => {
                committed.extend(words.iter().cloned());
                preview = Some(join_words(committed.iter()));
            }
            Event::Replace(words) => {
                *committed = words.clone();
                preview = Some(join_words(committed.iter()));
            }
            Event::Partial { open, tail } => {
                let text = join_words(
                    committed
                        .iter()
                        .chain(open.iter())
                        .chain(tail.iter()),
                );
                preview = Some(text);
            }
            Event::Eou { .. } | Event::Language(_) => {}
        }
    }
    if let Some(text) = preview {
        let trimmed = text.trim();
        if trimmed != last_emitted {
            *last_emitted = trimmed.to_string();
            on_update(DictationUpdate::Partial(last_emitted.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_words_respects_spacing_and_join_flag() {
        let words = vec![
            Word { text: "Hello,".into(), start: 0.0, end: 0.4, join: false },
            Word { text: "world!".into(), start: 0.4, end: 0.8, join: false },
            Word { text: "—".into(), start: 0.8, end: 0.9, join: true },
            Word { text: "test".into(), start: 0.9, end: 1.2, join: true },
        ];
        assert_eq!(join_words(&words), "Hello, world!—test");
    }
}
