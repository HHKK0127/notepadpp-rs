#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2]))
        {
            out.push((high << 4) | low);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parsed command-line launch options.
#[derive(Default)]
struct CliArgs {
    force_new_instance: bool,
    reuse_window: bool,
    portable: bool,
    files: Vec<PathBuf>,
    goto: Option<(PathBuf, usize, usize)>,
    diff: bool,
    encoding: Option<npp_core::Encoding>,
    wait: bool,
    check_update: bool,
}

fn parse_location(arg: &str) -> Result<(PathBuf, usize, usize), String> {
    let (file, rest) = arg
        .rsplit_once(':')
        .ok_or_else(|| format!("invalid --goto location: {arg}"))?;
    let (path, row, col) = if let Some((p, r)) = file.rsplit_once(':')
        && let Ok(row) = r.parse::<usize>()
        && let Ok(col) = rest.parse::<usize>()
    {
        (p, row, col)
    } else if let Ok(row) = rest.parse::<usize>() {
        (file, row, 1)
    } else {
        return Err(format!("invalid --goto location: {arg}"));
    };
    if path.is_empty() {
        return Err(format!("invalid --goto location: {arg}"));
    }
    if row == 0 || col == 0 {
        return Err(format!("--goto row/column must be >= 1: {arg}"));
    }
    Ok((PathBuf::from(path), row, col))
}

fn parse_encoding(name: &str) -> Result<npp_core::Encoding, String> {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "utf8" | "utf-8" => return Ok(npp_core::Encoding::Utf8),
        "utf8bom" | "utf-8-bom" => return Ok(npp_core::Encoding::Utf8Bom),
        "utf16le" | "utf-16le" => return Ok(npp_core::Encoding::Utf16Le),
        "utf16be" | "utf-16be" => return Ok(npp_core::Encoding::Utf16Be),
        "ansi" => return Ok(npp_core::Encoding::Ansi),
        _ => {}
    }
    if let Ok(cp) = name.parse::<u16>() {
        let mapped = match cp {
            65001 => Some(npp_core::Encoding::Utf8),
            1200 | 12000 => Some(npp_core::Encoding::Utf16Le),
            1201 | 12001 => Some(npp_core::Encoding::Utf16Be),
            _ => None,
        };
        if let Some(encoding) = mapped {
            return Ok(encoding);
        }
        let known = npp_core::CODE_PAGES.iter().any(|info| info.code_page == cp)
            || npp_core::oem::OEM_PAGES
                .iter()
                .any(|page| page.code_page == cp);
        if known {
            return Ok(npp_core::Encoding::CodePage(cp));
        }
        return Err(format!("unknown code page: {name}"));
    }
    if let Some(encoding) = npp_core::Encoding::from_label(name) {
        return Ok(encoding);
    }
    npp_core::CODE_PAGES
        .iter()
        .find(|info| info.label.eq_ignore_ascii_case(name))
        .map(|info| npp_core::Encoding::CodePage(info.code_page))
        .or_else(|| {
            npp_core::oem::OEM_PAGES
                .iter()
                .find(|page| page.label.eq_ignore_ascii_case(name))
                .map(|page| npp_core::Encoding::CodePage(page.code_page))
        })
        .ok_or_else(|| format!("unknown encoding: {name}"))
}

fn detect_help_version(args: &[std::ffi::OsString]) -> Option<&'static str> {
    let mut iter = args.iter();
    let mut positional_only = false;
    while let Some(arg) = iter.next() {
        let text = arg.to_string_lossy();
        if positional_only {
            continue;
        }
        match text.as_ref() {
            "--" => positional_only = true,
            "--help" | "-h" => return Some("help"),
            "--version" | "-V" => return Some("version"),
            "--goto" | "--encoding" => {
                let _ = iter.next();
            }
            _ => {}
        }
    }
    None
}

fn strip_prefix_ignore_ascii_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    if text.len() >= prefix.len()
        && text.is_char_boundary(prefix.len())
        && text[..prefix.len()].eq_ignore_ascii_case(prefix)
    {
        Some(&text[prefix.len()..])
    } else {
        None
    }
}

