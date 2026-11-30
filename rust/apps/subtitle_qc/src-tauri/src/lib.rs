//! Subtitle QC without the window: recognition (whisper.cpp), media (ffmpeg), the subtitle
//! document and its session, exports and Ollama summaries. `main.rs` only passes calls through.

pub mod asr;
pub mod document;
pub mod error;
pub mod export;
pub mod media;
pub mod models;
pub mod ollama;
pub mod session;
pub mod settings;
pub mod workspace;
