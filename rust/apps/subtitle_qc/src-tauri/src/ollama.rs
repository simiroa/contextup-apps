//! Meeting summaries from the user's own Ollama.

use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{json, Value};

use crate::error::{Error, Result};

pub const DEFAULT_URL: &str = "http://127.0.0.1:11434";
/// 1.0.3's instruction, plus the language to answer in.
pub const SUMMARY_INSTRUCTION: &str = "Summarize the meeting transcript. Return concise markdown with sections: Summary, Key Points, Action Items, Risks. Write in the same language as the transcript.";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const REPLY_TIMEOUT: Duration = Duration::from_secs(900);
const MAX_STREAM: u64 = 16 * 1024 * 1024;
const MAX_REPLY: usize = 400_000;
const SMALLEST_CONTEXT: usize = 4096;
const LARGEST_CONTEXT: usize = 32_768;

/// Ollama's default context is a few thousand tokens and it drops the rest without saying, so
/// ask for room for the whole transcript. Korean is about two characters a token.
pub fn context_tokens(transcript: &str) -> (usize, bool) {
    let needed = transcript.chars().count() / 2 + 2048;
    let rounded = needed.div_ceil(SMALLEST_CONTEXT) * SMALLEST_CONTEXT;
    (rounded.clamp(SMALLEST_CONTEXT, LARGEST_CONTEXT), needed > LARGEST_CONTEXT)
}

pub struct Ollama {
    base: String,
    agent: ureq::Agent,
}

impl Ollama {
    /// `url` empty means the default. Only plain http: this is for an Ollama of one's own.
    pub fn new(url: &str) -> Result<Self> {
        let url = url.trim();
        let base = if url.is_empty() { DEFAULT_URL } else { url }.trim_end_matches('/').to_string();
        if !base.starts_with("http://") {
            return Err(Error::new("ollama_url", base));
        }
        let config = ureq::Agent::config_builder()
            // No proxy and no redirects: the transcript goes to this address and nowhere else.
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(REPLY_TIMEOUT))
            .build();
        Ok(Self { base, agent: ureq::Agent::new_with_config(config) })
    }

    fn failure(&self, error: ureq::Error) -> Error {
        match error {
            ureq::Error::Timeout(ureq::Timeout::Connect) | ureq::Error::ConnectionFailed | ureq::Error::HostNotFound => {
                Error::new("ollama_off", &self.base)
            }
            ureq::Error::Timeout(_) => Error::new("ollama_timeout", &self.base),
            ureq::Error::Io(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionRefused
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::HostUnreachable
                        | std::io::ErrorKind::NetworkUnreachable
                ) =>
            {
                Error::new("ollama_off", &self.base)
            }
            other => Error::new("ollama_error", other.to_string()),
        }
    }

    /// Installed models in Ollama's order (newest first, as 1.0.3 listed them), without the ones
    /// that only make embeddings.
    pub fn models(&self) -> Result<Vec<String>> {
        let response = self.agent.get(format!("{}/api/tags", self.base)).call().map_err(|e| self.failure(e))?;
        let status = response.status().as_u16();
        let mut text = String::new();
        response
            .into_body()
            .into_reader()
            .take(MAX_STREAM)
            .read_to_string(&mut text)
            .map_err(|e| Error::new("ollama_error", e.to_string()))?;
        if status != 200 {
            return Err(refusal(status, &text));
        }
        let tags: Value = serde_json::from_str(&text).map_err(|_| Error::new("ollama_error", &self.base))?;
        let listed = tags["models"].as_array().ok_or_else(|| Error::new("ollama_error", &self.base))?;
        Ok(listed
            .iter()
            .filter(|m| !m["capabilities"].as_array().is_some_and(|c| !c.is_empty() && !c.iter().any(|v| v == "completion")))
            .filter_map(|m| m["name"].as_str().or_else(|| m["model"].as_str()))
            .map(str::to_string)
            .collect())
    }

    /// Summarize `transcript`. Streamed, so `partial` sees the text grow and `cancel` can drop
    /// the connection, which makes Ollama stop working on it.
    pub fn summarize(&self, model: &str, transcript: &str, cancel: &AtomicBool, partial: &mut dyn FnMut(&str)) -> Result<String> {
        if transcript.trim().is_empty() {
            return Err(Error::new("empty_transcript", ""));
        }
        let (num_ctx, _) = context_tokens(transcript);
        let body = json!({
            "model": model,
            "messages": [
                { "role": "system", "content": SUMMARY_INSTRUCTION },
                { "role": "user", "content": transcript },
            ],
            "stream": true,
            "think": false,
            "options": { "num_ctx": num_ctx },
        });
        let response = self
            .agent
            .post(format!("{}/api/chat", self.base))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .map_err(|e| self.failure(e))?;
        let status = response.status().as_u16();
        if status != 200 {
            let mut text = String::new();
            let _ = response.into_body().into_reader().take(MAX_STREAM).read_to_string(&mut text);
            return Err(refusal(status, &text));
        }
        let mut content = String::new();
        for line in BufReader::new(response.into_body().into_reader().take(MAX_STREAM)).lines() {
            if cancel.load(Ordering::SeqCst) {
                return Err(Error::cancelled());
            }
            let line = line.map_err(|e| match e.kind() {
                std::io::ErrorKind::TimedOut => Error::new("ollama_timeout", &self.base),
                _ => Error::new("ollama_error", e.to_string()),
            })?;
            if line.trim().is_empty() {
                continue;
            }
            let chunk: Value = serde_json::from_str(&line).map_err(|_| Error::new("ollama_error", "bad reply"))?;
            if let Some(error) = chunk["error"].as_str() {
                return Err(Error::new("ollama_error", error));
            }
            if let Some(piece) = chunk["message"]["content"].as_str() {
                if !piece.is_empty() {
                    content.push_str(piece);
                    partial(without_thinking(&content));
                }
            }
            if content.len() > MAX_REPLY {
                return Err(Error::new("ollama_error", "the reply is too long"));
            }
            if chunk["done"] == true {
                if cancel.load(Ordering::SeqCst) {
                    return Err(Error::cancelled());
                }
                let summary = without_thinking(&content).trim().to_string();
                if summary.is_empty() {
                    return Err(Error::new("ollama_error", "empty reply"));
                }
                return Ok(summary);
            }
        }
        Err(Error::new("ollama_error", "the reply ended early"))
    }
}

