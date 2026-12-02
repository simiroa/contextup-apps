//! Reading a page picture with a model on this computer, or with Windows OCR.
//!
//! The only servers ever contacted are on the loopback address: the pages are the user's
//! documents. Replies are streamed so that pausing drops the connection (the server then stops
//! working) and so that a model repeating itself is cut off early.

use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::Engine as _;
use serde::Serialize;
use serde_json::{json, Value};

use crate::model::{Engine, EngineKind, Problem};
use crate::{catalog, ppocr, structure, winrt};

const OLLAMA_URL: &str = "http://127.0.0.1:11434";
const OPENAI_URL: &str = "http://127.0.0.1:1234";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// A model loading for the first time on a computer without a GPU takes many minutes.
const REPLY_TIMEOUT: Duration = Duration::from_secs(1800);
const MAX_STREAM: u64 = 16 * 1024 * 1024;
const MAX_OUTPUT_TOKENS: u32 = 4096;

pub const PAGE_PROMPT: &str = "Transcribe this scanned page into Markdown. Copy the text exactly in its original \
language and spelling; never translate, correct, summarize or add anything. Keep page numbers and running headers \
where they are. Follow the natural reading order (multi-column: left column first; vertical text: right to left). \
Use # for headings and Markdown tables for tables. Output only the transcription.";

/// PaddleOCR-VL understands only its own short task names. With this one it gives plain lines,
/// tables included.
const PADDLE_PROMPT: &str = "OCR:";

fn is_paddle(model: &str) -> bool {
    model.to_ascii_lowercase().contains("paddleocr-vl")
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub text: String,
    /// The reply hit the length limit.
    pub truncated: bool,
    /// The model repeated itself and was stopped.
    pub looped: bool,
    /// The structure add-on is there but failed, so these are plain lines.
    pub unarranged: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    /// Empty when the engine answers.
    pub problem: Option<Problem>,
    /// Models that can read pictures; for Windows OCR, language tags.
    pub models: Vec<String>,
}

/// A tail that is one unit written again and again. Long enough that dot leaders and table
/// rules do not count.
pub fn is_looping(text: &str) -> bool {
    let tail: Vec<char> = {
        let mut last: Vec<char> = text.chars().rev().take(3200).collect();
        last.reverse();
        last
    };
    let n = tail.len();
    (1..=800.min(n / 3)).any(|period| {
        let needed = (3 * period).max(600);
        let mut run = period;
        while run < n && tail[n - 1 - (run - period)] == tail[n - 1 - run] {
            run += 1;
        }
        run >= needed
    })
}

/// Models like to wrap the page in a code fence.
pub fn unfence(text: &str) -> String {
    let mut text = text.rsplit("</think>").next().unwrap_or(text).trim();
    if let Some(rest) = text.strip_prefix("```") {
        let first_line = rest.find('\n').map_or(rest.len(), |i| i + 1);
        if matches!(rest[..first_line].trim(), "" | "markdown" | "md") {
            text = rest[first_line..].trim_end().strip_suffix("```").unwrap_or(&rest[first_line..]).trim();
        }
    }
    text.to_string()
}

fn base(url: &str, usual: &str) -> Result<String, Problem> {
    let url = url.trim().trim_end_matches('/');
    let url = if url.is_empty() { usual } else { url }.trim_end_matches("/v1");
    let host = url.strip_prefix("http://").map(|rest| rest.split('/').next().unwrap_or(""));
    let name = host.map(|h| h.rsplit_once(':').map_or(h, |(name, _)| name));
    match name {
        // "localhost" would try ::1 first, where Ollama does not listen.
        Some("localhost") => Ok(url.replacen("localhost", "127.0.0.1", 1)),
        Some("127.0.0.1" | "[::1]") => Ok(url.to_string()),
        _ => Err(Problem::new("not_local", url)),
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            // No proxy and no redirects: the page goes to this address and nowhere else.
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(timeout))
            .build(),
    )
}

