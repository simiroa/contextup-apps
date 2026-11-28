"""Find out whether a listening port speaks HTTP, and what the page is called."""
from __future__ import annotations

import html
import http.client
import re
import socket
import ssl
from dataclasses import dataclass

from .scan import Server

TIMEOUT = 0.3
MAX_BODY = 64 * 1024
TITLE_RE = re.compile(rb"<title[^>]*>(.*?)</title\s*>", re.IGNORECASE | re.DOTALL)
CHARSET_RE = re.compile(r"charset=([\w.-]+)", re.IGNORECASE)
HTTPS_HINT_RE = re.compile(rb"https|ssl|tls", re.IGNORECASE)


@dataclass(frozen=True)
class ProbeResult:
    is_web: bool
    scheme: str = "http"
    status: int = 0
    title: str = ""
    # Connected, but no answer in time: a dev server compiling its first page looks like
    # this. Asked again with a longer wait instead of being written off as "not web".
    slow: bool = False


NOT_WEB = ProbeResult(False)
SLOW = ProbeResult(False, slow=True)


def connect_host(server: Server) -> str:
    """Address to reach a server from this machine. Loopback is preferred so opening never
    depends on the LAN, and IPv4 is preferred when the server listens on both families."""
    addresses = server.addresses
    if any(a in ("0.0.0.0", "") or a.startswith("127.") for a in addresses):
        return "127.0.0.1"
    if any(a in ("::", "::1") for a in addresses):
        return "::1"
    return addresses[0] if addresses else "127.0.0.1"


def url_host(host: str) -> str:
    return f"[{host}]" if ":" in host else host


def server_url(server: Server, scheme: str = "http") -> str:
    return f"{scheme}://{url_host(connect_host(server))}:{server.port}/"


def is_lan_reachable(server: Server) -> bool:
    return any(a in ("0.0.0.0", "::", "") for a in server.addresses)


def probe(host: str, port: int, timeout: float = TIMEOUT) -> ProbeResult:
    """Any HTTP response at all (404 and 401 included) counts as a web server."""
    plain = _request(host, port, timeout, use_tls=False)
    if isinstance(plain, tuple):
        # A plain request to a TLS port often comes back as "400, use https".
        if not (plain[0] == 400 and HTTPS_HINT_RE.search(plain[2] or b"")):
            return _result("http", plain)
    secure = _request(host, port, timeout, use_tls=True)
    if isinstance(secure, tuple):
        return _result("https", secure)
    if isinstance(plain, tuple):
        return _result("http", plain)
    if plain == _TIMED_OUT:
        return SLOW
    return NOT_WEB


def _result(scheme: str, response: tuple[int, str, bytes]) -> ProbeResult:
    status, content_type, body = response
    return ProbeResult(True, scheme, status, extract_title(body, content_type))


_TIMED_OUT = "timeout"
_FAILED = "failed"


def _request(host: str, port: int, timeout: float, use_tls: bool) -> tuple[int, str, bytes] | str:
    conn: http.client.HTTPConnection
    if use_tls:
        context = ssl.create_default_context()
        context.check_hostname = False
        context.verify_mode = ssl.CERT_NONE
        conn = http.client.HTTPSConnection(host, port, timeout=timeout, context=context)
    else:
        conn = http.client.HTTPConnection(host, port, timeout=timeout)
    try:
        conn.request("GET", "/", headers={
            "User-Agent": "LocalServers/1.0",
            "Accept": "text/html,*/*;q=0.5",
            "Connection": "close",
        })
        resp = conn.getresponse()
        content_type = resp.getheader("Content-Type", "") or ""
        body = b""
        if "html" in content_type.lower() or resp.status == 400 or not content_type:
            body = resp.read(MAX_BODY)
        return resp.status, content_type, body
    except (socket.timeout, TimeoutError):
        return _TIMED_OUT
    except (OSError, http.client.HTTPException, ssl.SSLError, ValueError):
        return _FAILED
    finally:
        conn.close()


def extract_title(body: bytes, content_type: str = "") -> str:
    if not body:
        return ""
    match = TITLE_RE.search(body)
    if not match:
        return ""
    charset_match = CHARSET_RE.search(content_type or "")
    encoding = charset_match.group(1) if charset_match else "utf-8"
    try:
        text = match.group(1).decode(encoding, errors="replace")
    except LookupError:
        text = match.group(1).decode("utf-8", errors="replace")
    text = " ".join(html.unescape(text).split())
    return text[:120]