/// Some thinking models write their reasoning into the reply even when asked not to.
fn without_thinking(content: &str) -> &str {
    if let Some(end) = content.rfind("</think>") {
        return content[end + "</think>".len()..].trim_start();
    }
    if content.trim_start().starts_with("<think>") {
        return "";
    }
    content
}

/// Ollama says why in the body: {"error": "model 'x' not found"}.
fn refusal(status: u16, body: &str) -> Error {
    let reason = serde_json::from_str::<Value>(body).ok().and_then(|v| v["error"].as_str().map(str::to_string));
    match reason {
        Some(reason) if status == 404 && reason.contains("not found") => Error::new("model_missing", reason),
        Some(reason) => Error::new("ollama_error", reason),
        None => Error::new("ollama_error", format!("HTTP {status}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    /// Answers one request with `body`, returning what was asked.
    fn serve(status: &'static str, body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                let end = line == "\r\n";
                head.push_str(&line);
                if end {
                    break;
                }
            }
            let mut received = vec![0; length];
            reader.read_exact(&mut received).unwrap();
            let reply = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(reply.as_bytes()).unwrap();
            head + &String::from_utf8_lossy(&received)
        });
        (url, asked)
    }

    #[test]
    fn lists_models_without_embedding_ones() {
        let (url, _) = serve(
            "200 OK",
            r#"{"models":[{"name":"b:1","capabilities":["completion"]},{"name":"embed","capabilities":["embedding"]},{"name":"a:2"}]}"#,
        );
        assert_eq!(Ollama::new(&url).unwrap().models().unwrap(), ["b:1", "a:2"], "Ollama's order is kept");
    }

    #[test]
    fn streams_a_summary_and_hides_thinking() {
        let (url, asked) = serve(
            "200 OK",
            "{\"message\":{\"content\":\"<think>hm\"}}\n{\"message\":{\"content\":\"</think>## Sum\"}}\n{\"message\":{\"content\":\"mary\"},\"done\":false}\n{\"message\":{\"content\":\"\"},\"done\":true}\n",
        );
        let mut seen = Vec::new();
        let summary = Ollama::new(&url).unwrap().summarize("m", "회의 내용", &AtomicBool::new(false), &mut |s| seen.push(s.to_string())).unwrap();
        assert_eq!(summary, "## Summary");
        assert_eq!(seen, ["", "## Sum", "## Summary"]);
        let request = asked.join().unwrap();
        assert!(request.starts_with("POST /api/chat"));
        assert!(request.contains("\"think\":false") && request.contains("\"num_ctx\":4096") && request.contains("회의 내용"), "{request}");
    }

    #[test]
    fn says_why_it_failed() {
        let (url, _) = serve("404 Not Found", r#"{"error":"model 'x' not found"}"#);
        assert_eq!(Ollama::new(&url).unwrap().summarize("x", "t", &AtomicBool::new(false), &mut |_| {}).unwrap_err().code, "model_missing");
        assert_eq!(Ollama::new("https://example.com").err().unwrap().code, "ollama_url");
        assert_eq!(Ollama::new("").unwrap().summarize("x", "  ", &AtomicBool::new(false), &mut |_| {}).unwrap_err().code, "empty_transcript");
        // Nothing listens here.
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert_eq!(Ollama::new(&format!("http://{free}")).unwrap().models().unwrap_err().code, "ollama_off");
    }

    #[test]
    fn context_grows_with_the_transcript() {
        assert_eq!(context_tokens("short"), (4096, false));
        assert_eq!(context_tokens(&"a".repeat(10_000)), (8192, false));
        assert_eq!(context_tokens(&"a".repeat(200_000)), (32_768, true));
    }
}