/// Parse command-line arguments into launch options.
///
/// Unknown options are rejected instead of being treated as file paths.
fn parse_args(args: &[std::ffi::OsString]) -> Result<CliArgs, String> {
    let mut out = CliArgs::default();
    let mut iter = args.iter();
    let mut positional_only = false;
    while let Some(arg) = iter.next() {
        if !positional_only {
            let text = arg.to_string_lossy();
            match text.as_ref() {
                "--" => {
                    positional_only = true;
                    continue;
                }
                "--new-instance" | "--new-window" => {
                    out.force_new_instance = true;
                    continue;
                }
                "--portable" => {
                    out.portable = true;
                    continue;
                }
                "--reuse-window" => {
                    out.reuse_window = true;
                    continue;
                }
                "--wait" => {
                    out.wait = true;
                    continue;
                }
                "--check-update" => {
                    out.check_update = true;
                    continue;
                }
                "--diff" => {
                    out.diff = true;
                    continue;
                }
                "--goto" => {
                    let value = iter
                        .next()
                        .ok_or_else(|| "--goto requires FILE:ROW[:COLUMN]".to_string())?;
                    out.goto = Some(parse_location(&value.to_string_lossy())?);
                    continue;
                }
                "--encoding" => {
                    let value = iter
                        .next()
                        .ok_or_else(|| "--encoding requires a name".to_string())?;
                    out.encoding = Some(parse_encoding(&value.to_string_lossy())?);
                    continue;
                }
                _ => {}
            }
            if text.starts_with('-') && text != "-" {
                return Err(format!("unknown option: {text}"));
            }
        }
        let text = arg.to_string_lossy();
        if !positional_only
            && let Some(rest) = strip_prefix_ignore_ascii_case(&text, "notepadpp-rs://")
        {
            let rest = rest.strip_prefix("open?").unwrap_or(rest);
            let mut path = String::new();
            let mut line = 1usize;
            let mut col = 1usize;
            for part in rest.split('&') {
                if let Some((k, v)) = part.split_once('=') {
                    let v = percent_decode(v);
                    match k {
                        "path" => path = v,
                        "line" => line = v.parse().unwrap_or(1).max(1),
                        "col" | "column" => col = v.parse().unwrap_or(1).max(1),
                        _ => {}
                    }
                }
            }
            if path.is_empty() {
                return Err("deep link missing path".to_string());
            }
            out.goto = Some((PathBuf::from(path), line, col));
            continue;
        }
        if arg.is_empty() {
            return Err("empty file path".to_string());
        }
        out.files.push(PathBuf::from(arg));
    }
    if out.diff && out.files.len() != 2 {
        return Err("--diff requires exactly two file paths".to_string());
    }
    Ok(out)
}

