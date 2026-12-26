//! Example dynamic plugin for notepadpp-rs.
//!
//! Build with `cargo build -p npp-plugin-reverse --release` and copy
//! `target/release/libnpp_plugin_reverse.so` to `~/.config/notepadpp-rs/plugins/`.

use std::os::raw::c_char;

use npp_plugin::{NPP_PLUGIN_ABI_VERSION, NppPluginVtable};

const NAME: &[u8] = b"Example\0";
const CMD_REVERSE: &[u8] = b"reverse\0";
const CMD_UPPER: &[u8] = b"upper\0";
const LABEL_REVERSE: &[u8] = b"Reverse text\0";
const LABEL_UPPER: &[u8] = b"UPPERCASE\0";

unsafe extern "C" fn command_id(index: u32) -> *const c_char {
    if index == 0 {
        CMD_REVERSE.as_ptr() as *const c_char
    } else {
        CMD_UPPER.as_ptr() as *const c_char
    }
}

unsafe extern "C" fn command_label(index: u32) -> *const c_char {
    if index == 0 {
        LABEL_REVERSE.as_ptr() as *const c_char
    } else {
        LABEL_UPPER.as_ptr() as *const c_char
    }
}

/// Transform `input` according to `id`. See `NppPluginVtable::run` for the
/// buffer protocol.
unsafe extern "C" fn run(
    id: *const c_char,
    input: *const u8,
    len: usize,
    out: *mut u8,
    cap: usize,
) -> isize {
    if id.is_null() {
        return -1;
    }
    let id = unsafe { std::ffi::CStr::from_ptr(id) }.to_string_lossy();
    let text = if input.is_null() {
        ""
    } else {
        unsafe { std::str::from_utf8(std::slice::from_raw_parts(input, len)).unwrap_or("") }
    };
    let result: String = match id.as_ref() {
        "reverse" => text.chars().rev().collect(),
        "upper" => text.to_uppercase(),
        _ => return -1,
    };
    let bytes = result.as_bytes();
    if out.is_null() || cap == 0 {
        return bytes.len() as isize;
    }
    let n = bytes.len().min(cap);
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, n) };
    n as isize
}

static VTABLE: NppPluginVtable = NppPluginVtable {
    abi_version: NPP_PLUGIN_ABI_VERSION,
    name: NAME.as_ptr() as *const c_char,
    command_count: 2,
    command_id: Some(command_id),
    command_label: Some(command_label),
    run: Some(run),
};

/// Entry point looked up by the host.
#[unsafe(no_mangle)]
pub extern "C" fn npp_plugin_vtable() -> *const NppPluginVtable {
    &VTABLE
}