fn failure(error: ureq::Error, base: &str) -> Problem {
    match error {
        ureq::Error::Timeout(ureq::Timeout::Connect) | ureq::Error::ConnectionFailed | ureq::Error::HostNotFound => Problem::new("engine_off", base),
        ureq::Error::Timeout(_) => Problem::new("engine_timeout", base),
        ureq::Error::Io(e) if matches!(e.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::TimedOut) => Problem::new("engine_off", base),
        other => Problem::new("engine_error", other),
    }
}

fn refusal(status: u16, body: &str) -> Problem {
    let reason = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"].as_str().or_else(|| v["error"]["message"].as_str()).map(str::to_string));
    match reason {
        Some(reason) if status == 404 && reason.contains("not found") => Problem::new("model_missing", reason),
        Some(reason) => Problem::new("engine_error", reason),
        None => Problem::new("engine_error", format!("HTTP {status}")),
    }
}

fn json_of(response: Result<ureq::http::Response<ureq::Body>, ureq::Error>, base: &str) -> Result<Value, Problem> {
    let response = response.map_err(|e| failure(e, base))?;
    let status = response.status().as_u16();
    let mut text = String::new();
    response.into_body().into_reader().take(MAX_STREAM).read_to_string(&mut text).map_err(|e| Problem::new("engine_error", e))?;
    if status != 200 {
        return Err(refusal(status, &text));
    }
    serde_json::from_str(&text).map_err(|_| Problem::new("engine_error", format!("{base} is not the expected server")))
}

fn get(base: &str, path: &str) -> Result<Value, Problem> {
    json_of(agent(Duration::from_secs(10)).get(format!("{base}{path}")).call(), base)
}

