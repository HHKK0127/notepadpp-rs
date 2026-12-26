//! Native file dialogs executed on a worker thread.
//!
//! On Windows, `rfd`'s synchronous `show()` pumps a nested Win32 message loop
//! on the calling thread. When called from a GPUI event handler, GPUI keeps
//! processing window messages inside that nested loop while the app is already
//! mutably borrowed, which triggers a GPUI borrow panic and aborts the
//! process. Running the dialog on a short-lived worker thread keeps the GPUI
//! thread out of the nested loop; it blocks on a channel until the dialog
//! closes, preserving the synchronous API used by the callers.

use std::path::PathBuf;

fn run_dialog<T, F>(name: &'static str, f: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name(name.to_string())
        .spawn(move || {
            let _ = tx.send(f());
        });
    match spawned {
        Ok(_) => rx.recv().ok(),
        Err(err) => {
            npp_core::logging::error("dialog", format!("failed to spawn {name}: {err}"));
            None
        }
    }
}

pub(super) fn pick_file(dialog: rfd::FileDialog) -> Option<PathBuf> {
    npp_core::logging::debug("dialog", "opening open-file dialog");
    run_dialog("npp-open-dialog", move || dialog.pick_file()).flatten()
}

pub(super) fn pick_folder(dialog: rfd::FileDialog) -> Option<PathBuf> {
    npp_core::logging::debug("dialog", "opening folder dialog");
    run_dialog("npp-folder-dialog", move || dialog.pick_folder()).flatten()
}

pub(super) fn save_file(dialog: rfd::FileDialog) -> Option<PathBuf> {
    npp_core::logging::debug("dialog", "opening save-file dialog");
    run_dialog("npp-save-dialog", move || dialog.save_file()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_closure_runs_on_worker_thread() {
        let main_thread = std::thread::current().id();
        let worker = run_dialog("npp-test-dialog", move || std::thread::current().id());
        let worker = worker.expect("worker thread should return a value");
        assert_ne!(worker, main_thread);
    }
}
