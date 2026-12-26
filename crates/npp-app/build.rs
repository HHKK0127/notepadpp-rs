//! Embed the Windows application icon and version resource into the executable.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../packaging/windows/notepadpp-rs.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon = manifest_dir
        .join("../../packaging/windows/notepadpp-rs.ico")
        .canonicalize()
        .expect("packaging/windows/notepadpp-rs.ico must exist");
    let icon_text = icon.display().to_string().replace('\\', "\\\\");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let (major, minor, patch) = parse_version(&version);

    let rc = format!(
        r#"1 ICON "{icon_text}"

1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "notepadpp-rs contributors"
            VALUE "FileDescription", "notepadpp-rs - Notepad++ style text editor"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "notepadpp-rs"
            VALUE "LegalCopyright", "GPL-3.0-or-later"
            VALUE "OriginalFilename", "notepadpp-rs.exe"
            VALUE "ProductName", "notepadpp-rs"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#
    );
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("notepadpp-rs.rc");
    std::fs::write(&rc_path, rc).expect("write generated resource script");
    embed_resource::compile(&rc_path, embed_resource::NONE)
        .manifest_optional()
        .expect("compile Windows resources");
}

fn parse_version(version: &str) -> (u16, u16, u16) {
    let mut parts = version.split('.');
    let mut next = || parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (next(), next(), next())
}
