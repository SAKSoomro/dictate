use crate::config::{AUTO_LANGUAGE, models_dir};
use flate2::read::GzDecoder;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tinyasr::lid::{self, Mode as LidMode};
use tinyasr::Models;

const HF_BASE_URL: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models";
const MAX_DOWNLOAD_ATTEMPTS: usize = 3;
pub const BUNDLED_PACK_ID: &str = "en-es-it-pt";

/// Embedded default TinyASR pack (English, Spanish, Italian, Portuguese), Silero VAD, and
/// 78-language TinyLID model packaged directly inside the executable for instant offline startup.
static BUNDLED_ASR_GZ: &[u8] = include_bytes!("../assets/models/en-es-it-pt.tzf.gz");
static BUNDLED_VAD_GZ: &[u8] = include_bytes!("../assets/models/silero_vad.onnx.gz");
static BUNDLED_LID_GZ: &[u8] = include_bytes!("../assets/models/tinylid.bin.gz");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LanguageEntry {
    pub code: &'static str,
    pub name: &'static str,
    pub pack: &'static str,
    pub bundled: bool,
}

/// All 75 languages supported by Telegram TinyASR, mapped to their official `.tzf.gz` packs.
pub const LANGUAGES: &[LanguageEntry] = &[
    // Bundled offline pack (en-es-it-pt) — zero wait on first launch
    LanguageEntry { code: "en", name: "English", pack: "en-es-it-pt", bundled: true },
    LanguageEntry { code: "es", name: "Spanish", pack: "en-es-it-pt", bundled: true },
    LanguageEntry { code: "it", name: "Italian", pack: "en-es-it-pt", bundled: true },
    LanguageEntry { code: "pt", name: "Portuguese", pack: "en-es-it-pt", bundled: true },
    // All remaining TinyASR packs (downloaded once on demand & cached offline)
    LanguageEntry { code: "af", name: "Afrikaans", pack: "nl-sv-no-da-is-af", bundled: false },
    LanguageEntry { code: "sq", name: "Albanian", pack: "ro-sq", bundled: false },
    LanguageEntry { code: "am", name: "Amharic", pack: "am", bundled: false },
    LanguageEntry { code: "ar", name: "Arabic", pack: "ar", bundled: false },
    LanguageEntry { code: "hy", name: "Armenian", pack: "ka-hy", bundled: false },
    LanguageEntry { code: "as", name: "Assamese", pack: "gu-bn-pa-si-or-as", bundled: false },
    LanguageEntry { code: "az", name: "Azerbaijani", pack: "tr-az", bundled: false },
    LanguageEntry { code: "ba", name: "Bashkir", pack: "tt-ba", bundled: false },
    LanguageEntry { code: "be", name: "Belarusian", pack: "be", bundled: false },
    LanguageEntry { code: "bn", name: "Bengali", pack: "bn", bundled: false },
    LanguageEntry { code: "bs", name: "Bosnian", pack: "bg-sr-hr-bs-sl-mk", bundled: false },
    LanguageEntry { code: "bg", name: "Bulgarian", pack: "bg-sr-hr-bs-sl-mk", bundled: false },
    LanguageEntry { code: "my", name: "Burmese", pack: "my", bundled: false },
    LanguageEntry { code: "yue", name: "Cantonese", pack: "yue", bundled: false },
    LanguageEntry { code: "zh", name: "Chinese", pack: "zh", bundled: false },
    LanguageEntry { code: "hr", name: "Croatian", pack: "bg-sr-hr-bs-sl-mk", bundled: false },
    LanguageEntry { code: "cs", name: "Czech", pack: "pl-cs-sk", bundled: false },
    LanguageEntry { code: "da", name: "Danish", pack: "nl-sv-no-da-is-af", bundled: false },
    LanguageEntry { code: "nl", name: "Dutch", pack: "nl-sv-no-da-is-af", bundled: false },
    LanguageEntry { code: "et", name: "Estonian", pack: "hu-fi-et", bundled: false },
    LanguageEntry { code: "fi", name: "Finnish", pack: "hu-fi-et", bundled: false },
    LanguageEntry { code: "fr", name: "French", pack: "fr-de", bundled: false },
    LanguageEntry { code: "ka", name: "Georgian", pack: "ka-hy", bundled: false },
    LanguageEntry { code: "de", name: "German", pack: "fr-de", bundled: false },
    LanguageEntry { code: "el", name: "Greek", pack: "el", bundled: false },
    LanguageEntry { code: "gu", name: "Gujarati", pack: "gu-bn-pa-si-or-as", bundled: false },
    LanguageEntry { code: "he", name: "Hebrew", pack: "he", bundled: false },
    LanguageEntry { code: "hi", name: "Hindi", pack: "hi-mr-ur", bundled: false },
    LanguageEntry { code: "hu", name: "Hungarian", pack: "hu-fi-et", bundled: false },
    LanguageEntry { code: "is", name: "Icelandic", pack: "nl-sv-no-da-is-af", bundled: false },
    LanguageEntry { code: "id", name: "Indonesian", pack: "id-ms", bundled: false },
    LanguageEntry { code: "ja", name: "Japanese", pack: "ja", bundled: false },
    LanguageEntry { code: "kn", name: "Kannada", pack: "ta-te-kn-ml", bundled: false },
    LanguageEntry { code: "kk", name: "Kazakh", pack: "kk-ky", bundled: false },
    LanguageEntry { code: "km", name: "Khmer", pack: "en-km", bundled: false },
    LanguageEntry { code: "ko", name: "Korean", pack: "ko", bundled: false },
    LanguageEntry { code: "ku", name: "Kurdish", pack: "ku", bundled: false },
    LanguageEntry { code: "ky", name: "Kyrgyz", pack: "kk-ky", bundled: false },
    LanguageEntry { code: "lo", name: "Lao", pack: "th-lo", bundled: false },
    LanguageEntry { code: "lv", name: "Latvian", pack: "lt-lv", bundled: false },
    LanguageEntry { code: "lt", name: "Lithuanian", pack: "lt-lv", bundled: false },
    LanguageEntry { code: "mk", name: "Macedonian", pack: "bg-sr-hr-bs-sl-mk", bundled: false },
    LanguageEntry { code: "ms", name: "Malay", pack: "id-ms", bundled: false },
    LanguageEntry { code: "ml", name: "Malayalam", pack: "ta-te-kn-ml", bundled: false },
    LanguageEntry { code: "mr", name: "Marathi", pack: "hi-mr-ur", bundled: false },
    LanguageEntry { code: "mn", name: "Mongolian", pack: "mn", bundled: false },
    LanguageEntry { code: "nb", name: "Norwegian (Bokmål)", pack: "nl-sv-no-da-is-af", bundled: false },
    LanguageEntry { code: "nn", name: "Norwegian (Nynorsk)", pack: "nl-sv-no-da-is-af", bundled: false },
    LanguageEntry { code: "or", name: "Odia", pack: "gu-bn-pa-si-or-as", bundled: false },
    LanguageEntry { code: "fa", name: "Persian", pack: "fa", bundled: false },
    LanguageEntry { code: "pl", name: "Polish", pack: "pl-cs-sk", bundled: false },
    LanguageEntry { code: "pa", name: "Punjabi", pack: "gu-bn-pa-si-or-as", bundled: false },
    LanguageEntry { code: "ro", name: "Romanian", pack: "ro-sq", bundled: false },
    LanguageEntry { code: "ru", name: "Russian", pack: "en-ru-uk", bundled: false },
    LanguageEntry { code: "sr", name: "Serbian", pack: "bg-sr-hr-bs-sl-mk", bundled: false },
    LanguageEntry { code: "si", name: "Sinhala", pack: "gu-bn-pa-si-or-as", bundled: false },
    LanguageEntry { code: "sk", name: "Slovak", pack: "pl-cs-sk", bundled: false },
    LanguageEntry { code: "sl", name: "Slovenian", pack: "bg-sr-hr-bs-sl-mk", bundled: false },
    LanguageEntry { code: "sv", name: "Swedish", pack: "nl-sv-no-da-is-af", bundled: false },
    LanguageEntry { code: "tg", name: "Tajik", pack: "tg", bundled: false },
    LanguageEntry { code: "ta", name: "Tamil", pack: "ta-te-kn-ml", bundled: false },
    LanguageEntry { code: "tt", name: "Tatar", pack: "tt-ba", bundled: false },
    LanguageEntry { code: "te", name: "Telugu", pack: "ta-te-kn-ml", bundled: false },
    LanguageEntry { code: "th", name: "Thai", pack: "th-lo", bundled: false },
    LanguageEntry { code: "tr", name: "Turkish", pack: "tr-az", bundled: false },
    LanguageEntry { code: "tk", name: "Turkmen", pack: "tk", bundled: false },
    LanguageEntry { code: "uk", name: "Ukrainian", pack: "en-ru-uk", bundled: false },
    LanguageEntry { code: "ur", name: "Urdu", pack: "hi-mr-ur", bundled: false },
    LanguageEntry { code: "uz", name: "Uzbek", pack: "uz", bundled: false },
    LanguageEntry { code: "vi", name: "Vietnamese", pack: "vi", bundled: false },
];

