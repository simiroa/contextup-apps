//! The headless library service: every read and write of VersusUp's data goes through here.
//! It knows nothing about the window, so another front end (an MCP server) can use it as is.

pub mod capture;
pub mod error;
pub mod import;
pub mod model;
pub mod scoring;
pub mod store;
pub mod templates;
pub mod units;
pub mod views;
pub mod watch;

#[cfg(test)]
pub(crate) mod testing {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh folder for one test.
    pub fn temp_dir(name: &str) -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("versus-up-test-{}-{name}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
