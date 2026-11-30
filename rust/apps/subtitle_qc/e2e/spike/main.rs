// Spike: ffmpeg decode -> whisper.cpp (whisper-rs). usage:
//   sqc-spike <model.bin> <media> <lang|auto> <gpu:0|1> <threads> <beam> [runs]
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Instant;

use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

unsafe extern "C" fn quiet(level: whisper_rs::whisper_rs_sys::ggml_log_level, text: *const std::ffi::c_char, _: *mut std::ffi::c_void) {
    if level >= 3 || std::env::var_os("SPIKE_LOG").is_some() {
        let t = std::ffi::CStr::from_ptr(text).to_string_lossy();
        eprint!("[{level}] {t}");
    }
}

fn decode(path: &str) -> Vec<f32> {
    let mut child = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i", path, "-vn", "-ac", "1", "-ar", "16000", "-f", "f32le", "-"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("ffmpeg");
    let mut bytes = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut bytes).unwrap();
    assert!(child.wait().unwrap().success(), "ffmpeg failed");
    bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (model, media, lang) = (&a[0], &a[1], a[2].clone());
    let gpu = a[3] == "1";
    let threads: i32 = a[4].parse().unwrap();
    let beam: i32 = a[5].parse().unwrap();
    let runs: usize = a.get(6).map(|v| v.parse().unwrap()).unwrap_or(1);

    unsafe {
        whisper_rs::whisper_rs_sys::whisper_log_set(Some(quiet), std::ptr::null_mut());
        whisper_rs::whisper_rs_sys::ggml_log_set(Some(quiet), std::ptr::null_mut());
    }

    let t = Instant::now();
    let audio = decode(media);
    let secs = audio.len() as f64 / 16000.0;
    let peak = audio.iter().fold(0f32, |m, v| m.max(v.abs()));
    println!("decode_s={:.2} audio_s={:.2} peak={:.5}", t.elapsed().as_secs_f64(), secs, peak);
    println!("system_info={}", whisper_rs::print_system_info());

    let t = Instant::now();
    let mut cp = WhisperContextParameters::new();
    cp.use_gpu(gpu);
    let ctx = WhisperContext::new_with_params(model, cp).expect("load model");
    let mut state = ctx.create_state().expect("state");
    println!("load_s={:.2}", t.elapsed().as_secs_f64());

    for run in 0..runs {
        let strategy = if beam > 1 {
            SamplingStrategy::BeamSearch { beam_size: beam, patience: -1.0 }
        } else {
            SamplingStrategy::Greedy { best_of: 5 }
        };
        let mut p = FullParams::new(strategy);
        p.set_n_threads(threads);
        p.set_language(Some(lang.as_str()));
        p.set_print_special(false);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_timestamps(false);
        let t = Instant::now();
        state.full(p, &audio).expect("full");
        let el = t.elapsed().as_secs_f64();
        let lang_id = state.full_lang_id_from_state();
        println!(
            "run={run} transcribe_s={:.2} x_realtime={:.1} lang={:?} segments={}",
            el,
            secs / el,
            whisper_rs::get_lang_str(lang_id),
            state.full_n_segments()
        );
    }
    for seg in state.as_iter() {
        println!(
            "[{:7.2} --> {:7.2}] nsp={:.2} {}",
            seg.start_timestamp() as f64 / 100.0,
            seg.end_timestamp() as f64 / 100.0,
            seg.no_speech_probability(),
            seg.to_str_lossy().unwrap().trim()
        );
    }
}