pub fn find_language(code: &str) -> Option<&'static LanguageEntry> {
    let norm = code.trim().to_ascii_lowercase();
    let base = norm.split(['-', '_']).next().unwrap_or(&norm);
    // Map generic Norwegian "no" from tinylid to Bokmål ("nb").
    let lookup = if base == "no" { "nb" } else { base };
    LANGUAGES
        .iter()
        .find(|l| l.code.eq_ignore_ascii_case(lookup))
}

pub fn language_display_name(code: &str) -> &'static str {
    if code.eq_ignore_ascii_case(AUTO_LANGUAGE) {
        return "Auto-detect";
    }
    find_language(code).map_or("Auto-detect", |l| l.name)
}

pub fn pack_for_language(code: &str) -> &'static str {
    if code.eq_ignore_ascii_case(AUTO_LANGUAGE) {
        return BUNDLED_PACK_ID;
    }
    find_language(code).map_or(BUNDLED_PACK_ID, |l| l.pack)
}

pub fn pack_is_local(pack_id: &str) -> bool {
    if pack_id == BUNDLED_PACK_ID {
        return true;
    }
    file_non_empty(&pack_file_path(pack_id))
}

pub fn pack_file_path(pack_id: &str) -> PathBuf {
    models_dir().join(format!("{pack_id}.tzf"))
}

