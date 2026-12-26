//! Text encoding detection and conversion.
//!
//! Ported from Notepad++'s `Utf8_16` / `EncodingMapper` behaviour:
//! BOM sniffing for UTF-8, UTF-16LE and UTF-16BE, UTF-8 validation, and a
//! code-page fallback driven by [`encoding_rs`] (the WHATWG encoding set, which
//! covers the code pages Notepad++ exposes in its Encoding menu).
//!
//! UTF-16 detection without a BOM is ported from notepad4's
//! `DetectUTF16LatinExt` (`src/EditEncoding.cpp`, BSD 3-Clause,
//! Copyright © Zufu Liu and contributors).
//!
//! Differences from Notepad++ (Boost/Windows code pages) are documented below:
//! the OEM/DOS code pages that the WHATWG set does not define (437, 720, 737,
//! 775, 850, 852, 855, 857, 858, 860, 861, 862, 863, 864, 865, 869) are decoded
//! and encoded with the tables in [`crate::oem`]; `IBM866` is provided by
//! `encoding_rs`. `windows-949` is treated as `EUC-KR` (as in WHATWG).

use encoding_rs::{EncoderResult, Encoding as RsEncoding};

use crate::oem::{OEM_PAGES, OemPage};

/// Encoding of a document.
///
/// `Ansi` mirrors Notepad++'s "ANSI" entry: the system code page (`GetACP()`
/// on Windows, Windows-1252 on other platforms). `CodePage` carries an
/// explicit Windows code page (932 = Shift_JIS, 936 = GB2312, 950 = Big5, …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Ansi,
    CodePage(u16),
}

/// Code page used for [`Encoding::Ansi`] on non-Windows platforms (1252).
/// On Windows the active system code page (`GetACP()`) is used instead.
pub const DEFAULT_ANSI_CODE_PAGE: u16 = 1252;

/// Active ANSI code page: `GetACP()` on Windows, 1252 elsewhere.
pub fn ansi_code_page() -> u16 {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetACP() -> u32;
        }
        let cp = unsafe { GetACP() };
        u16::try_from(cp).unwrap_or(DEFAULT_ANSI_CODE_PAGE)
    }
    #[cfg(not(windows))]
    {
        DEFAULT_ANSI_CODE_PAGE
    }
}

/// A code page entry: the Windows code page, the Notepad++ menu label and the
/// `encoding_rs` implementation.
pub struct CodePageInfo {
    pub code_page: u16,
    pub label: &'static str,
    pub encoding: &'static RsEncoding,
}

macro_rules! cp {
    ($cp:expr, $label:expr, $enc:expr) => {
        CodePageInfo {
            code_page: $cp,
            label: $label,
            encoding: $enc,
        }
    };
}

/// Code pages offered in the "Character sets" submenu (order follows
/// `Notepad_plus.rc`). Only pages available in the WHATWG set are listed.
pub static CODE_PAGES: &[CodePageInfo] = &[
    // Arabic
    cp!(28596, "ISO 8859-6", encoding_rs::ISO_8859_6),
    cp!(1256, "Windows-1256", encoding_rs::WINDOWS_1256),
    // Baltic
    cp!(28594, "ISO 8859-4", encoding_rs::ISO_8859_4),
    cp!(28603, "ISO 8859-13", encoding_rs::ISO_8859_13),
    cp!(1257, "Windows-1257", encoding_rs::WINDOWS_1257),
    // Celtic
    cp!(28604, "ISO 8859-14", encoding_rs::ISO_8859_14),
    // Cyrillic
    cp!(28595, "ISO 8859-5", encoding_rs::ISO_8859_5),
    cp!(20866, "KOI8-R", encoding_rs::KOI8_R),
    cp!(21866, "KOI8-U", encoding_rs::KOI8_U),
    cp!(10007, "Macintosh", encoding_rs::X_MAC_CYRILLIC),
    cp!(866, "OEM 866", encoding_rs::IBM866),
    cp!(1251, "Windows-1251", encoding_rs::WINDOWS_1251),
    // Central European
    cp!(1250, "Windows-1250", encoding_rs::WINDOWS_1250),
    // Chinese
    cp!(950, "Big5 (Traditional)", encoding_rs::BIG5),
    cp!(936, "GB2312 (Simplified)", encoding_rs::GBK),
    // Eastern European
    cp!(28592, "ISO 8859-2", encoding_rs::ISO_8859_2),
    // Greek
    cp!(28597, "ISO 8859-7", encoding_rs::ISO_8859_7),
    cp!(1253, "Windows-1253", encoding_rs::WINDOWS_1253),
    // Hebrew
    cp!(28598, "ISO 8859-8", encoding_rs::ISO_8859_8),
    cp!(1255, "Windows-1255", encoding_rs::WINDOWS_1255),
    // Japanese
    cp!(932, "Shift-JIS", encoding_rs::SHIFT_JIS),
    // Korean
    cp!(949, "Windows 949", encoding_rs::EUC_KR),
    cp!(51949, "EUC-KR", encoding_rs::EUC_KR),
    // Thai
    cp!(874, "TIS-620", encoding_rs::WINDOWS_874),
    // Turkish
    cp!(28593, "ISO 8859-3", encoding_rs::ISO_8859_3),
    cp!(28599, "ISO 8859-9", encoding_rs::WINDOWS_1254),
    cp!(1254, "Windows-1254", encoding_rs::WINDOWS_1254),
    // Vietnamese
    cp!(1258, "Windows-1258", encoding_rs::WINDOWS_1258),
    // Western European
    cp!(28591, "ISO 8859-1", encoding_rs::WINDOWS_1252),
    cp!(28605, "ISO 8859-15", encoding_rs::ISO_8859_15),
    cp!(1252, "Windows-1252", encoding_rs::WINDOWS_1252),
];