fn main() {
    // Install the file logger and panic hook before anything else so early
    // failures (including panics) are recorded even in the Windows GUI build
    // where stderr is not attached to a console.
    npp_core::logging::init(npp_core::LogLevel::Error);
    npp_core::logging::install_panic_hook();
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();

    match detect_help_version(&args) {
        Some("help") => {
            println!(
                "notepadpp-rs {} - Notepad++ Rust port\n\nUsage: notepadpp-rs [OPTIONS] [FILE...]\n\nOptions:\n  --new-instance, --new-window   Start a new window\n  --reuse-window                 Reuse the running window\n  --wait                         Wait for the running instance to exit\n  --diff FILE1 FILE2             Open two files and compare them\n  --goto FILE:ROW[:COL]          Open FILE at the given line/column\n  --encoding NAME                Open with the given encoding\n  --portable                     Keep config next to the executable\n  --check-update                 Check the latest GitHub release\n  -h, --help                     Show this help\n  -V, --version                  Show the version\n\nDeep link: notepadpp-rs://open?path=...&line=1&col=1\n\nKey bindings: Ctrl+N new, Ctrl+O open, Ctrl+S save, Ctrl+Shift+S save as, Ctrl+W close tab, Ctrl+Q quit.",
                env!("CARGO_PKG_VERSION")
            );
            return;
        }
        Some("version") => {
            println!("notepadpp-rs {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => {}
    }

    // Load the config before parsing arguments so an explicit `log_level:
    // off` also suppresses early argument-error logging.
    let config = npp_core::Config::load();
    npp_core::logging::set_level(config.log_level);

    // `--new-instance` forces a separate window (used by the tab menu's
    // "Move to New Instance" / "Open in New Instance").
    let mut cli = match parse_args(&args) {
        Ok(parsed) => parsed,
        Err(err) => {
            npp_core::logging::error("app", format!("invalid arguments: {err}"));
            eprintln!("notepadpp-rs: {err}\nTry 'notepadpp-rs --help' for usage.");
            std::process::exit(2);
        }
    };
    let goto = cli
        .goto
        .take()
        .map(|(p, line, col)| (std::path::absolute(&p).unwrap_or(p), line, col));
    let encoding = cli.encoding.take();
    let force_new_instance = cli.force_new_instance;
    let reuse_window = cli.reuse_window;
    let wait = cli.wait;
    let check_update = cli.check_update;
    let raw_files = std::mem::take(&mut cli.files);
    if check_update {
        let state =
            npp_core::updater::check_for_update(env!("CARGO_PKG_VERSION"), "HHKK0127/notepadpp-rs");
        println!("{}", serde_json::to_string(&state).unwrap_or_default());
        if matches!(state, npp_core::updater::UpdateState::Error { .. }) {
            std::process::exit(1);
        }
        return;
    }
    // Resolve relative paths against this process's CWD so forwarding them
    // to an already-running instance opens the intended file.
    let files: Vec<PathBuf> = raw_files
        .into_iter()
        .map(|p| std::path::absolute(&p).unwrap_or(p))
        .collect();
    let diff = if cli.diff && files.len() == 2 {
        Some((files[0].clone(), files[1].clone()))
    } else {
        None
    };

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
    let has_options = goto.is_some() || diff.is_some() || encoding.is_some();
    let request = npp_core::ipc::LaunchRequest {
        files: if diff.is_some() {
            Vec::new()
        } else {
            files.clone()
        },
        goto: goto.clone(),
        diff: diff.clone(),
        encoding,
    };
    let should_forward = !force_new_instance
        && (!config.multi_instance || reuse_window)
        && (!files.is_empty() || goto.is_some() || diff.is_some() || encoding.is_some());
    let forwarded = if should_forward {
        if has_options {
            npp_core::ipc::try_send_request(&npp_core::Config::config_dir(), &request)
        } else {
            npp_core::ipc::try_send_files(&npp_core::Config::config_dir(), &files)
        }
    } else {
        false
    };
    if forwarded {
        if wait {
            while npp_core::ipc::is_server_running(&npp_core::Config::config_dir()) {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
        return;
    }
    let launch_files = if diff.is_some() { Vec::new() } else { files };
    npp_ui::run_with_options(
        launch_files,
        npp_ui::LaunchOptions {
            goto,
            diff,
            encoding,
            force_new_instance,
            reuse_window,
            wait,
            other_instance_running: false,
        },
    );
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
        let parsed = parse_args(&os(&["--new-instance", "a.txt"])).unwrap();
        assert!(parsed.force_new_instance);
        assert_eq!(parsed.files, vec![PathBuf::from("a.txt")]);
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
        let parsed = parse_args(&os(&["--", "-weird.txt"])).unwrap();
        assert!(!parsed.force_new_instance);
        assert_eq!(parsed.files, vec![PathBuf::from("-weird.txt")]);
    }

    #[test]
    fn percent_decode_handles_non_ascii_without_panicking() {
        assert_eq!(super::percent_decode("%E6%97%A5%E6%9C%AC"), "日本");
        assert_eq!(super::percent_decode("%あ"), "%あ");
        assert_eq!(super::percent_decode("100%完了"), "100%完了");
        assert_eq!(super::percent_decode("a%2"), "a%2");
    }

    #[test]
    fn parse_encoding_maps_unicode_code_pages_and_rejects_unknown() {
        assert_eq!(
            super::parse_encoding("65001").unwrap(),
            npp_core::Encoding::Utf8
        );
        assert_eq!(
            super::parse_encoding("1200").unwrap(),
            npp_core::Encoding::Utf16Le
        );
        assert!(super::parse_encoding("999").is_err());
        assert!(super::parse_encoding("OEM 437").is_ok());
    }

    #[test]
    fn deep_link_is_case_insensitive_but_respects_double_dash() {
        let parsed = parse_args(&os(&[
            "NOTEPADPP-RS://open?path=%2Ftmp%2Fa.txt&line=3&col=4",
        ]))
        .unwrap();
        let (path, line, col) = parsed.goto.unwrap();
        assert_eq!(path, PathBuf::from("/tmp/a.txt"));
        assert_eq!((line, col), (3, 4));
        let parsed = parse_args(&os(&["--", "notepadpp-rs://file"])).unwrap();
        assert!(parsed.goto.is_none());
        assert_eq!(parsed.files, vec![PathBuf::from("notepadpp-rs://file")]);
    }

    #[test]
    fn help_version_detected_after_other_options() {
        assert_eq!(
            super::detect_help_version(&os(&["--new-instance", "--help"])),
            Some("help")
        );
        assert_eq!(
            super::detect_help_version(&os(&["file.txt", "--version"])),
            Some("version")
        );
        assert_eq!(super::detect_help_version(&os(&["--", "--help"])), None);
        assert_eq!(super::detect_help_version(&os(&["--goto", "--help"])), None);
    }
}
