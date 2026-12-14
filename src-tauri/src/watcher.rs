use notify_debouncer_mini::{new_debouncer, notify::RecursiveMode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

use crate::providers;
use crate::window;

/// While the panel is hidden, changes are passed on at most this often: often
/// enough to notice an agent finished or needs you, rare enough to cost nothing.
const HIDDEN_INTERVAL: Duration = Duration::from_secs(30);
/// The island is always on screen, so while it shows it hears sooner.
const ISLAND_INTERVAL: Duration = Duration::from_secs(3);

/// How long to hold back changes while the panel is hidden.
fn hidden_interval(app: &AppHandle) -> Duration {
    if crate::island::is_visible(app) {
        ISLAND_INTERVAL
    } else {
        HIDDEN_INTERVAL
    }
}

/// Watches the CLIs' state directories and tells the webview when something
/// changed, so the panel is event-driven rather than polled.
///
/// Debounced at 800ms because an agent writing a transcript produces a burst
/// of writes per turn. While hidden, a change that arrives inside the interval
/// is held rather than dropped and delivered when the interval ends, so the
/// last write of a session (the one that says it finished) is never lost.
pub fn start(app: AppHandle) {
    let roots = providers::watch_roots();
    // The hook events folder, created now so it can be watched before the
    // first hook ever fires.
    let hook_dir = crate::hooks::events_path().and_then(|p| {
        let dir = p.parent()?.to_path_buf();
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    });
    std::thread::spawn(move || {
        let handle = Arc::new(app);
        let emitter = handle.clone();
        let last_hidden = Arc::new(Mutex::new(None::<Instant>));
        let held = Arc::new(AtomicBool::new(false));
        let (last_cb, held_cb) = (last_hidden.clone(), held.clone());

        let on_change = move |result: notify_debouncer_mini::DebounceEventResult| {
            let Ok(events) = result else {
                return;
            };
            // A hook firing is rare and is exactly the moment the user wants
            // to hear about: never held back, even while hidden.
            let from_hook = events
                .iter()
                .any(|e| e.path.file_name().is_some_and(|n| n == "hook-events.jsonl"));
            if !from_hook && !window::is_visible(&emitter) {
                let mut last = last_cb.lock().unwrap();
                if last.is_some_and(|t| t.elapsed() < hidden_interval(&emitter)) {
                    held_cb.store(true, Ordering::Relaxed);
                    return;
                }
                *last = Some(Instant::now());
            }
            held_cb.store(false, Ordering::Relaxed);
            let _ = emitter.emit("provider://changed", ());
        };

        let Ok(mut debouncer) = new_debouncer(Duration::from_millis(800), on_change) else {
            return;
        };

        let mut watched = std::collections::HashSet::new();
        for root in roots {
            if debouncer
                .watcher()
                .watch(&root, RecursiveMode::Recursive)
                .is_ok()
            {
                watched.insert(root);
            }
        }
        if let Some(dir) = &hook_dir {
            let _ = debouncer.watcher().watch(dir, RecursiveMode::NonRecursive);
        }

        // This thread owns the debouncer for the life of the app (it stops
        // watching when dropped), and delivers any held change once its
        // interval has passed.
        let mut ticks: u64 = 0;
        loop {
            std::thread::sleep(ISLAND_INTERVAL);
            ticks += 1;
            // A CLI installed after launch, or a folder chosen in Settings,
            // is watched as soon as it exists.
            let roots = providers::watch_roots();
            // A folder inside WSL is a network path, which may not report
            // its changes: look again every few ticks instead.
            let networked = roots.iter().any(|r| r.to_string_lossy().starts_with(r"\\"));
            if networked && ticks % 4 == 0 {
                let _ = handle.emit("provider://changed", ());
            }
            for root in roots {
                if !watched.contains(&root)
                    && debouncer
                        .watcher()
                        .watch(&root, RecursiveMode::Recursive)
                        .is_ok()
                {
                    watched.insert(root);
                }
            }
            let due = last_hidden
                .lock()
                .unwrap()
                .is_none_or(|t| t.elapsed() >= hidden_interval(&handle));
            if due && held.swap(false, Ordering::Relaxed) {
                *last_hidden.lock().unwrap() = Some(Instant::now());
                let _ = handle.emit("provider://changed", ());
            }
        }
    });
}
