//! Find out whether a listening port speaks HTTP, and what the page is called.

use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

use regex::bytes::Regex;
use ureq::tls::TlsConfig;

pub const TIMEOUT: Duration = Duration::from_millis(300);
pub const MAX_BODY: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Http,
    Https,
}

impl Scheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Scheme::Http => "http",
            Scheme::Https => "https",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeResult {
    pub is_web: bool,
    pub scheme: Scheme,
    pub status: u16,
    pub title: String,
    /// Connected, but no answer in time: a dev server compiling its first page looks like this.
    /// Asked again with a longer wait instead of being written off as "not web".
    pub slow: bool,
}

impl ProbeResult {
    pub fn not_web() -> Self {
        Self { is_web: false, scheme: Scheme::Http, status: 0, title: String::new(), slow: false }
    }

    pub fn slow() -> Self {
        Self { slow: true, ..Self::not_web() }
    }
}

// ------------------------------------------------------------------------- addresses

/// Address to reach a server from this machine. Loopback is preferred so opening never depends
/// on the LAN, and IPv4 is preferred when the server listens on both families.
pub fn connect_host(addresses: &[String]) -> String {
    if addresses.iter().any(|a| a == "0.0.0.0" || a.is_empty() || a.starts_with("127.")) {
        return "127.0.0.1".into();
    }
    if addresses.iter().any(|a| a == "::" || a == "::1") {
        return "::1".into();
    }
    addresses.first().cloned().unwrap_or_else(|| "127.0.0.1".into())
}