fn file_non_empty(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 1024)
        .unwrap_or(false)
}

#[derive(Clone, Debug)]
pub struct ModelProgress {
    pub stage: String,
    pub fraction: Option<f32>,
}

/// Manages bundled and on-demand TinyASR packs plus the bundled 78-language TinyLID model.
pub struct ModelStore {
    vad_bytes: Vec<u8>,
    lid: Arc<lid::Model>,
    packs: Mutex<HashMap<String, Arc<Models>>>,
    threads: usize,
}

impl ModelStore {
    /// Loads the embedded Silero VAD, TinyLID (78 languages), and bundled `en-es-it-pt` TinyASR
    /// model straight from executable memory with zero network access.
    pub fn load_bundled() -> Result<Arc<Self>, String> {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 4))
            .unwrap_or(2);

        let vad_bytes = gunzip_bytes(BUNDLED_VAD_GZ, "Silero VAD")?;
        let asr_bytes = gunzip_bytes(BUNDLED_ASR_GZ, "TinyASR")?;
        let lid_bytes = gunzip_bytes(BUNDLED_LID_GZ, "TinyLID")?;

        let mut models = Models::load(tinyasr::Files {
            asr: &asr_bytes,
            vad: &vad_bytes,
        })
        .map_err(|e| format!("Failed to load bundled TinyASR: {e}"))?;
        models.set_threads(threads);

        let mut lid_model = lid::Model::from_bytes(&lid_bytes)
            .map_err(|e| format!("Failed to load bundled TinyLID: {e}"))?;
        lid_model
            .set_vad(&vad_bytes)
            .map_err(|e| format!("Failed to bind VAD to TinyLID: {e}"))?;
        lid_model.set_threads(threads);

        let mut packs = HashMap::new();
        packs.insert(BUNDLED_PACK_ID.to_string(), Arc::new(models));

        Ok(Arc::new(Self {
            vad_bytes,
            lid: Arc::new(lid_model),
            packs: Mutex::new(packs),
            threads,
        }))
    }

    pub fn bundled_models(&self) -> Arc<Models> {
        self.packs
            .lock()
            .expect("model cache poisoned")
            .get(BUNDLED_PACK_ID)
            .expect("bundled pack always loaded")
            .clone()
    }

    pub fn cached_pack(&self, pack_id: &str) -> Option<Arc<Models>> {
        self.packs
            .lock()
            .ok()
            .and_then(|map| map.get(pack_id).cloned())
    }

    /// Identifies the spoken language in 16 kHz mono audio using bundled TinyLID + Silero VAD.
    /// Returns the matching TinyASR `LanguageEntry` and confidence probability (`0.0..=1.0`).
    pub fn detect_language(&self, audio_16k: &[f32]) -> Option<(&'static LanguageEntry, f32)> {
        if audio_16k.len() < 4_800 {
            return None;
        }
        let speech = self.lid.speech(audio_16k).unwrap_or_else(|| audio_16k.to_vec());
        if speech.len() < 3_200 {
            return None;
        }
        let probs = self.lid.predict_parallel(&speech, LidMode::Fast);
        for (code, prob) in self.lid.top(&probs, 4) {
            if let Some(entry) = find_language(code) {
                return Some((entry, prob));
            }
        }
        None
    }

    /// Returns the requested TinyASR pack from memory, local disk cache, or downloads it once
    /// from HuggingFace `TelegramMessenger/TinyASR` (with automatic retries) and caches it.
    pub fn ensure_pack(
        &self,
        pack_id: &str,
        mut on_progress: impl FnMut(ModelProgress),
    ) -> Result<Arc<Models>, String> {
        if let Some(cached) = self.cached_pack(pack_id) {
            return Ok(cached);
        }

        let path = pack_file_path(pack_id);
        if !file_non_empty(&path) {
            let dir = models_dir();
            fs::create_dir_all(&dir).map_err(|e| format!("Failed to create models folder: {e}"))?;
            let url = format!("{HF_BASE_URL}/{pack_id}.tzf.gz");
            download_and_gunzip(&url, &path, pack_id, &mut on_progress)?;
        }

        on_progress(ModelProgress {
            stage: format!("Loading {pack_id}…"),
            fraction: Some(1.0),
        });

        let asr_bytes =
            fs::read(&path).map_err(|e| format!("Failed to read {pack_id} model file: {e}"))?;
        let mut models = Models::load(tinyasr::Files {
            asr: &asr_bytes,
            vad: &self.vad_bytes,
        })
        .map_err(|e| format!("Failed to load {pack_id}: {e}"))?;
        models.set_threads(self.threads);

        let arc = Arc::new(models);
        if let Ok(mut map) = self.packs.lock() {
            map.insert(pack_id.to_string(), Arc::clone(&arc));
        }
        Ok(arc)
    }
}