impl Encoding {
    /// Label shown in the status bar / encoding menu, matching Notepad++.
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8-BOM",
            Encoding::Utf16Le => "UTF-16 LE BOM",
            Encoding::Utf16Be => "UTF-16 BE BOM",
            Encoding::Ansi => "ANSI",
            Encoding::CodePage(cp) => code_page_info(cp)
                .map(|info| info.label)
                .or_else(|| oem_page(cp).map(|page| page.label))
                .unwrap_or("Unknown code page"),
        }
    }

    /// Resolve a label back to an encoding (as written by [`Encoding::label`]).
    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "UTF-8" => Some(Encoding::Utf8),
            "UTF-8-BOM" => Some(Encoding::Utf8Bom),
            "UTF-16 LE BOM" => Some(Encoding::Utf16Le),
            "UTF-16 BE BOM" => Some(Encoding::Utf16Be),
            "ANSI" => Some(Encoding::Ansi),
            _ => CODE_PAGES
                .iter()
                .find(|info| info.label == label)
                .map(|info| Encoding::CodePage(info.code_page))
                .or_else(|| {
                    OEM_PAGES
                        .iter()
                        .find(|page| page.label == label)
                        .map(|page| Encoding::CodePage(page.code_page))
                }),
        }
    }

    /// BOM emitted for this encoding (empty when there is none).
    pub fn bom(self) -> &'static [u8] {
        match self {
            Encoding::Utf8Bom => UTF8_BOM,
            Encoding::Utf16Le => UTF16LE_BOM,
            Encoding::Utf16Be => UTF16BE_BOM,
            _ => &[],
        }
    }

    /// The `encoding_rs` implementation for single-byte / code-page encodings.
    /// `None` for the UTF variants and for unknown code pages.
    pub fn rs_encoding(self) -> Option<&'static RsEncoding> {
        match self {
            Encoding::Ansi => {
                let cp = ansi_code_page();
                if cp == 65001 {
                    // Windows UTF-8 system locale.
                    Some(encoding_rs::UTF_8)
                } else {
                    code_page_info(cp).map(|i| i.encoding)
                }
            }
            Encoding::CodePage(cp) => code_page_info(cp).map(|i| i.encoding),
            _ => None,
        }
    }

    /// Whether this encoding is a (non-Unicode) code page.
    pub fn is_code_page(self) -> bool {
        matches!(self, Encoding::Ansi | Encoding::CodePage(_))
    }

    /// The OEM/DOS page backing this encoding, if any.
    pub fn oem_page(self) -> Option<&'static OemPage> {
        match self {
            Encoding::CodePage(cp) => oem_page(cp),
            _ => None,
        }
    }
}

fn code_page_info(code_page: u16) -> Option<&'static CodePageInfo> {
    CODE_PAGES.iter().find(|info| info.code_page == code_page)
}

fn oem_page(code_page: u16) -> Option<&'static OemPage> {
    OEM_PAGES.iter().find(|page| page.code_page == code_page)
}

