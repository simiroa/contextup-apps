//! Speech recognition with whisper.cpp (whisper-rs).
//!
//! whisper.cpp is behind the `asr` feature, which tauri.conf.json turns on for the app. It is off
//! for `cargo test --workspace`: whisper-rs-sys adds more than a hundred link search paths, cargo
//! puts them on every test's PATH, and PATH then grows past what cmd.exe accepts (it broke
//! another app's tests). The self-test fails in an exe built without it.

#![cfg_attr(not(feature = "asr"), allow(dead_code, unused_imports))]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::document::Segment;
use crate::error::{Error, Result};
use crate::media::SAMPLE_RATE;

/// Which GPU path this exe was built with ("" for the CPU-only release).
pub const GPU_BACKEND: &str = if cfg!(feature = "cuda") {
    "cuda"
} else if cfg!(feature = "vulkan") {
    "vulkan"
} else {
    ""
};

/// Whether this build can recognize speech at all.
pub const AVAILABLE: bool = cfg!(feature = "asr");

const MAX_THREADS: usize = 8;

/// The release build requires AVX2 (set at compile time); without it the exe would crash.
pub fn cpu_supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("fma")
            && std::arch::is_x86_feature_detected!("f16c")
            && std::arch::is_x86_feature_detected!("bmi2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        true
    }
}

pub fn threads() -> i32 {
    // Half the logical processors (roughly the physical cores), and no more than eight:
    // whisper.cpp gets slower past that.
    let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
    (logical / 2).clamp(1, MAX_THREADS) as i32
}

#[derive(Debug, Clone)]
pub struct Request {
    pub model: PathBuf,
    /// A whisper language code, or None to detect it.
    pub language: Option<String>,
    /// Translate into English.
    pub translate: bool,
    pub gpu: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Transcript {
    pub segments: Vec<Segment>,
    pub language: String,
    /// 1.0 when the language was chosen by the user.
    pub language_probability: f64,
    /// A GPU run was asked for, but the model loaded on the CPU.
    pub fell_back_to_cpu: bool,
}

/// Text whisper writes where there is no speech.
fn is_noise_marker(text: &str, no_speech_probability: f32) -> bool {
    let bracketed = (text.starts_with('[') && text.ends_with(']')) || (text.starts_with('(') && text.ends_with(')'));
    text.eq_ignore_ascii_case("[BLANK_AUDIO]") || (bracketed && no_speech_probability > 0.6)
}

/// Seconds of audio to look at when detecting the language, starting where the sound starts.
fn language_window(samples: &[f32]) -> &[f32] {
    let start = samples.iter().position(|s| s.abs() >= 0.01).unwrap_or(0).saturating_sub(SAMPLE_RATE / 2);
    &samples[start..samples.len().min(start + 30 * SAMPLE_RATE)]
}

#[cfg(feature = "asr")]
pub use whisper::Engine;

#[cfg(not(feature = "asr"))]
#[derive(Default)]
pub struct Engine;

#[cfg(not(feature = "asr"))]
impl Engine {
    pub fn transcribe(&self, _: &Request, _: &[f32], _: Arc<AtomicBool>, _: impl FnMut(f64) + 'static) -> Result<Transcript> {
        Err(Error::new("asr_missing", ""))
    }
}

#[cfg(feature = "asr")]
mod whisper {
    use std::ffi::{c_char, c_void, CStr};
    use std::path::Path;
    use std::sync::{Mutex, Once};

    use whisper_rs::whisper_rs_sys as sys;
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

    use super::*;

    const BEAM: i32 = 5;

    /// Set while a run is being cancelled: what whisper.cpp says about the stop is not a fault.
    static STOPPING: AtomicBool = AtomicBool::new(false);

    /// whisper.cpp writes to stderr, which the hub records as errors; keep only its warnings and
    /// errors, as log records.
    unsafe extern "C" fn forward_log(level: sys::ggml_log_level, text: *const c_char, _: *mut c_void) {
        if text.is_null() || level < sys::ggml_log_level_GGML_LOG_LEVEL_WARN || level > sys::ggml_log_level_GGML_LOG_LEVEL_ERROR {
            return;
        }
        if STOPPING.load(Ordering::SeqCst) {
            return;
        }
        // SAFETY: whisper.cpp and ggml pass NUL-terminated strings.
        let line = unsafe { CStr::from_ptr(text) }.to_string_lossy();
        let line = line.trim();
        if !line.is_empty() {
            log::warn!("whisper.cpp: {line}");
        }
    }

