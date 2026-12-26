#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;

/// Parse command-line arguments into `(force_new_instance, files)`.
///
/// Unknown options are rejected instead of being treated as file paths.
fn parse_args(args: &[std::ffi::OsString]) -> Result<(bool, Vec<PathBuf>), String> {
    let mut force_new_instance = false;
    let mut files = Vec::new();
    let mut positional_only = false;
    for arg in args {
        if !positional_only {
            if arg == "--" {
                positional_only = true;
                continue;
            }
            if arg == "--new-instance" {
                force_new_instance = true;
                continue;
            }
            if arg == "--portable" {
                continue;
            }
            let text = arg.to_string_lossy();
            if text.starts_with('-') && text != "-" {
                return Err(format!("unknown option: {text}"));
            }
        }
        if arg.is_empty() {
            return Err("empty file path".to_string());
        }
        files.push(PathBuf::from(arg));
    }
    Ok((force_new_instance, files))
}

fn main() {
    // Install the file logger and panic hook before anything else so early
    // failures (including panics) are recorded even in the Windows GUI build
    // where stderr is not attached to a console.
    npp_core::logging::init(npp_core::LogLevel::Error);
    npp_core::logging::install_panic_hook();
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

    // Load the config before parsing arguments so an explicit `log_level:
    // off` also suppresses early argument-error logging.
    let config = npp_core::Config::load();
    npp_core::logging::set_level(config.log_level);

    // `--new-instance` forces a separate window (used by the tab menu's
    // "Move to New Instance" / "Open in New Instance").
    let (force_new_instance, files) = match parse_args(&args) {
        Ok(parsed) => parsed,
        Err(err) => {
            npp_core::logging::error("app", format!("invalid arguments: {err}"));
            eprintln!("notepadpp-rs: {err}\nTry 'notepadpp-rs --help' for usage.");
            std::process::exit(2);
        }
    };
    // Resolve relative paths against this process's CWD so forwarding them
    // to an already-running instance opens the intended file.
    let files: Vec<PathBuf> = files
        .into_iter()
        .map(|p| std::path::absolute(&p).unwrap_or(p))
        .collect();

    // Single-instance IPC: if another instance is already running and
    // multi-instance is off, send files to it and exit.  With no files
    // to send, start a new instance anyway (the user wants a window).
    npp_core::logging::info(
        "app",
        format!(
            "starting notepadpp-rs {} (pid {})",
            env!("CARGO_PKG_VERSION"),
            std::process::id()
        ),
    );
    npp_core::logging::debug(
        "app",
        format!(
            "config dir: {}, log level: {:?}, multi_instance: {}, cli files: {}",
            npp_core::logging::redact_path(&npp_core::Config::config_dir()),
            config.log_level,
            config.multi_instance,
            files.len()
        ),
    );
    if !force_new_instance
        && !config.multi_instance
        && !files.is_empty()
        && npp_core::ipc::try_send_files(&npp_core::Config::config_dir(), &files)
    {
        return;
    }

    npp_ui::run(files);
    npp_core::logging::info("app", "exiting normally");
}

#[cfg(test)]
mod tests {
    use super::parse_args;
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn os(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_flags_and_files() {
        let (force, files) = parse_args(&os(&["--new-instance", "a.txt"])).unwrap();
        assert!(force);
        assert_eq!(files, vec![PathBuf::from("a.txt")]);
    }

    #[test]
    fn rejects_unknown_options() {
        assert!(parse_args(&os(&["--bogus"])).is_err());
        assert!(parse_args(&os(&["-z", "a.txt"])).is_err());
    }

    #[test]
    fn rejects_empty_file_path() {
        assert!(parse_args(&os(&[""])).is_err());
        assert!(parse_args(&os(&["--", ""])).is_err());
    }

    #[test]
    fn double_dash_allows_dash_prefixed_files() {
        let (force, files) = parse_args(&os(&["--", "-weird.txt"])).unwrap();
        assert!(!force);
        assert_eq!(files, vec![PathBuf::from("-weird.txt")]);
    }
}