/// Decode single-byte OEM text: bytes `0x00..0x7F` are ASCII, the rest come
/// from the page's high table.
fn decode_oem(bytes: &[u8], page: &OemPage) -> String {
    bytes
        .iter()
        .map(|&b| {
            if b < 0x80 {
                b as char
            } else {
                page.high[(b - 0x80) as usize]
            }
        })
        .collect()
}

/// Encode text with a single-byte OEM page, returning `(bytes, all_mapped)`.
/// Unmappable characters become `?`.
fn encode_oem(text: &str, page: &OemPage) -> (Vec<u8>, bool) {
    let mut out = Vec::with_capacity(text.len());
    let mut all = true;
    for c in text.chars() {
        if (c as u32) < 0x80 {
            out.push(c as u8);
        } else if c != '\u{FFFD}' {
            match page.high.iter().position(|&h| h == c) {
                Some(idx) => out.push(0x80 + idx as u8),
                None => {
                    out.push(b'?');
                    all = false;
                }
            }
        } else {
            out.push(b'?');
            all = false;
        }
    }
    (out, all)
}

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
const UTF16LE_BOM: &[u8] = &[0xFF, 0xFE];
const UTF16BE_BOM: &[u8] = &[0xFE, 0xFF];

/// Detect the encoding of `bytes`.
///
/// Order: BOMs, then UTF-16 without a BOM, then valid UTF-8, then ANSI.
/// The UTF-16 step follows notepad4's `DetectUTF16LatinExt` heuristic
/// (`src/EditEncoding.cpp`, BSD-3-Clause).
///
/// Multi-byte code pages (Shift_JIS / GBK / Big5 / EUC-KR) are **not**
/// auto-detected: the same bytes often decode cleanly as several of them
/// (a GBK byte pair is also valid EUC-KR), so a wrong guess is worse than the
/// ANSI default. Use the status-bar encoding menu to pick one explicitly.
pub fn detect_encoding(bytes: &[u8]) -> Encoding {
    if bytes.starts_with(UTF8_BOM) {
        Encoding::Utf8Bom
    } else if bytes.starts_with(UTF16LE_BOM) {
        Encoding::Utf16Le
    } else if bytes.starts_with(UTF16BE_BOM) {
        Encoding::Utf16Be
    } else if let Some(enc) = detect_utf16_without_bom(bytes) {
        enc
    } else if std::str::from_utf8(bytes).is_ok() {
        Encoding::Utf8
    } else {
        Encoding::Ansi
    }
}

/// Detect UTF-16 without a BOM, ported from notepad4's `DetectUTF16LatinExt`:
/// for U+0000..U+07FF text one byte of every 16-bit unit is 0x00..0x07 (the
/// unit's high byte), so `unit & 0xF800 == 0` holds for every unit under the
/// correct endianness. Checked before UTF-8 because pure-ASCII UTF-16 is also
/// valid UTF-8 (bytes with NULs), and the printable-text guard keeps binary
/// data from matching.
fn detect_utf16_without_bom(bytes: &[u8]) -> Option<Encoding> {
    if bytes.len() < 4 || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units = |le: bool| -> Vec<u16> {
        bytes
            .chunks(2)
            .map(|p| {
                if le {
                    u16::from_le_bytes([p[0], p[1]])
                } else {
                    u16::from_be_bytes([p[0], p[1]])
                }
            })
            .collect()
    };
    let looks_utf16 = |le: bool| -> bool {
        let u = units(le);
        // Every unit's high byte must be 0x00..0x07 (U+0000..U+07FF).
        if !u.iter().all(|&unit| unit & 0xF800 == 0) {
            return false;
        }
        // Most units must be printable text, not control/binary bytes.
        let good = u
            .iter()
            .filter(|&&unit| {
                unit == 0x09 || unit == 0x0A || unit == 0x0D || (0x20..0x0800).contains(&unit)
            })
            .count();
        !u.is_empty() && good * 2 >= u.len()
    };
    if looks_utf16(true) {
        Some(Encoding::Utf16Le)
    } else if looks_utf16(false) {
        Some(Encoding::Utf16Be)
    } else {
        None
    }
}

