#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| mandate_fuzz::targets::match_state_json(data));
