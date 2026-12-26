#![no_main]

use libfuzzer_sys::fuzz_target;
use npp_core::udl::UdlDef;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if text.len() > 16384 {
        return;
    }
    let defs = UdlDef::parse(text);
    for def in &defs {
        let xml = def.to_xml();
        let _ = UdlDef::parse(&xml);
    }
});