    fn quiet_library() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| unsafe {
            sys::whisper_log_set(Some(forward_log), std::ptr::null_mut());
            sys::ggml_log_set(Some(forward_log), std::ptr::null_mut());
        });
    }

    /// Stops `full()` once the flag is set. whisper-rs' own `set_abort_callback_safe` casts its
    /// user data to the wrong type, so it is not used.
    unsafe extern "C" fn aborted(flag: *mut c_void) -> bool {
        // SAFETY: `flag` is the AtomicBool that outlives the `full()` call.
        let stop = unsafe { &*(flag as *const AtomicBool) }.load(Ordering::SeqCst);
        if stop {
            STOPPING.store(true, Ordering::SeqCst);
        }
        stop
    }

    struct Loaded {
        model: PathBuf,
        gpu: bool,
        fell_back: bool,
        context: WhisperContext,
    }

    /// Keeps the last model loaded, so a queue does not reload it for every file.
    #[derive(Default)]
    pub struct Engine {
        loaded: Mutex<Option<Loaded>>,
    }

    fn load(model: &Path, gpu: bool) -> Result<(WhisperContext, bool)> {
        let open = |gpu: bool| {
            let mut parameters = WhisperContextParameters::new();
            parameters.use_gpu(gpu);
            WhisperContext::new_with_params(model, parameters)
        };
        match open(gpu) {
            Ok(context) => Ok((context, false)),
            Err(e) if gpu => {
                log::warn!("the model did not load on the GPU ({e}); using the CPU");
                open(false).map(|c| (c, true)).map_err(|e| Error::new("model_load", e.to_string()))
            }
            Err(e) => Err(Error::new("model_load", e.to_string())),
        }
    }

    impl Engine {
        /// Transcribe 16 kHz mono samples. `progress` gets 0..1.
        pub fn transcribe(
            &self,
            request: &Request,
            samples: &[f32],
            cancel: Arc<AtomicBool>,
            progress: impl FnMut(f64) + 'static,
        ) -> Result<Transcript> {
            if !cpu_supported() {
                return Err(Error::new("cpu_unsupported", ""));
            }
            quiet_library();
            STOPPING.store(false, Ordering::SeqCst);
            let gpu = request.gpu && !GPU_BACKEND.is_empty();
            let mut slot = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
            let reusable = slot.as_ref().is_some_and(|l| l.model == request.model && l.gpu == gpu);
            if !reusable {
                *slot = None;
                let (context, fell_back) = load(&request.model, gpu)?;
                log::info!("loaded {} (GPU: {})", request.model.display(), gpu && !fell_back);
                *slot = Some(Loaded { model: request.model.clone(), gpu, fell_back, context });
            }
            let loaded = slot.as_ref().expect("just loaded");
            if cancel.load(Ordering::SeqCst) {
                return Err(Error::cancelled());
            }
            let failed = |e: whisper_rs::WhisperError| {
                if cancel.load(Ordering::SeqCst) {
                    Error::cancelled()
                } else {
                    Error::new("transcribe_failed", e.to_string())
                }
            };
            let mut state = loaded.context.create_state().map_err(failed)?;
            let threads = threads();
            let english_only = !loaded.context.is_multilingual();

            let (language, probability) = match &request.language {
                Some(code) => (code.clone(), 1.0),
                None if english_only => ("en".to_string(), 1.0),
                None => {
                    state.pcm_to_mel(language_window(samples), threads as usize).map_err(failed)?;
                    let (id, probabilities) = state.lang_detect(0, threads as usize).map_err(failed)?;
                    let code = whisper_rs::get_lang_str(id).unwrap_or("en").to_string();
                    let probability = usize::try_from(id).ok().and_then(|i| probabilities.get(i)).copied().unwrap_or(0.0);
                    (code, f64::from(probability))
                }
            };

            let mut parameters = FullParams::new(SamplingStrategy::BeamSearch { beam_size: BEAM, patience: -1.0 });
            parameters.set_n_threads(threads);
            parameters.set_translate(request.translate);
            parameters.set_language(Some(language.as_str()));
            parameters.set_print_special(false);
            parameters.set_print_progress(false);
            parameters.set_print_realtime(false);
            parameters.set_print_timestamps(false);
            let mut progress = progress;
            parameters.set_progress_callback_safe(move |percent: i32| progress(f64::from(percent.clamp(0, 100)) / 100.0));
            // SAFETY: `cancel` is held until `full()` returns.
            unsafe {
                parameters.set_abort_callback(Some(aborted));
                parameters.set_abort_callback_user_data(Arc::as_ptr(&cancel) as *mut c_void);
            }
            state.full(parameters, samples).map_err(failed)?;
            if cancel.load(Ordering::SeqCst) {
                return Err(Error::cancelled());
            }

            let duration = samples.len() as f64 / SAMPLE_RATE as f64;
            let mut segments = Vec::new();
            for segment in state.as_iter() {
                let text = segment.to_str_lossy().map_err(failed)?.replace('\u{fffd}', "");
                let text = text.trim();
                if text.is_empty() || is_noise_marker(text, segment.no_speech_probability()) {
                    continue;
                }
                // whisper.cpp counts in hundredths of a second.
                let start = (segment.start_timestamp() as f64 / 100.0).clamp(0.0, duration);
                let end = (segment.end_timestamp() as f64 / 100.0).clamp(start, duration);
                segments.push(Segment::new(start, end, text, true));
            }
            crate::document::normalize(&mut segments);
            Ok(Transcript {
                segments,
                language,
                language_probability: probability,
                fell_back_to_cpu: loaded.fell_back,
            })
        }
    }
}

/// Proves whisper.cpp is linked in and answers.
pub fn check_library() -> std::result::Result<(), String> {
    #[cfg(feature = "asr")]
    {
        if whisper_rs::get_lang_id("ko").is_none() {
            return Err("whisper.cpp does not know Korean".into());
        }
        Ok(())
    }
    #[cfg(not(feature = "asr"))]
    {
        Err("built without speech recognition (the asr feature)".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_what_whisper_writes_over_silence() {
        assert!(is_noise_marker("[BLANK_AUDIO]", 0.0));
        assert!(is_noise_marker("(silence)", 0.9));
        assert!(!is_noise_marker("(laughs)", 0.1), "an annotation over real sound stays");
        assert!(!is_noise_marker("Hello [world]", 0.9));
        assert!(!is_noise_marker("Thank you.", 0.9));
    }

    #[test]
    fn language_detection_skips_leading_silence() {
        let mut samples = vec![0.0f32; SAMPLE_RATE * 100];
        samples[SAMPLE_RATE * 60] = 0.5;
        let window = language_window(&samples);
        assert_eq!(window.len(), 30 * SAMPLE_RATE);
        assert_eq!(window[SAMPLE_RATE / 2], 0.5);
        assert_eq!(language_window(&[0.0; 10]).len(), 10);
    }

    #[test]
    fn thread_count_stays_in_range() {
        assert!((1..=MAX_THREADS as i32).contains(&threads()));
    }
}