pub fn health(engine: &Engine) -> Health {
    let listed = || -> Result<Vec<String>, Problem> {
        match engine.kind {
            EngineKind::Ppocr => {
                if catalog::installed(&catalog::folder(), &catalog::PPOCR_FILES) { Ok(vec!["ko".into()]) } else { Err(Problem::new("not_downloaded", "")) }
            }
            EngineKind::Windows => {
                let tags = winrt::ocr_languages();
                if tags.is_empty() { Err(Problem::new("no_recognizer", "")) } else { Ok(tags) }
            }
            EngineKind::Openai => {
                let base = base(&engine.url, OPENAI_URL)?;
                let reply = get(&base, "/v1/models")?;
                Ok(reply["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(str::to_string)).collect())
            }
            EngineKind::Ollama => {
                let base = base(&engine.url, OLLAMA_URL)?;
                let tags = get(&base, "/api/tags")?;
                let mut models = Vec::new();
                for model in tags["models"].as_array().into_iter().flatten() {
                    let Some(name) = model["name"].as_str() else { continue };
                    if is_remote(model) {
                        continue;
                    }
                    let capabilities = match model.get("capabilities") {
                        Some(c) => c.clone(),
                        None => json_of(
                            agent(Duration::from_secs(10))
                                .post(format!("{base}/api/show"))
                                .header("Content-Type", "application/json")
                                .send(json!({ "model": name }).to_string()),
                            &base,
                        )?["capabilities"]
                            .clone(),
                    };
                    if capabilities.as_array().is_some_and(|c| c.iter().any(|v| v == "vision")) {
                        models.push(name.to_string());
                    }
                }
                models.sort();
                if models.is_empty() { Err(Problem::new("no_vision_model", base)) } else { Ok(models) }
            }
        }
    };
    match listed() {
        Ok(models) => Health { problem: None, models },
        Err(problem) => Health { problem: Some(problem), models: Vec::new() },
    }
}

/// Ollama's "cloud" models are listed like local ones but send the picture to a server.
fn is_remote(model: &Value) -> bool {
    let name = model["name"].as_str().unwrap_or("");
    model["remote_host"].is_string() || model["remote_model"].is_string() || name.ends_with("-cloud") || name.ends_with(":cloud")
}

/// Where Ollama has the model: "gpu", "part" (some on the processor) or "cpu".
pub fn placement(engine: &Engine) -> Option<&'static str> {
    if engine.kind != EngineKind::Ollama {
        return None;
    }
    let running = get(&base(&engine.url, OLLAMA_URL).ok()?, "/api/ps").ok()?;
    let model = running["models"].as_array()?.iter().find(|m| m["name"] == engine.model.as_str())?;
    let (size, vram) = (model["size"].as_u64()?, model["size_vram"].as_u64()?);
    Some(if vram == 0 { "cpu" } else if vram < size * 9 / 10 { "part" } else { "gpu" })
}

/// Ask Ollama to download a model. Ollama fetches it; the app only watches.
pub fn pull(url: &str, model: &str, cancel: &AtomicBool, progress: impl Fn(u64, u64)) -> Result<(), Problem> {
    let base = base(url, OLLAMA_URL)?;
    let response = agent(Duration::from_secs(6 * 3600))
        .post(format!("{base}/api/pull"))
        .header("Content-Type", "application/json")
        .send(json!({ "model": model, "stream": true }).to_string())
        .map_err(|e| failure(e, &base))?;
    let status = response.status().as_u16();
    let reader = response.into_body().into_reader();
    if status != 200 {
        let mut text = String::new();
        let _ = reader.take(MAX_STREAM).read_to_string(&mut text);
        return Err(refusal(status, &text));
    }
    for line in BufReader::new(reader.take(MAX_STREAM)).lines() {
        if cancel.load(Ordering::SeqCst) {
            // Dropping the connection stops the pull; Ollama resumes it next time.
            return Err(Problem::new("cancelled", ""));
        }
        let line = line.map_err(|e| Problem::new("download", e))?;
        let Ok(chunk) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(error) = chunk["error"].as_str() {
            return Err(Problem::new("download", error));
        }
        if let (Some(done), Some(total)) = (chunk["completed"].as_u64(), chunk["total"].as_u64()) {
            progress(done, total);
        }
        if chunk["status"] == "success" {
            return Ok(());
        }
    }
    Err(Problem::new("download", "the download ended early"))
}

/// Collect a streamed reply. `step` turns one line into (new text, finished, hit the limit).
fn stream(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    base: &str,
    cancel: &AtomicBool,
    step: impl Fn(&str) -> Result<(String, bool, bool), Problem>,
) -> Result<Reading, Problem> {
    let response = response.map_err(|e| failure(e, base))?;
    let status = response.status().as_u16();
    if status != 200 {
        let mut text = String::new();
        let _ = response.into_body().into_reader().take(MAX_STREAM).read_to_string(&mut text);
        return Err(refusal(status, &text));
    }
    let mut reading = Reading::default();
    let mut checked = 0;
    for line in BufReader::new(response.into_body().into_reader().take(MAX_STREAM)).lines() {
        if cancel.load(Ordering::SeqCst) {
            return Err(Problem::new("cancelled", ""));
        }
        let line = line.map_err(|e| Problem::new("engine_error", e))?;
        if line.trim().is_empty() {
            continue;
        }
        let (text, done, limit) = step(&line)?;
        reading.text.push_str(&text);
        reading.truncated |= limit;
        if reading.text.len() > checked + 200 {
            checked = reading.text.len();
            if is_looping(&reading.text) {
                reading.looped = true;
                return Ok(reading);
            }
        }
        if done {
            reading.looped = is_looping(&reading.text);
            return Ok(reading);
        }
    }
    Err(Problem::new("engine_error", "the reply ended early"))
}

fn ollama_step(line: &str) -> Result<(String, bool, bool), Problem> {
    let chunk: Value = serde_json::from_str(line).map_err(|_| Problem::new("engine_error", "unreadable reply"))?;
    if let Some(error) = chunk["error"].as_str() {
        return Err(Problem::new("engine_error", error));
    }
    let done = chunk["done"] == true;
    Ok((chunk["message"]["content"].as_str().unwrap_or("").into(), done, chunk["done_reason"] == "length"))
}

fn openai_step(line: &str) -> Result<(String, bool, bool), Problem> {
    let Some(data) = line.strip_prefix("data:").map(str::trim) else { return Ok((String::new(), false, false)) };
    if data == "[DONE]" {
        return Ok((String::new(), true, false));
    }
    let chunk: Value = serde_json::from_str(data).map_err(|_| Problem::new("engine_error", "unreadable reply"))?;
    if let Some(error) = chunk["error"]["message"].as_str() {
        return Err(Problem::new("engine_error", error));
    }
    let choice = &chunk["choices"][0];
    Ok((choice["delta"]["content"].as_str().unwrap_or("").into(), false, choice["finish_reason"] == "length"))
}

/// Ask a model something, with or without a picture. `penalty` discourages repeating.
pub fn ask(engine: &Engine, prompt: &str, jpeg: Option<&[u8]>, penalty: bool, cancel: &AtomicBool) -> Result<Reading, Problem> {
    if engine.model.is_empty() {
        return Err(Problem::new("no_model", ""));
    }
    let paddle = is_paddle(&engine.model);
    if paddle && jpeg.is_none() {
        return Err(Problem::new("cannot_answer", &engine.model));
    }
    let prompt = if paddle { PADDLE_PROMPT } else { prompt };
    if is_remote(&json!({ "name": engine.model })) {
        return Err(Problem::new("not_local", &engine.model));
    }
    let picture = jpeg.map(|b| base64::engine::general_purpose::STANDARD.encode(b));
    let mut reading = match engine.kind {
        EngineKind::Windows | EngineKind::Ppocr => return Err(Problem::new("cannot_answer", "")),
        EngineKind::Ollama => {
            let base = base(&engine.url, OLLAMA_URL)?;
            let mut message = json!({ "role": "user", "content": prompt });
            if let Some(picture) = picture {
                message["images"] = json!([picture]);
            }
            let mut options = json!({ "temperature": 0, "num_ctx": if jpeg.is_some() { 8192 } else { 16384 }, "num_predict": MAX_OUTPUT_TOKENS });
            if penalty {
                options["repeat_penalty"] = json!(1.15);
            }
            let mut body = json!({ "model": engine.model, "messages": [message], "stream": true, "options": options });
            if !paddle {
                body["think"] = json!(false);
            }
            let response = agent(REPLY_TIMEOUT).post(format!("{base}/api/chat")).header("Content-Type", "application/json").send(body.to_string());
            stream(response, &base, cancel, ollama_step)?
        }
        EngineKind::Openai => {
            let base = base(&engine.url, OPENAI_URL)?;
            let content = match picture {
                Some(picture) => json!([
                    { "type": "text", "text": prompt },
                    { "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{picture}") } }
                ]),
                None => json!(prompt),
            };
            let mut body = json!({ "model": engine.model, "messages": [{ "role": "user", "content": content }], "stream": true, "temperature": 0, "max_tokens": MAX_OUTPUT_TOKENS });
            if penalty {
                body["frequency_penalty"] = json!(0.3);
            }
            let response = agent(REPLY_TIMEOUT).post(format!("{base}/v1/chat/completions")).header("Content-Type", "application/json").send(body.to_string());
            stream(response, &base, cancel, openai_step)?
        }
    };
    reading.text = unfence(&reading.text);
    Ok(reading)
}

