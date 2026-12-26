use std::path::PathBuf;

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();

    // Check for --help / --version even when other arguments follow.
    if let Some(first) = args.first().map(|a| a.to_string_lossy()) {
        match first.as_ref() {
            "--help" | "-h" => {
                println!(
                    "notepadpp-rs {} - Notepad++ Rust port\n\nUsage: notepadpp-rs [--new-instance] [FILE...]\n\nKey bindings: Ctrl+N new, Ctrl+O open, Ctrl+S save, Ctrl+Shift+S save as, Ctrl+W close tab, Ctrl+Q quit.",
                    env!("CARGO_PKG_VERSION")
                );
                return;
            }
            "--version" | "-V" => {
                println!("notepadpp-rs {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            _ => {}
        }
    }

    // `--new-instance` forces a separate window (used by the tab menu's
    // "Move to New Instance" / "Open in New Instance").
    let force_new_instance = args.iter().any(|a| a == "--new-instance");
    let files: Vec<PathBuf> = args
        .into_iter()
        .filter(|a| a != "--new-instance")
        .map(PathBuf::from)
        .collect();

    // Single-instance IPC: if another instance is already running and
    // multi-instance is off, send files to it and exit.  With no files
    // to send, start a new instance anyway (the user wants a window).
    let config = npp_core::Config::load();
    if !force_new_instance
        && !config.multi_instance
        && !files.is_empty()
        && npp_core::ipc::try_send_files(&npp_core::Config::config_dir(), &files)
    {
        return;
    }

    npp_ui::run(files);
}
