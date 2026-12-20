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
    npp_ui::run(files);
}
