#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| mandate_fuzz::targets::event_json(data));
