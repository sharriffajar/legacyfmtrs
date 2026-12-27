//! Locked C ABI for `legacyfmtrs` (`liblegacyfmtrs.so.0`).
//!
//! Every exported function wraps execution in `std::panic::catch_unwind` and checks
//! incoming raw pointers for null before dereferencing.

use std::ffi::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::slice;

use legacyfmtrs_core::{detect_format, inspect, ContainerInfo, Error};

pub const LEGACYFMTRS_OK: i32 = 0;
pub const LEGACYFMTRS_ERR_NULL: i32 = -1;
pub const LEGACYFMTRS_ERR_TRUNCATED: i32 = -2;
pub const LEGACYFMTRS_ERR_SIGNATURE: i32 = -3;
pub const LEGACYFMTRS_ERR_MALFORMED: i32 = -4;
pub const LEGACYFMTRS_ERR_OVERFLOW: i32 = -5;
pub const LEGACYFMTRS_ERR_LIMIT: i32 = -6;
pub const LEGACYFMTRS_ERR_PREV_TAG_SIZE: i32 = -7;
pub const LEGACYFMTRS_ERR_UNKNOWN_FORMAT: i32 = -8;
pub const LEGACYFMTRS_ERR_BUFFER_TOO_SMALL: i32 = -9;
pub const LEGACYFMTRS_ERR_PANIC: i32 = -100;

const ABI_VERSION: u32 = 1;
const VERSION_STR: &[u8] = b"0.1.0\0";

/// Opaque handle representing a parsed container summary.
pub struct LegacyFmtrsHandle {
    info: ContainerInfo,
    json: String,
}

fn error_code(err: &Error) -> i32 {
    match err {
        Error::Truncated { .. } => LEGACYFMTRS_ERR_TRUNCATED,
        Error::InvalidSignature(_) => LEGACYFMTRS_ERR_SIGNATURE,
        Error::Malformed(_) => LEGACYFMTRS_ERR_MALFORMED,
        Error::Overflow(_) => LEGACYFMTRS_ERR_OVERFLOW,
        Error::LimitExceeded(_) => LEGACYFMTRS_ERR_LIMIT,
        Error::PrevTagSizeMismatch { .. } => LEGACYFMTRS_ERR_PREV_TAG_SIZE,
        Error::UnknownFormat => LEGACYFMTRS_ERR_UNKNOWN_FORMAT,
        Error::InvalidInput(_) => LEGACYFMTRS_ERR_MALFORMED,
    }
}

/// Returns the ABI version integer.
#[no_mangle]
pub extern "C" fn legacyfmtrs_abi_version() -> u32 {
    ABI_VERSION
}

/// Returns a static NUL-terminated library version string.
#[no_mangle]
pub extern "C" fn legacyfmtrs_version_string() -> *const c_char {
    VERSION_STR.as_ptr().cast::<c_char>()
}

/// Returns a static NUL-terminated description for a status code.
#[no_mangle]
pub extern "C" fn legacyfmtrs_status_message(code: i32) -> *const c_char {
    let msg: &[u8] = match code {
        LEGACYFMTRS_OK => b"ok\0",
        LEGACYFMTRS_ERR_NULL => b"null pointer\0",
        LEGACYFMTRS_ERR_TRUNCATED => b"truncated input\0",
        LEGACYFMTRS_ERR_SIGNATURE => b"invalid signature\0",
        LEGACYFMTRS_ERR_MALFORMED => b"malformed container\0",
        LEGACYFMTRS_ERR_OVERFLOW => b"arithmetic overflow\0",
        LEGACYFMTRS_ERR_LIMIT => b"limit exceeded\0",
        LEGACYFMTRS_ERR_PREV_TAG_SIZE => b"FLV PreviousTagSize mismatch\0",
        LEGACYFMTRS_ERR_UNKNOWN_FORMAT => b"unknown container format\0",
        LEGACYFMTRS_ERR_BUFFER_TOO_SMALL => b"output buffer too small\0",
        LEGACYFMTRS_ERR_PANIC => b"internal panic caught at ABI boundary\0",
        _ => b"unknown status\0",
    };
    msg.as_ptr().cast::<c_char>()
}

/// Auto-detects container format from `data[..len]`.
/// Returns 0 for unknown, 1 for FLV, 2 for AVI, 3 for ASF, 4 for NUT, or negative on error.
///
/// # Safety
/// If `data` is non-null, it must be valid for reads of `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn legacyfmtrs_detect_format(data: *const u8, len: usize) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if data.is_null() {
            return LEGACYFMTRS_ERR_NULL;
        }
        let bytes = slice::from_raw_parts(data, len);
        match detect_format(bytes) {
            Some(fmt) => fmt.code() as i32,
            None => 0,
        }
    }))
    .unwrap_or(LEGACYFMTRS_ERR_PANIC)
}

