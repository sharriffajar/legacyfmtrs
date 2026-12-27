//! Minimal `wasm32-unknown-unknown` container inspector bridge.

use std::cell::RefCell;
use std::slice;

use legacyfmtrs_core::io::json_escape;
use legacyfmtrs_core::{detect_format, inspect};

thread_local! {
    static RESULT_BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn set_result(bytes: Vec<u8>) {
    RESULT_BUF.with(|cell| {
        *cell.borrow_mut() = bytes;
    });
}

#[no_mangle]
pub extern "C" fn alloc_buf(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len);
    let ptr = v.as_mut_ptr();
    std::mem::forget(v);
    ptr
}

/// Releases a buffer allocated by `alloc_buf`.
///
/// # Safety
/// `ptr` must be null or a pointer previously returned by `alloc_buf(len)`.
#[no_mangle]
pub unsafe extern "C" fn free_buf(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        drop(Vec::from_raw_parts(ptr, 0, len));
    }
}

/// Auto-detects the container format code from `ptr[..len]`.
///
/// # Safety
/// If `ptr` is non-null, it must be valid for reads of `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn detect_format_code(ptr: *const u8, len: usize) -> u32 {
    if ptr.is_null() {
        return 0;
    }
    let bytes = slice::from_raw_parts(ptr, len);
    detect_format(bytes).map(|f| f.code()).unwrap_or(0)
}

/// Inspects `ptr[..len]` and stores the UTF-8 JSON summary in the result buffer.
///
/// # Safety
/// If `ptr` is non-null, it must be valid for reads of `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn inspect_container(ptr: *const u8, len: usize) -> u32 {
    if ptr.is_null() {
        set_result(br#"{"error":"null buffer"}"#.to_vec());
        return 0;
    }
    let bytes = slice::from_raw_parts(ptr, len);
    match inspect(bytes) {
        Ok(info) => {
            set_result(info.to_json().into_bytes());
            1
        }
        Err(e) => {
            let msg = format!("{{\"error\":\"{}\"}}", json_escape(&e.to_string()));
            set_result(msg.into_bytes());
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn result_ptr() -> *const u8 {
    RESULT_BUF.with(|cell| cell.borrow().as_ptr())
}

#[no_mangle]
pub extern "C" fn result_len() -> usize {
    RESULT_BUF.with(|cell| cell.borrow().len())
}