/// Read one page picture.
pub fn read(engine: &Engine, jpeg: &[u8], penalty: bool, cancel: &AtomicBool) -> Result<Reading, Problem> {
    if engine.kind == EngineKind::Windows {
        let language = if engine.model.is_empty() { winrt::ocr_languages().into_iter().next().unwrap_or_default() } else { engine.model.clone() };
        let text = winrt::ocr(jpeg, &language).map_err(|e| Problem::new("no_recognizer", e))?;
        return Ok(Reading { text: text.trim().to_string(), ..Default::default() });
    }
    if engine.kind == EngineKind::Ppocr {
        let folder = catalog::folder();
        if !catalog::installed(&folder, &catalog::PPOCR_FILES) {
            return Err(Problem::new("not_downloaded", ""));
        }
        let failed = |e: anyhow::Error| Problem::new("engine_error", format!("{e:#}"));
        let lines = ppocr::lines(&folder, jpeg).map_err(failed)?;
        let mut unarranged = false;
        if !lines.is_empty() && catalog::installed(&folder, &catalog::STRUCTURE_FILES) {
            let arranged = image::load_from_memory(jpeg).map_err(anyhow::Error::from).and_then(|p| structure::arrange(&folder, &p.into_rgb8(), lines.clone()));
            match arranged {
                Ok(Some(text)) => return Ok(Reading { text, ..Default::default() }),
                // Nothing to arrange (vertical pages often): the plain order below.
                Ok(None) => {}
                Err(e) => {
                    log::warn!("structure add-on: {e:#}");
                    unarranged = true;
                }
            }
        }
        return Ok(Reading { text: ppocr::plain(lines), unarranged, ..Default::default() });
    }
    ask(engine, PAGE_PROMPT, Some(jpeg), penalty, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repetition_is_caught_and_ordinary_pages_are_not() {
        let row = "| ………… | ………… | ………… |\n";
        assert!(is_looping(&row.repeat(40)));
        let paragraph = "바닷바람이 거세지면 어부들은 그물을 걷고 항구로 돌아왔다. 아침 안개가 걷히자 느티나무가 보였다.\n";
        assert!(is_looping(&format!("제목\n{}", paragraph.repeat(14))));
        assert!(!is_looping(&paragraph.repeat(2)));
        assert!(!is_looping(&format!("달맞이 {} 223", "…".repeat(200))), "dot leaders");
        let ordinary: String = (0..300).map(|i| format!("{i}번째 줄은 {}를 말한다.\n", i * 37 % 101)).collect();
        assert!(!is_looping(&ordinary));
    }

    #[test]
    fn code_fences_are_removed() {
        assert_eq!(unfence("```markdown\n# 제목\n\n본문\n```"), "# 제목\n\n본문");
        assert_eq!(unfence("<think>hm</think>\n본문"), "본문");
        assert_eq!(unfence("```rust\nfn a() {}\n```"), "```rust\nfn a() {}\n```", "a code listing on the page stays");
    }

    #[test]
    fn only_this_computer_is_contacted() {
        assert_eq!(base("", OLLAMA_URL).unwrap(), "http://127.0.0.1:11434");
        assert_eq!(base("http://localhost:1234/v1/", OPENAI_URL).unwrap(), "http://127.0.0.1:1234");
        for url in ["https://api.example.com", "http://192.168.0.5:11434", "http://127.0.0.1.example.com", "http://user@example.com"] {
            assert_eq!(base(url, OLLAMA_URL).unwrap_err().kind, "not_local", "{url}");
        }
    }

    #[test]
    fn cloud_models_are_not_offered() {
        assert!(is_remote(&json!({"name": "qwen3-vl:235b-cloud"})));
        assert!(is_remote(&json!({"name": "x", "remote_host": "https://ollama.com"})));
        assert!(!is_remote(&json!({"name": "qwen3.5:9b"})));
    }

    /// Against the Ollama on this computer: `SCANDESK_PULL=<model> cargo test -p scan_desk real_pull -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_pull() {
        let Ok(model) = std::env::var("SCANDESK_PULL") else { return };
        let started = std::time::Instant::now();
        let seen = std::cell::Cell::new((0, 0));
        pull("", &model, &AtomicBool::new(false), |done, total| seen.set((done, total))).unwrap();
        println!("pulled {model} in {:?}, last progress {:?}", started.elapsed(), seen.get());
    }

    #[test]
    fn both_stream_formats_are_read() {
        assert_eq!(ollama_step(r#"{"message":{"content":"가"},"done":false}"#).unwrap(), ("가".into(), false, false));
        assert_eq!(ollama_step(r#"{"done":true,"done_reason":"length"}"#).unwrap(), (String::new(), true, true));
        assert_eq!(openai_step(r#"data: {"choices":[{"delta":{"content":"나"}}]}"#).unwrap(), ("나".into(), false, false));
        assert_eq!(openai_step("data: [DONE]").unwrap(), (String::new(), true, false));
        assert_eq!(openai_step(": ping").unwrap(), (String::new(), false, false));
    }
}
