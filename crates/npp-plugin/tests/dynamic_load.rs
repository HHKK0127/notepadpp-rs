//! Loads the example dynamic plugin when it has been built.

use std::path::PathBuf;

#[test]
fn loads_example_plugin_from_target() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().unwrap().parent().unwrap();
    let candidates = [
        root.join("target/debug/libnpp_plugin_reverse.so"),
        root.join("target/release/libnpp_plugin_reverse.so"),
        root.join("target/debug/libnpp_plugin_reverse.dylib"),
        root.join("target/release/libnpp_plugin_reverse.dylib"),
        root.join("target/debug/npp_plugin_reverse.dll"),
        root.join("target/release/npp_plugin_reverse.dll"),
    ];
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
