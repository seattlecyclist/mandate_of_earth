#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| mandate_fuzz::targets::structured_roundtrip(data));
