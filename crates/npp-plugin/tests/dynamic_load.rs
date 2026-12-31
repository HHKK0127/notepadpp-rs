//! Loads the example dynamic plugin when it has been built.

use std::path::{Path, PathBuf};

/// Returns target directories to search, most specific first.
///
/// `CARGO_TARGET_DIR` overrides cargo's default `target` directory, and custom
/// `build.target-dir` config is not exported to tests, so the test binary's
/// own location (somewhere under `<target>/<profile>/`) is also consulted.
fn candidate_target_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push = |dir: PathBuf| {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };

    if let Some(dir) = std::env::var_os("CARGO_TARGET_DIR").filter(|dir| !dir.is_empty()) {
        let dir = PathBuf::from(dir);
        if dir.is_absolute() {
            push(dir);
        } else {
            if let Ok(cwd) = std::env::current_dir() {
                push(cwd.join(&dir));
            }
            push(root.join(&dir));
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1) {
            if matches!(
                ancestor.file_name().and_then(|name| name.to_str()),
                Some("debug" | "release")
            ) {
                if let Some(target_dir) = ancestor.parent() {
                    push(target_dir.to_path_buf());
                }
                break;
            }
        }
    }

    push(root.join("target"));
    dirs
}

#[test]
fn loads_example_plugin_from_target() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().unwrap().parent().unwrap();
    let file_names = [
        "libnpp_plugin_reverse.so",
        "libnpp_plugin_reverse.dylib",
        "npp_plugin_reverse.dll",
    ];
    let mut candidates = Vec::new();
    for target_dir in candidate_target_dirs(root) {
        for profile in ["debug", "release"] {
            for file_name in file_names {
                candidates.push(target_dir.join(profile).join(file_name));
            }
        }
    }
    let Some(src) = candidates.into_iter().find(|p| p.exists()) else {
        eprintln!("skipping: build npp-plugin-reverse first");
        return;
    };
    let dir = std::env::temp_dir().join(format!("npp-plugins-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dst = dir.join(src.file_name().unwrap());
    std::fs::copy(&src, &dst).unwrap();

    let plugins = npp_plugin::dynamic::DynamicPlugins::load_dir(&dir);
    assert!(plugins.errors().is_empty(), "{:?}", plugins.errors());
    let commands = plugins.commands();
    assert!(
        commands
            .iter()
            .any(|(plugin, id, _)| plugin == "Example" && id == "reverse"),
        "{commands:?}"
    );
    assert_eq!(
        plugins.run("Example", "reverse", "abc").as_deref(),
        Some("cba")
    );
    assert_eq!(
        plugins.run("Example", "upper", "abc").as_deref(),
        Some("ABC")
    );
    assert!(plugins.run("Example", "missing", "abc").is_none());

    let _ = std::fs::remove_dir_all(&dir);
}
