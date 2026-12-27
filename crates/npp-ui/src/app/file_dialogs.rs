//! Native file dialogs executed on a background worker thread.
//!
//! On Windows, `rfd`'s synchronous `show()` pumps a nested Win32 message loop.
//! Calling it from a GPUI event handler let GPUI process messages while the
//! app was already mutably borrowed, causing a borrow panic/abort. Each dialog
//! now runs in a GPUI background task while the foreground stays responsive
//! and updates the app after the task resolves.

use std::path::PathBuf;

use gpui::Task;

fn run_dialog(
    cx: &gpui::App,
    name: &'static str,
    f: impl FnOnce() -> Option<PathBuf> + Send + 'static,
) -> Task<Option<PathBuf>> {
    npp_core::logging::debug("dialog", format!("opening {name}"));
    cx.background_executor().spawn(async move {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        if result.is_err() {
            npp_core::logging::error("dialog", format!("{name} panicked"));
        }
        let result = result.ok().flatten();
        npp_core::logging::debug("dialog", format!("{name} closed"));
        result
    })
}

pub(super) fn pick_file(cx: &gpui::App, dialog: rfd::FileDialog) -> Task<Option<PathBuf>> {
    run_dialog(cx, "open-file dialog", move || dialog.pick_file())
}

pub(super) fn pick_folder(cx: &gpui::App, dialog: rfd::FileDialog) -> Task<Option<PathBuf>> {
    run_dialog(cx, "folder dialog", move || dialog.pick_folder())
}

pub(super) fn pick_files(cx: &gpui::App, dialog: rfd::FileDialog) -> Task<Option<Vec<PathBuf>>> {
    cx.background_executor().spawn(async move {
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || dialog.pick_files()));
        if result.is_err() {
            npp_core::logging::error("dialog", "open-files dialog panicked");
        }
        result.ok().flatten()
    })
}

pub(super) fn save_file(cx: &gpui::App, dialog: rfd::FileDialog) -> Task<Option<PathBuf>> {
    run_dialog(cx, "save-file dialog", move || dialog.save_file())
}