fn gunzip_bytes(gz: &[u8], label: &str) -> Result<Vec<u8>, String> {
    let mut decoder = GzDecoder::new(gz);
    let mut out = Vec::new();
    decoder
        .read_to_end(&mut out)
        .map_err(|e| format!("Failed to decompress bundled {label}: {e}"))?;
    Ok(out)
}

fn download_and_gunzip(
    url: &str,
    dest: &Path,
    label: &str,
    on_progress: &mut impl FnMut(ModelProgress),
) -> Result<(), String> {
    let mut last_err = String::new();
    for attempt in 1..=MAX_DOWNLOAD_ATTEMPTS {
        if attempt > 1 {
            on_progress(ModelProgress {
                stage: format!("Retrying {label} ({attempt}/{MAX_DOWNLOAD_ATTEMPTS})…"),
                fraction: Some(0.0),
            });
            thread::sleep(Duration::from_millis(900 * attempt as u64));
        }
        match download_and_gunzip_once(url, dest, label, attempt, on_progress) {
            Ok(()) => return Ok(()),
            Err(err) => {
                eprintln!(
                    "download attempt {attempt}/{MAX_DOWNLOAD_ATTEMPTS} for {label} failed: {err}"
                );
                last_err = err;
            }
        }
    }
    Err(last_err)
}

