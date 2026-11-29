//! Why a port cannot be used: another process, or a range Windows has reserved.

use std::io::Read;
use std::net::Ipv4Addr;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::scan::Listener;
use crate::win;

const CACHE_FOR: Duration = Duration::from_secs(60);
/// How far above the wanted port a free one is looked for.
pub const SEARCH_SPAN: u16 = 200;

pub type Ranges = Vec<(u16, u16)>;

/// Parse `netsh interface ipv4 show excludedportrange` output. Header lines are localized, so
/// only lines that start with two numbers are read.
pub fn parse_excluded_ranges(text: &str) -> Ranges {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let start: u16 = words.next()?.parse().ok()?;
            let end: u16 = words.next()?.parse().ok()?;
            (0 < start && start <= end).then_some((start, end))
        })
        .collect()
}

fn netsh(family: &str) -> Option<String> {
    let mut child = ctx_app::hidden_command("netsh")
        .args(["interface", family, "show", "excludedportrange", "protocol=tcp"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // The output is far smaller than the pipe buffer, so it can be read after the exit.
    let deadline = Instant::now() + Duration::from_secs(5);
    while child.try_wait().ok()?.is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut bytes = Vec::new();
    child.stdout.take()?.read_to_end(&mut bytes).ok()?;
    // The console code page differs per system, but the numbers are plain ASCII.
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Ports Windows reserves (Hyper-V, WSL, Docker). Nothing listens on them, yet binding fails.
pub fn excluded_ranges() -> Ranges {
    static CACHE: Mutex<Option<(Instant, Ranges)>> = Mutex::new(None);
    if let Some((read, ranges)) = CACHE.lock().ok().and_then(|c| c.clone()) {
        if read.elapsed() < CACHE_FOR {
            return ranges;
        }
    }
    let mut ranges: Ranges = ["ipv4", "ipv6"].iter().filter_map(|f| netsh(f)).flat_map(|t| parse_excluded_ranges(&t)).collect();
    ranges.sort_unstable();
    ranges.dedup();
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some((Instant::now(), ranges.clone()));
    }
    ranges
}

pub fn is_reserved(port: u16, ranges: &[(u16, u16)]) -> bool {
    ranges.iter().any(|(start, end)| (*start..=*end).contains(&port))
}

/// Try the port the way a server would, on loopback and on every address.
pub fn can_bind(port: u16) -> bool {
    [Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED].into_iter().all(|ip| win::can_bind_exclusive(ip, port))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortState {
    Free,
    Listening(u32),
    Reserved,
    Blocked,
}

pub fn port_state(port: u16, listeners: &[Listener], ranges: &[(u16, u16)], can_bind: &dyn Fn(u16) -> bool) -> PortState {
    if let Some(item) = listeners.iter().find(|l| l.port == port) {
        return PortState::Listening(item.pid);
    }
    if is_reserved(port, ranges) {
        return PortState::Reserved;
    }
    if !can_bind(port) {
        return PortState::Blocked;
    }
    PortState::Free
}

pub fn next_free_port(start: u16, listeners: &[Listener], ranges: &[(u16, u16)], can_bind: &dyn Fn(u16) -> bool) -> Option<u16> {
    (u32::from(start) + 1..=u32::from(start) + u32::from(SEARCH_SPAN))
        .filter_map(|p| u16::try_from(p).ok())
        .find(|&port| !listeners.iter().any(|l| l.port == port) && !is_reserved(port, ranges) && can_bind(port))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortPlan {
    pub state: PortState,
    /// A free port to move to, offered only when the command can take one.
    pub alternative: Option<u16>,
}

/// What would happen on `port` if the entry started now.
pub fn plan_port(
    port: u16,
    has_placeholder: bool,
    listeners: &[Listener],
    ranges: &[(u16, u16)],
    can_bind: &dyn Fn(u16) -> bool,
) -> PortPlan {
    let state = port_state(port, listeners, ranges, can_bind);
    let alternative = (state != PortState::Free && has_placeholder)
        .then(|| next_free_port(port, listeners, ranges, can_bind))
        .flatten();
    PortPlan { state, alternative }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KOREAN_NETSH: &str = "\n프로토콜 tcp 포트 제외 범위\n\n시작 포트    끝 포트\n----------    --------\n        80          80\n      5357        5357\n     50000       50059     *\n\n* - 관리 포트 제외입니다.\n";

    #[test]
    fn excluded_ranges_are_read_in_any_language() {
        assert_eq!(parse_excluded_ranges(KOREAN_NETSH), vec![(80, 80), (5357, 5357), (50000, 50059)]);
        let english = "Protocol tcp Port Exclusion Ranges\r\n\r\nStart Port    End Port\r\n----------    --------\r\n      1000        1099\r\n";
        assert_eq!(parse_excluded_ranges(english), vec![(1000, 1099)]);
        assert!(parse_excluded_ranges("0 10\n20 10\n1 70000\nabc def\n").is_empty());
    }

    fn listener(port: u16, pid: u32) -> Listener {
        Listener { port, address: "127.0.0.1".into(), pid }
    }

    #[test]
    fn port_planning_covers_free_taken_reserved_and_blocked() {
        let listeners = [listener(3000, 42), listener(3002, 7)];
        let ranges = [(3001u16, 3001u16), (4000, 4100)];
        let open = |p: u16| p != 5000 && p != 3003;
        let plan = |port, placeholder| plan_port(port, placeholder, &listeners, &ranges, &open);
        assert_eq!(plan(3500, true), PortPlan { state: PortState::Free, alternative: None });
        // 3001 is reserved, 3002 taken, 3003 cannot be bound: the next free one is 3004.
        assert_eq!(plan(3000, true), PortPlan { state: PortState::Listening(42), alternative: Some(3004) });
        assert_eq!(plan(3000, false), PortPlan { state: PortState::Listening(42), alternative: None });
        assert_eq!(plan(4000, true), PortPlan { state: PortState::Reserved, alternative: Some(4101) });
        assert_eq!(plan(5000, true), PortPlan { state: PortState::Blocked, alternative: Some(5001) });
    }

    #[test]
    fn the_search_stops_after_200_ports() {
        let none = |_: u16| false;
        assert_eq!(next_free_port(1000, &[], &[], &none), None);
        let only_far = |p: u16| p >= 1201;
        assert_eq!(next_free_port(1000, &[], &[], &only_far), None);
        let just_inside = |p: u16| p >= 1200;
        assert_eq!(next_free_port(1000, &[], &[], &just_inside), Some(1200));
        assert_eq!(next_free_port(65535, &[], &[], &|_| true), None);
    }

    #[test]
    fn a_listening_socket_makes_the_port_unbindable() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        assert!(!can_bind(port));
        drop(socket);
        assert!(can_bind(port));
    }

    #[test]
    fn netsh_is_read_on_this_system() {
        // Any list is fine (it can be empty); the command must run and parse without error.
        assert!(netsh("ipv4").is_some_and(|text| text.to_lowercase().contains("tcp")));
        assert!(excluded_ranges().iter().all(|(s, e)| s <= e));
    }
}