pub fn url_host(host: &str) -> String {
    if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

pub fn is_lan_reachable(addresses: &[String]) -> bool {
    addresses.iter().any(|a| a == "0.0.0.0" || a == "::" || a.is_empty())
}

// ------------------------------------------------------------------------- the request

struct Answer {
    status: u16,
    content_type: String,
    body: Vec<u8>,
}

enum Outcome {
    Answered(Answer),
    TimedOut,
    Failed,
}

/// Any HTTP response at all (404 and 401 included) counts as a web server.
pub fn probe(host: &str, port: u16, timeout: Duration) -> ProbeResult {
    static HTTPS_HINT: OnceLock<Regex> = OnceLock::new();
    let hint = HTTPS_HINT.get_or_init(|| Regex::new("(?i)https|ssl|tls").unwrap());
    let plain = request(host, port, timeout, Scheme::Http);
    if let Outcome::Answered(answer) = &plain {
        // A plain request to a TLS port often comes back as "400, use https".
        if !(answer.status == 400 && hint.is_match(&answer.body)) {
            return result(Scheme::Http, answer);
        }
    }
    if let Outcome::Answered(answer) = request(host, port, timeout, Scheme::Https) {
        return result(Scheme::Https, &answer);
    }
    match plain {
        Outcome::Answered(answer) => result(Scheme::Http, &answer),
        Outcome::TimedOut => ProbeResult::slow(),
        Outcome::Failed => ProbeResult::not_web(),
    }
}

fn result(scheme: Scheme, answer: &Answer) -> ProbeResult {
    ProbeResult {
        is_web: true,
        scheme,
        status: answer.status,
        title: extract_title(&answer.body, &answer.content_type),
        slow: false,
    }
}

fn request(host: &str, port: u16, timeout: Duration, scheme: Scheme) -> Outcome {
    // One socket operation may take `timeout`, like the Python client; the overall cap only stops
    // a server that drips bytes from holding a probe worker forever.
    let config = ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .max_redirects(0)
        .max_idle_connections(0)
        .timeout_connect(Some(timeout))
        .timeout_per_read(Some(timeout))
        .timeout_per_write(Some(timeout))
        .timeout_global(Some((timeout * 10).max(Duration::from_secs(5))))
        .tls_config(TlsConfig::builder().disable_verification(true).build())
        .build();
    let url = format!("{}://{}:{port}/", scheme.as_str(), url_host(host));
    let response = ureq::Agent::new_with_config(config)
        .get(&url)
        .header("User-Agent", "LocalServers/2.0")
        .header("Accept", "text/html,*/*;q=0.5")
        .header("Accept-Encoding", "identity")
        .header("Connection", "close")
        .call();
    let mut response = match response {
        Ok(response) => response,
        Err(error) => return if is_timeout(&error) { Outcome::TimedOut } else { Outcome::Failed },
    };
    let status = response.status().as_u16();
    let content_type = response
        .headers()
        .get("content-type")
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
        .unwrap_or_default();
    let mut body = Vec::new();
    if content_type.to_ascii_lowercase().contains("html") || status == 400 || content_type.is_empty() {
        if let Err(error) = response.body_mut().as_reader().take(MAX_BODY).read_to_end(&mut body) {
            return if is_io_timeout(&error) { Outcome::TimedOut } else { Outcome::Failed };
        }
    }
    Outcome::Answered(Answer { status, content_type, body })
}

fn is_timeout(error: &ureq::Error) -> bool {
    match error {
        ureq::Error::Timeout(_) => true,
        ureq::Error::Io(io) => is_io_timeout(io),
        _ => false,
    }
}

fn is_io_timeout(error: &std::io::Error) -> bool {
    use std::io::ErrorKind::{TimedOut, WouldBlock};
    matches!(error.kind(), TimedOut | WouldBlock)
        || error.get_ref().and_then(|e| e.downcast_ref::<ureq::Error>()).is_some_and(is_timeout)
}

// ------------------------------------------------------------------------- title

/// The page title, decoded with the charset the response names (UTF-8 otherwise), entities
/// resolved and white space collapsed.
pub fn extract_title(body: &[u8], content_type: &str) -> String {
    static TITLE: OnceLock<Regex> = OnceLock::new();
    static CHARSET: OnceLock<regex::Regex> = OnceLock::new();
    // `-u`: match bytes, not UTF-8 characters, so a page in another charset is still searched.
    let title = TITLE.get_or_init(|| Regex::new(r"(?is-u)<title[^>]*>(.*?)</title\s*>").unwrap());
    let charset = CHARSET.get_or_init(|| regex::Regex::new(r"(?i)charset=([\w.-]+)").unwrap());
    let Some(raw) = title.captures(body).and_then(|c| c.get(1)) else {
        return String::new();
    };
    let encoding = charset
        .captures(content_type)
        .and_then(|c| encoding_rs::Encoding::for_label(c[1].as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    let (text, _) = encoding.decode_without_bom_handling(raw.as_bytes());
    let text = html_escape::decode_html_entities(&text).split_whitespace().collect::<Vec<_>>().join(" ");
    text.chars().take(120).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn title_is_found_decoded_and_tidied() {
        let html = b"<html><head><TITLE lang=\"en\">\r\n  Tom &amp; Jerry&#39;s\n\t page  </TITLE ></head>";
        assert_eq!(extract_title(html, "text/html"), "Tom & Jerry's page");
        assert_eq!(extract_title(b"<title></title>", ""), "");
        assert_eq!(extract_title(b"<h1>no title</h1>", ""), "");
        assert_eq!(extract_title(b"", ""), "");
        assert_eq!(extract_title("<title>한글 &nbsp;페이지</title>".as_bytes(), "text/html; charset=utf-8"), "한글 페이지");
    }

    #[test]
    fn title_follows_the_response_charset() {
        let (euc_kr, _, _) = encoding_rs::EUC_KR.encode("<title>개발 서버</title>");
        assert_eq!(extract_title(&euc_kr, "text/html; charset=EUC-KR"), "개발 서버");
        // An unknown charset name falls back to UTF-8.
        assert_eq!(extract_title("<title>ok</title>".as_bytes(), "text/html; charset=bogus-9"), "ok");
    }

    #[test]
    fn long_titles_are_cut_at_120_characters() {
        let html = format!("<title>{}</title>", "가".repeat(200));
        assert_eq!(extract_title(html.as_bytes(), "").chars().count(), 120);
    }

    #[test]
    fn addresses_choose_loopback_first() {
        let list = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(connect_host(&list(&["0.0.0.0", "::"])), "127.0.0.1");
        assert_eq!(connect_host(&list(&["::"])), "::1");
        assert_eq!(connect_host(&list(&["192.168.0.4"])), "192.168.0.4");
        assert_eq!(url_host("::1"), "[::1]");
        assert!(is_lan_reachable(&list(&["::"])) && !is_lan_reachable(&list(&["127.0.0.1"])));
    }

    /// Serve one canned response per connection until the test ends.
    fn serve(response: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                std::thread::spawn(move || {
                    let mut buffer = [0u8; 4096];
                    let _ = stream.read(&mut buffer);
                    let _ = stream.write_all(response.as_bytes());
                });
            }
        });
        port
    }

    #[test]
    fn any_http_answer_is_a_web_server() {
        let port = serve("HTTP/1.1 404 Not Found\r\nContent-Type: text/html\r\nContent-Length: 26\r\nConnection: close\r\n\r\n<title>Missing</title>\r\n\r\n");
        let found = probe("127.0.0.1", port, TIMEOUT * 4);
        assert!(found.is_web && found.scheme == Scheme::Http, "{found:?}");
        assert_eq!((found.status, found.title.as_str()), (404, "Missing"));
    }

    #[test]
    fn redirects_are_not_followed_and_chunked_bodies_are_read() {
        let port = serve("HTTP/1.1 302 Found\r\nLocation: http://example.invalid/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        assert_eq!(probe("127.0.0.1", port, TIMEOUT * 4).status, 302);
        let port = serve("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n8\r\n<title>C\r\ne\r\nhunked</title>\r\n0\r\n\r\n");
        assert_eq!(probe("127.0.0.1", port, TIMEOUT * 4).title, "Chunked");
    }

    #[test]
    fn a_silent_port_is_slow_and_a_non_http_port_is_not_web() {
        // Accepts, then says nothing.
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut keep = Vec::new();
            for stream in silent.incoming().flatten() {
                keep.push(stream);
            }
        });
        assert_eq!(probe("127.0.0.1", port, Duration::from_millis(200)), ProbeResult::slow());
        let banner = serve("SSH-2.0-OpenSSH_9.5\r\n");
        let found = probe("127.0.0.1", banner, TIMEOUT * 4);
        assert!(!found.is_web, "{found:?}");
    }
}
