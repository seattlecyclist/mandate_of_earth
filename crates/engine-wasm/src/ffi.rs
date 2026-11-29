//! WebAssembly exports. No `wasm-bindgen`, no pointer reads in Rust: JS asks for a buffer,
//! writes the request into it, and reads the reply from the output buffer. Three exports.

#![allow(unsafe_code)] // only for `#[no_mangle]`; this file has no unsafe blocks

use crate::api::Session;
use std::cell::RefCell;

thread_local! {
    static SESSION: RefCell<Session> = RefCell::new(Session::default());
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Reserve `len` bytes for the next request and return their address in linear memory.
/// The address stays valid until the next call to this function.
#[no_mangle]
pub extern "C" fn moe_input(len: usize) -> usize {
    INPUT.with(|b| {
        let mut b = b.borrow_mut();
        b.clear();
        b.resize(len, 0);
        b.as_ptr() as usize
    })
}

/// Run the request in the input buffer: `op_len` bytes of operation name, then the
/// argument. Returns the length of the JSON reply, which `moe_output` addresses.
#[no_mangle]
pub extern "C" fn moe_call(op_len: usize) -> usize {
    let reply = INPUT.with(|b| {
        let b = b.borrow();
        let (op, arg) = b.split_at(op_len.min(b.len()));
        match (std::str::from_utf8(op), std::str::from_utf8(arg)) {
            (Ok(op), Ok(arg)) => SESSION.with(|s| s.borrow_mut().call(op, arg)),
            _ => r#"{"error":"request is not valid UTF-8"}"#.to_string(),
        }
    });
    OUTPUT.with(|o| {
        *o.borrow_mut() = reply.into_bytes();
        o.borrow().len()
    })
}

/// Address of the last reply. Valid until the next call.
#[no_mangle]
pub extern "C" fn moe_output() -> usize {
    OUTPUT.with(|o| o.borrow().as_ptr() as usize)
}
