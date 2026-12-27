//! Lossless path encoding helpers shared by IPC, sessions and backups.
//!
//! Unix paths are arbitrary byte strings and Windows paths are UTF-16 code
//! unit sequences, so neither can round-trip through `Path::to_string_lossy`.
//! These helpers encode the native representation as hex and decode it back
//! to the original `PathBuf`.

use std::path::{Path, PathBuf};

/// Encode bytes as lowercase hexadecimal.
pub fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Decode lowercase or uppercase hexadecimal into bytes.
pub fn hex_to_bytes(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let digit = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        out.push((digit(pair[0])? << 4) | digit(pair[1])?);
    }
    Some(out)
}

/// Encode a path into its native lossless byte representation.
pub fn path_to_bytes(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let mut out = Vec::new();
        for unit in path.as_os_str().encode_wide() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out
    }
    #[cfg(not(any(unix, windows)))]
    {
        path.to_string_lossy().as_bytes().to_vec()
    }
}

/// Decode bytes produced by [`path_to_bytes`] back into a path.
pub fn bytes_to_path(buf: &[u8]) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Some(PathBuf::from(<std::ffi::OsStr as OsStrExt>::from_bytes(
            buf,
        )))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        if buf.len() % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = buf
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        Some(PathBuf::from(std::ffi::OsString::from_wide(&units)))
    }
    #[cfg(not(any(unix, windows)))]
    {
        std::str::from_utf8(buf).ok().map(PathBuf::from)
    }
}

/// Losslessly encode a path as hex for JSON storage or backup keys.
pub fn path_to_hex(path: &Path) -> String {
    bytes_to_hex(&path_to_bytes(path))
}

/// Decode a path from [`path_to_hex`]. Empty or malformed input yields `None`.
pub fn path_from_hex(text: &str) -> Option<PathBuf> {
    let bytes = hex_to_bytes(text)?;
    if bytes.is_empty() {
        return None;
    }
    bytes_to_path(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_hex_is_rejected() {
        assert_eq!(path_from_hex(""), None);
    }

    #[test]
    fn path_hex_roundtrips() {
        let path = Path::new("/tmp/日本語 file.txt");
        let encoded = path_to_hex(path);
        assert_eq!(path_from_hex(&encoded).as_deref(), Some(path));
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_path_roundtrips() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let path = PathBuf::from(OsStr::from_bytes(b"/tmp/\xff\xfe.txt"));
        let encoded = path_to_hex(&path);
        assert_eq!(path_from_hex(&encoded), Some(path));
    }
}