fn friendly_ureq_error(err: &ureq::Error) -> String {
    match err {
        ureq::Error::Status(code, resp) => format!("HTTP {code} {}", resp.status_text()),
        ureq::Error::Transport(t) => {
            if let Some(msg) = t.message() {
                format!("{:?}: {msg}", t.kind())
            } else {
                format!("{:?}", t.kind())
            }
        }
    }
}

fn download_and_gunzip_once(
    url: &str,
    dest: &Path,
    label: &str,
    attempt: usize,
    on_progress: &mut impl FnMut(ModelProgress),
) -> Result<(), String> {
    on_progress(ModelProgress {
        stage: format!("Connecting for {label}…"),
        fraction: Some(0.0),
    });

    let agent = ureq::AgentBuilder::new()
        .redirects(10)
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(45))
        .user_agent("dictate-tinyasr/0.1")
        .build();

    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("Download failed for {label} ({})", friendly_ureq_error(&e)))?;

    let total = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok());

    let part_path = dest.with_extension(format!("part.{}.{attempt}", std::process::id()));
    let _ = fs::remove_file(&part_path);

    let result: Result<(), String> = (|| {
        struct BorrowedCounting<'a, R, F> {
            inner: R,
            read: u64,
            total: Option<u64>,
            label: &'a str,
            last_reported: u64,
            on_progress: &'a mut F,
        }
        impl<R: Read, F: FnMut(ModelProgress)> Read for BorrowedCounting<'_, R, F> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = self.inner.read(buf)?;
                self.read += n as u64;
                if self.read.saturating_sub(self.last_reported) >= 128 * 1024 || n == 0 {
                    self.last_reported = self.read;
                    let mb = self.read as f64 / (1024.0 * 1024.0);
                    let (stage, fraction) = match self.total {
                        Some(total) if total > 0 => {
                            let total_mb = total as f64 / (1024.0 * 1024.0);
                            (
                                format!("Downloading {} ({mb:.1} / {total_mb:.1} MB)", self.label),
                                Some((self.read as f32 / total as f32).clamp(0.0, 1.0)),
                            )
                        }
                        _ => (format!("Downloading {} ({mb:.1} MB)", self.label), None),
                    };
                    (self.on_progress)(ModelProgress { stage, fraction });
                }
                Ok(n)
            }
        }

        let reader = BorrowedCounting {
            inner: resp.into_reader(),
            read: 0,
            total,
            label,
            last_reported: 0,
            on_progress,
        };
        let mut decoder = GzDecoder::new(reader);
        let mut out = File::create(&part_path)
            .map_err(|e| format!("Cannot create temp file for {label}: {e}"))?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = decoder
                .read(&mut buf)
                .map_err(|e| format!("Connection interrupted for {label}: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("Disk write error for {label}: {e}"))?;
        }
        out.flush()
            .map_err(|e| format!("Flush failed for {label}: {e}"))?;
        Ok(())
    })();

    if let Err(err) = result {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }

    let _ = fs::remove_file(dest);
    fs::rename(&part_path, dest).map_err(|e| format!("Finalize {label}: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_models_and_lid_load_offline() {
        let store = ModelStore::load_bundled().expect("bundled models load");
        let bundled = store.bundled_models();
        let bundled_langs = bundled.langs();
        assert!(bundled_langs.contains(&"en"));
        assert!(bundled_langs.contains(&"es"));
        assert!(LANGUAGES.len() >= 74);
        assert_eq!(find_language("ur").unwrap().pack, "hi-mr-ur");
        assert_eq!(find_language("no").unwrap().code, "nb");
    }
}