/// Decode `bytes` using `encoding`. BOMs are stripped.
pub fn decode(bytes: &[u8], encoding: Encoding) -> String {
    match encoding {
        Encoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        Encoding::Utf8Bom => String::from_utf8_lossy(strip_prefix(bytes, UTF8_BOM)).into_owned(),
        Encoding::Utf16Le => decode_utf16(strip_prefix(bytes, UTF16LE_BOM), u16::from_le_bytes),
        Encoding::Utf16Be => decode_utf16(strip_prefix(bytes, UTF16BE_BOM), u16::from_be_bytes),
        Encoding::Ansi | Encoding::CodePage(_) => {
            if let Some(page) = encoding.oem_page() {
                return decode_oem(bytes, page);
            }
            let Some(rs) = encoding.rs_encoding() else {
                // Unknown code page: fall back to Latin-1.
                return bytes.iter().map(|&b| b as char).collect();
            };
            let (cow, _) = rs.decode_without_bom_handling(bytes);
            cow.into_owned()
        }
    }
}

/// Encode `text` using `encoding`, adding a BOM where the encoding has one.
///
/// Characters that cannot be represented become `?` (matching Notepad++'s
/// save behaviour). `Document::to_bytes` upgrades to UTF-8 instead when that
/// would lose data.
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
        Encoding::Ansi | Encoding::CodePage(_) => {
            if let Some(page) = encoding.oem_page() {
                return encode_oem(text, page).0;
            }
            match encoding.rs_encoding() {
                Some(rs) => encode_code_page(text, rs),
                None => text
                    .chars()
                    .map(|c| if (c as u32) <= 0xFF { c as u8 } else { b'?' })
                    .collect(),
            }
        }
    }
}

/// Whether every character of `text` is representable in `encoding`.
pub fn can_encode(text: &str, encoding: Encoding) -> bool {
    match encoding {
        Encoding::Utf8 | Encoding::Utf8Bom | Encoding::Utf16Le | Encoding::Utf16Be => true,
        Encoding::Ansi | Encoding::CodePage(_) => {
            if let Some(page) = encoding.oem_page() {
                return encode_oem(text, page).1;
            }
            match encoding.rs_encoding() {
                Some(rs) => encode_code_page_lossy(text, rs).1,
                None => text.chars().all(|c| (c as u32) <= 0xFF),
            }
        }
    }
}

/// Whether every character of `text` is representable in the ANSI code page.
pub fn can_encode_ansi(text: &str) -> bool {
    can_encode(text, Encoding::Ansi)
}

/// Encode `text` with a code page, replacing unmappable characters with `?`.
fn encode_code_page(text: &str, rs: &'static RsEncoding) -> Vec<u8> {
    encode_code_page_lossy(text, rs).0
}

/// Encode `text` with a code page, returning `(bytes, all_representable)`.
///
/// Unmappable characters are replaced with `?` (as Notepad++ does), using
/// `encoding_rs`'s "without replacement" encoder so no HTML numeric character
/// references leak into the file.
fn encode_code_page_lossy(text: &str, rs: &'static RsEncoding) -> (Vec<u8>, bool) {
    let mut encoder = rs.new_encoder();
    let mut out: Vec<u8> = Vec::with_capacity(text.len() + 16);
    let mut src = text;
    let mut all_representable = true;
    loop {
        // Worst case is at most ~2 output bytes per input byte for the code
        // pages we support; reserve generously to avoid `OutputFull`.
        out.reserve(src.len() * 4 + 16);
        let (result, read) =
            encoder.encode_from_utf8_to_vec_without_replacement(src, &mut out, true);
        src = &src[read..];
        match result {
            EncoderResult::InputEmpty => break,
            EncoderResult::OutputFull => continue,
            EncoderResult::Unmappable(_) => {
                all_representable = false;
                out.push(b'?');
                // `read` already includes the unmappable character; advancing
                // `src` above consumed it.  Do not skip the following char.
                if read == 0 {
                    if let Some(ch) = src.chars().next() {
                        src = &src[ch.len_utf8()..];
                    } else {
                        break;
                    }
                }
            }
        }
    }
    (out, all_representable)
}

fn strip_prefix<'a>(bytes: &'a [u8], prefix: &[u8]) -> &'a [u8] {
    bytes.strip_prefix(prefix).unwrap_or(bytes)
}