/// Inspects `data[..len]` and writes a heap-allocated handle into `*out_handle`.
/// Caller must release the handle using `legacyfmtrs_handle_free`.
///
/// # Safety
/// If `data` is non-null, it must be valid for reads of `len` bytes.
/// If `out_handle` is non-null, it must be valid for writes of one pointer.
#[no_mangle]
pub unsafe extern "C" fn legacyfmtrs_inspect(
    data: *const u8,
    len: usize,
    out_handle: *mut *mut LegacyFmtrsHandle,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if data.is_null() || out_handle.is_null() {
            return LEGACYFMTRS_ERR_NULL;
        }
        *out_handle = std::ptr::null_mut();
        let bytes = slice::from_raw_parts(data, len);
        match inspect(bytes) {
            Ok(info) => {
                let json = info.to_json();
                let handle = Box::new(LegacyFmtrsHandle { info, json });
                *out_handle = Box::into_raw(handle);
                LEGACYFMTRS_OK
            }
            Err(e) => error_code(&e),
        }
    }))
    .unwrap_or(LEGACYFMTRS_ERR_PANIC)
}

/// Frees a handle previously returned by `legacyfmtrs_inspect`. Safe to call with null.
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `legacyfmtrs_inspect` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn legacyfmtrs_handle_free(handle: *mut LegacyFmtrsHandle) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !handle.is_null() {
            drop(Box::from_raw(handle));
        }
    }));
}

/// Returns the container format code (1=FLV, 2=AVI, 3=ASF, 4=NUT), or negative on error.
///
/// # Safety
/// `handle` must be null or a live pointer returned by `legacyfmtrs_inspect`.
#[no_mangle]
pub unsafe extern "C" fn legacyfmtrs_handle_format(handle: *const LegacyFmtrsHandle) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return LEGACYFMTRS_ERR_NULL;
        }
        (*handle).info.format.code() as i32
    }))
    .unwrap_or(LEGACYFMTRS_ERR_PANIC)
}

/// Returns the number of tracks/streams in the container.
///
/// # Safety
/// `handle` must be null or a live pointer returned by `legacyfmtrs_inspect`.
#[no_mangle]
pub unsafe extern "C" fn legacyfmtrs_handle_stream_count(handle: *const LegacyFmtrsHandle) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return 0;
        }
        (*handle).info.tracks.len() as u32
    }))
    .unwrap_or(0)
}

/// Returns the number of packets/chunks/data packets reported by the container.
///
/// # Safety
/// `handle` must be null or a live pointer returned by `legacyfmtrs_inspect`.
#[no_mangle]
pub unsafe extern "C" fn legacyfmtrs_handle_packet_count(handle: *const LegacyFmtrsHandle) -> u64 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return 0;
        }
        (*handle).info.packet_count
    }))
    .unwrap_or(0)
}

/// Returns the container duration in milliseconds, or -1.0 if unavailable.
///
/// # Safety
/// `handle` must be null or a live pointer returned by `legacyfmtrs_inspect`.
#[no_mangle]
pub unsafe extern "C" fn legacyfmtrs_handle_duration_ms(handle: *const LegacyFmtrsHandle) -> f64 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return -1.0;
        }
        (*handle).info.duration_ms.unwrap_or(-1.0)
    }))
    .unwrap_or(-1.0)
}

/// Copies the UTF-8 JSON summary (without NUL terminator) into `buf[..buf_len]`.
/// If `buf` is null or `buf_len` is 0, returns the required byte length.
/// On success returns the number of bytes written; on error returns a negative code.
///
/// # Safety
/// `handle` must be null or a live pointer returned by `legacyfmtrs_inspect`.
/// If `buf` is non-null and `buf_len > 0`, `buf` must be valid for writes of `buf_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn legacyfmtrs_handle_summary_json(
    handle: *const LegacyFmtrsHandle,
    buf: *mut u8,
    buf_len: usize,
) -> i64 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return i64::from(LEGACYFMTRS_ERR_NULL);
        }
        let json = (*handle).json.as_bytes();
        if buf.is_null() || buf_len == 0 {
            return json.len() as i64;
        }
        if buf_len < json.len() {
            return i64::from(LEGACYFMTRS_ERR_BUFFER_TOO_SMALL);
        }
        std::ptr::copy_nonoverlapping(json.as_ptr(), buf, json.len());
        json.len() as i64
    }))
    .unwrap_or(i64::from(LEGACYFMTRS_ERR_PANIC))
}
