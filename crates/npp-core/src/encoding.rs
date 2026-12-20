//! Text encoding detection and conversion.
//!
//! Ported from Notepad++'s `Utf8_16` / `EncodingMapper` behaviour:
//! BOM sniffing for UTF-8, UTF-16LE and UTF-16BE, UTF-8 validation,
//! and an ANSI fallback.

/// Encoding of a document.
///
/// `Ansi` currently maps bytes to Unicode code points 1:1 (Latin-1). The real
/// Notepad++ maps ANSI to the system code page (e.g. Windows-1252); a code page
/// table port is planned (see docs/porting-plan.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Ansi,
}

impl Encoding {
    /// Label shown in the status bar, matching Notepad++ naming.
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8-BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Ansi => "ANSI",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "UTF-8" => Some(Encoding::Utf8),
            "UTF-8-BOM" => Some(Encoding::Utf8Bom),
            "UTF-16 LE" => Some(Encoding::Utf16Le),
            "UTF-16 BE" => Some(Encoding::Utf16Be),
            "ANSI" => Some(Encoding::Ansi),
            _ => None,
        }
    }

    pub fn bom(self) -> &'static [u8] {
        match self {
            Encoding::Utf8 => &[],
            Encoding::Utf8Bom => &[0xEF, 0xBB, 0xBF],
            Encoding::Utf16Le => &[0xFF, 0xFE],
            Encoding::Utf16Be => &[0xFE, 0xFF],
            Encoding::Ansi => &[],
        }
    }
}

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
const UTF16LE_BOM: &[u8] = &[0xFF, 0xFE];
const UTF16BE_BOM: &[u8] = &[0xFE, 0xFF];

/// Detect the encoding of `bytes`.
///
/// Order matches Notepad++'s loader: BOMs first, then valid UTF-8, then ANSI.
pub fn detect_encoding(bytes: &[u8]) -> Encoding {
    if bytes.starts_with(UTF8_BOM) {
        Encoding::Utf8Bom
    } else if bytes.starts_with(UTF16LE_BOM) {
        Encoding::Utf16Le
    } else if bytes.starts_with(UTF16BE_BOM) {
        Encoding::Utf16Be
    } else if std::str::from_utf8(bytes).is_ok() {
        Encoding::Utf8
    } else {
        Encoding::Ansi
    }
}

/// Decode `bytes` using `encoding`. BOMs are stripped.
pub fn decode(bytes: &[u8], encoding: Encoding) -> String {
    match encoding {
        Encoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        Encoding::Utf8Bom => String::from_utf8_lossy(strip_prefix(bytes, UTF8_BOM)).into_owned(),
        Encoding::Utf16Le => decode_utf16(strip_prefix(bytes, UTF16LE_BOM), u16::from_le_bytes),
        Encoding::Utf16Be => decode_utf16(strip_prefix(bytes, UTF16BE_BOM), u16::from_be_bytes),
        Encoding::Ansi => bytes.iter().map(|&b| b as char).collect(),
    }
}

/// Encode `text` using `encoding`, adding a BOM where the encoding has one.
///
/// For `Ansi`, characters outside U+0000..=U+00FF are encoded as `?`.
/// `Document::to_bytes` upgrades to UTF-8 instead when that would lose data.
pub fn encode(text: &str, encoding: Encoding) -> Vec<u8> {
    match encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Bom => {
            let mut out = Vec::with_capacity(UTF8_BOM.len() + text.len());
            out.extend_from_slice(UTF8_BOM);
            out.extend_from_slice(text.as_bytes());
            out
        }
        Encoding::Utf16Le => encode_utf16(text, UTF16LE_BOM, u16::to_le_bytes),
        Encoding::Utf16Be => encode_utf16(text, UTF16BE_BOM, u16::to_be_bytes),
        Encoding::Ansi => text
            .chars()
            .map(|c| if (c as u32) <= 0xFF { c as u8 } else { b'?' })
            .collect(),
    }
}

/// Whether every character of `text` is representable in the ANSI (Latin-1)
/// subset implemented here.
pub fn can_encode_ansi(text: &str) -> bool {
    text.chars().all(|c| (c as u32) <= 0xFF)
}

fn strip_prefix<'a>(bytes: &'a [u8], prefix: &[u8]) -> &'a [u8] {
    bytes.strip_prefix(prefix).unwrap_or(bytes)
}

fn decode_utf16(bytes: &[u8], to_u16: fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| to_u16([pair[0], pair[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

fn encode_utf16(text: &str, bom: &[u8], from_u16: fn(u16) -> [u8; 2]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bom.len() + text.len() * 2);
    out.extend_from_slice(bom);
    for unit in text.encode_utf16() {
        out.extend_from_slice(&from_u16(unit));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_utf8_without_bom() {
        assert_eq!(detect_encoding("hello 世界".as_bytes()), Encoding::Utf8);
    }

    #[test]
    fn detects_boms() {
        assert_eq!(
            detect_encoding(&[0xEF, 0xBB, 0xBF, b'a']),
            Encoding::Utf8Bom
        );
        assert_eq!(detect_encoding(&[0xFF, 0xFE, b'a', 0]), Encoding::Utf16Le);
        assert_eq!(detect_encoding(&[0xFE, 0xFF, 0, b'a']), Encoding::Utf16Be);
    }

    #[test]
    fn detects_ansi_for_invalid_utf8() {
        assert_eq!(detect_encoding(&[0x82, 0xA0]), Encoding::Ansi);
    }

    #[test]
    fn roundtrips_each_encoding() {
        let text = "abc\n日本語";
        for encoding in [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
        ] {
            let bytes = encode(text, encoding);
            assert_eq!(detect_encoding(&bytes), encoding);
            assert_eq!(decode(&bytes, encoding), text);
        }
    }

    #[test]
    fn ansi_roundtrip_for_latin1() {
        let text = "caf\u{00E9}";
        let bytes = encode(text, Encoding::Ansi);
        assert!(can_encode_ansi(text));
        assert_eq!(decode(&bytes, Encoding::Ansi), text);
        assert!(!can_encode_ansi("日本語"));
    }
}
