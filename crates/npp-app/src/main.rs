use std::path::PathBuf;

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if args.len() == 1 {
        match args[0].to_string_lossy().as_ref() {
            "--help" | "-h" => {
                println!(
                    "notepadpp-rs {} - Notepad++ Rust port\n\nUsage: notepadpp-rs [FILE...]\n\nKey bindings: Ctrl+N new, Ctrl+O open, Ctrl+S save, Ctrl+Shift+S save as, Ctrl+W close tab, Ctrl+Q quit.",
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
    let files: Vec<PathBuf> = args.into_iter().map(PathBuf::from).collect();
    let config = npp_core::Config::load();

    // Single-instance IPC: if another instance is already running and
    // multi-instance is off, send files to it and exit.
    if !config.multi_instance
        && npp_core::ipc::try_send_files(&npp_core::Config::config_dir(), &files)
    {
        return;
    }

    npp_ui::run(files);
}
