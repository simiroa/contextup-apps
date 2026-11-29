//! Tell the UI when the library folder changes by someone else's hand.

use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

use notify::{EventKind, RecursiveMode, Watcher};

use super::error::{Error, Result};
use super::store::Library;

/// Changes arrive in bursts (a copy, an editor's save); wait for a quiet moment.
const QUIET: Duration = Duration::from_millis(350);

/// Call `changed` after outside changes to products, pictures, templates or comparisons.
/// The returned watcher must be kept alive.
pub fn watch(library: Arc<Library>, changed: impl Fn() + Send + 'static) -> Result<impl Watcher + Send> {
    let (send, receive) = channel::<()>();
    let seen = Arc::clone(&library);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        if event.paths.iter().any(|p| !seen.is_own_change(p)) {
            let _ = send.send(());
        }
    })
    .map_err(|e| Error::new("watch", e.to_string()))?;

    for (dir, mode) in [
        (library.products_dir(), RecursiveMode::Recursive),
        (library.templates_dir(), RecursiveMode::NonRecursive),
        (library.comparisons_dir(), RecursiveMode::NonRecursive),
    ] {
        watcher.watch(&dir, mode).map_err(|e| Error::new("watch", e.to_string()))?;
    }

    std::thread::spawn(move || {
        while receive.recv().is_ok() {
            loop {
                match receive.recv_timeout(QUIET) {
                    Ok(()) => continue,
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            changed();
        }
    });
    Ok(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::testing::temp_dir;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn wait_for(count: &AtomicUsize, at_least: usize) -> bool {
        (0..80).any(|_| {
            std::thread::sleep(Duration::from_millis(50));
            count.load(Ordering::SeqCst) >= at_least
        })
    }

    #[test]
    fn outside_changes_are_reported_and_own_writes_are_not() {
        let dir = temp_dir("watch");
        let library = Arc::new(Library::open(&dir).unwrap());
        let count = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&count);
        let _watcher = watch(Arc::clone(&library), move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();

        let p = library.create_product("laptop", "Own").unwrap();
        library.set_notes(&p.id, "still ours").unwrap();
        std::thread::sleep(Duration::from_millis(900));
        assert_eq!(count.load(Ordering::SeqCst), 0, "own writes stay quiet");

        std::fs::write(dir.join("library").join("outside.json"), r#"{"name":"Outside","template":"laptop"}"#).unwrap();
        assert!(wait_for(&count, 1), "an outside file is noticed");
        let _ = std::fs::remove_dir_all(dir);
    }
}