fn decode_utf16(bytes: &[u8], to_u16: fn([u8; 2]) -> u16) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i + 1 < bytes.len() {
        units.push(to_u16([bytes[i], bytes[i + 1]]));
        i += 2;
    }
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
    fn encode_replaces_unmappable_without_dropping_next_char() {
        let bytes = encode("a日b", Encoding::CodePage(1252));
        assert_eq!(bytes, b"a?b");
    }

    #[test]
    fn detects_utf8_without_bom() {
        assert_eq!(detect_encoding("hello 世界".as_bytes()), Encoding::Utf8);
    }

    #[test]
    fn detects_utf16_without_bom() {
        // "hello" as UTF-16LE / BE (no BOM).
        let le: Vec<u8> = "hello".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let be: Vec<u8> = "hello".encode_utf16().flat_map(u16::to_be_bytes).collect();
        assert_eq!(detect_encoding(&le), Encoding::Utf16Le);
        assert_eq!(detect_encoding(&be), Encoding::Utf16Be);
        // A Latin-1 range string (é = U+00E9) is still within U+07FF.
        let le2: Vec<u8> = "café".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(detect_encoding(&le2), Encoding::Utf16Le);
    }

    #[test]
    fn detects_multibyte_code_pages() {
        // Multi-byte code pages are intentionally not auto-detected (a wrong
        // guess is worse than ANSI): see `detect_encoding`'s doc comment.
        let bytes = encode("日本語のテキスト", Encoding::CodePage(932));
        assert_eq!(detect_encoding(&bytes), Encoding::Ansi);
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
    fn oem_code_page_round_trip() {
        let enc = Encoding::CodePage(437);
        // CP437 0x9B = '¢', 0xE1 = 'ß'.
        let bytes = [0x9B, 0xE1, 0x41];
        let text = decode(&bytes, enc);
        assert_eq!(text, "¢ßA");
        assert_eq!(encode(&text, enc), bytes);
        assert!(can_encode(&text, enc));
        assert_eq!(enc.label(), "OEM 437");
        assert_eq!(Encoding::from_label("OEM 437"), Some(enc));
        assert!(enc.oem_page().is_some());
    }

    #[test]
    fn oem_unmappable_becomes_question_mark() {
        let enc = Encoding::CodePage(437);
        assert!(!can_encode("日本", enc));
        assert_eq!(encode("日", enc), vec![b'?']);
    }

    #[test]
    fn oem_pages_round_trip_mapped_bytes() {
        // Every mapped high byte round-trips through decode/encode.
        for page in crate::oem::OEM_PAGES {
            let enc = Encoding::CodePage(page.code_page);
            for b in 0x80u8..=0xFF {
                let text = decode(&[b], enc);
                let ch = text.chars().next().unwrap();
                if ch == '\u{FFFD}' {
                    continue; // unmapped in this page
                }
                assert_eq!(
                    encode(&text, enc),
                    vec![b],
                    "OEM {} byte {:#04X} did not round-trip",
                    page.code_page,
                    b
                );
            }
        }
    }

    #[test]
    fn roundtrips_unicode_encodings() {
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
    fn shift_jis_roundtrip() {
        let encoding = Encoding::CodePage(932);
        let text = "日本語のテキスト";
        assert!(can_encode(text, encoding));
        let bytes = encode(text, encoding);
        assert_eq!(decode(&bytes, encoding), text);
        // Detectable only as ANSI (no BOM), as in Notepad++.
        assert_eq!(detect_encoding(&bytes), Encoding::Ansi);
    }

    #[test]
    fn gbk_and_big5_roundtrip() {
        for (cp, text) in [(936u16, "中文文本"), (950u16, "繁體中文")] {
            let encoding = Encoding::CodePage(cp);
            assert!(can_encode(text, encoding));
            let bytes = encode(text, encoding);
            assert_eq!(decode(&bytes, encoding), text);
        }
    }

    #[test]
    fn windows_1252_roundtrip_and_lossy() {
        let encoding = Encoding::CodePage(1252);
        let text = "caf\u{00E9} \u{20AC}";
        assert!(can_encode(text, encoding));
        assert_eq!(decode(&encode(text, encoding), encoding), text);
        assert!(!can_encode("日本語", encoding));
        // Unmappable characters become '?'.
        assert_eq!(encode("あ", encoding), vec![b'?']);
    }

    #[test]
    fn ansi_uses_the_system_code_page() {
        let cp = ansi_code_page();
        let text = if cp == 932 {
            "日本語"
        } else if cp == 1252 {
            "caf\u{00E9}"
        } else {
            "ascii text"
        };
        assert_eq!(decode(&encode(text, Encoding::Ansi), Encoding::Ansi), text);
        assert!(can_encode_ansi(text));
    }

    #[test]
    fn labels_roundtrip() {
        for encoding in [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
            Encoding::Ansi,
            Encoding::CodePage(932),
            Encoding::CodePage(936),
            Encoding::CodePage(1251),
        ] {
            assert_eq!(Encoding::from_label(encoding.label()), Some(encoding));
        }
    }
}
