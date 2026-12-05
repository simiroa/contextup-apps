//! Network total throughput (download / upload MB/s and session totals).

use std::time::Instant;

use serde::Serialize;
use sysinfo::Networks;

#[derive(Debug, Clone, Default, Serialize)]
pub struct NetworkSnapshot {
    pub down_mbs: f64,
    pub up_mbs: f64,
    pub total_down_mb: f64,
    pub total_up_mb: f64,
    pub active_interface: String,
}

pub struct NetworkCollector {
    networks: Networks,
    last_tick: Instant,
    session_rx: u64,
    session_tx: u64,
}

impl NetworkCollector {
    pub fn new() -> Self {
        let networks = Networks::new_with_refreshed_list().unwrap_or_else(|_| panic!("Networks init failed"));
        Self {
            networks,
            last_tick: Instant::now(),
            session_rx: 0,
            session_tx: 0,
        }
    }

    pub fn sample(&mut self) -> NetworkSnapshot {
        let elapsed = self.last_tick.elapsed().as_secs_f64().max(0.1);
        self.last_tick = Instant::now();
        self.networks.refresh(true);

        let mut rx_delta = 0u64;
        let mut tx_delta = 0u64;
        let mut best_iface = String::new();
        let mut best_activity = 0u64;

        for (name, data) in self.networks.iter() {
            let name_str = name.to_string_lossy();
            let low = name_str.to_lowercase();
            if low.contains("loopback") {
                continue;
            }
            let r = data.received();
            let t = data.transmitted();
            rx_delta += r;
            tx_delta += t;
            let act = r + t;
            if act >= best_activity {
                best_activity = act;
                best_iface = name_str.into_owned();
            }
        }

        self.session_rx = self.session_rx.saturating_add(rx_delta);
        self.session_tx = self.session_tx.saturating_add(tx_delta);

        let mib = 1024.0 * 1024.0;
        NetworkSnapshot {
            down_mbs: (rx_delta as f64 / elapsed) / mib,
            up_mbs: (tx_delta as f64 / elapsed) / mib,
            total_down_mb: self.session_rx as f64 / mib,
            total_up_mb: self.session_tx as f64 / mib,
            active_interface: best_iface,
        }
    }
}
