//! Domain-agnostic C-ABI primitives (seed for the standalone `Stent` project).
//!
//! This module intentionally has **zero** Bitcoin or `blvm-*` dependencies.
//! ABI version `0.3.0` (`0x0000_0300`).

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;

/// Packed semantic version: `(major << 16) | (minor << 8) | patch`.
/// Currently `0.3.0` (`0x0000_0300`).
pub const BLVM_ABI_VERSION_MAJOR: u32 = 0;
pub const BLVM_ABI_VERSION_MINOR: u32 = 3;
pub const BLVM_ABI_VERSION_PATCH: u32 = 0;

pub const BLVM_ABI_VERSION_PACKED: u32 =
    (BLVM_ABI_VERSION_MAJOR << 16) | (BLVM_ABI_VERSION_MINOR << 8) | BLVM_ABI_VERSION_PATCH;

thread_local! {
    static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Uniform C-ABI status codes returned by every `extern "C"` entry point.
///
/// `0` indicates success; negative values strictly separate operational/DB/panic
/// failures from consensus/protocol rejections so nodes never misclassify a
/// transient I/O or panic error as an invalid block.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlvmStatus {
    /// Operation succeeded (or validation passed).
    BlvmOk = 0,
    /// Invalid pointer, length, enum tag, or missing required context argument.
    BlvmInvalidArg = -1,
    /// Input bytes failed structural/wire decoding.
    BlvmMalformedInput = -2,
    /// Well-formed input was rejected by consensus rules.
    BlvmConsensusInvalid = -3,
    /// Well-formed input was rejected by policy/mempool rules.
    BlvmPolicyRejected = -4,
    /// P2P frame magic, checksum, command, or size limit check failed.
    BlvmProtocolInvalid = -5,
    /// Caller-provided callback returned an error or malformed data.
    BlvmCallbackFailed = -6,
    /// A required input/UTXO could not be resolved by the caller.
    BlvmMissingUtxo = -7,
    /// Caller database / storage read failed (distinct from consensus invalidity).
    BlvmDbReadFailed = -8,
    /// A Rust panic was caught at the FFI boundary (no unwinding occurred).
    BlvmInternalPanic = -99,
}

/// Rust-allocated byte buffer passed across the C ABI.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct BlvmBuffer {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

impl BlvmBuffer {
    #[inline]
    pub const fn empty() -> Self {
        Self {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        }
    }

    #[inline]
    pub fn from_vec(mut v: Vec<u8>) -> Self {
        if v.capacity() == 0 {
            return Self::empty();
        }
        let ptr = v.as_mut_ptr();
        let len = v.len();
        let cap = v.capacity();
        std::mem::forget(v);
        Self { ptr, len, cap }
    }

    /// # Safety
    /// `self` must either be empty or originate from `BlvmBuffer::from_vec` and not be freed twice.
    #[inline]
    pub unsafe fn free(self) {
        if !self.ptr.is_null() && self.cap > 0 {
            let _ = unsafe { Vec::from_raw_parts(self.ptr, self.len, self.cap) };
        }
    }
}

#[inline]
pub fn set_last_error(msg: impl Into<String>) {
    let s = msg.into();
    LAST_ERROR.with(|slot| {
        *slot.borrow_mut() = s;
    });
}

#[inline]
pub fn clear_last_error() {
    LAST_ERROR.with(|slot| {
        slot.borrow_mut().clear();
    });
}

/// Wrap an `extern "C"` implementation body so Rust panics are caught and mapped
/// to `BlvmStatus::BlvmInternalPanic` (`-99`) instead of unwinding across the C ABI.
pub fn ffi_guard<F>(f: F) -> i32
where
    F: FnOnce() -> Result<i32, (BlvmStatus, String)>,
{
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(code)) => {
            clear_last_error();
            code
        }
        Ok(Err((status, msg))) => {
            set_last_error(msg);
            status as i32
        }
        Err(payload) => {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                format!("rust panic caught at FFI boundary: {s}")
            } else if let Some(s) = payload.downcast_ref::<String>() {
                format!("rust panic caught at FFI boundary: {s}")
            } else {
                "rust panic caught at FFI boundary (non-string payload)".to_string()
            };
            set_last_error(msg);
            BlvmStatus::BlvmInternalPanic as i32
        }
    }
}

/// Validate a caller-borrowed byte slice `(ptr, len)`.
///
/// # Safety
/// If `ptr` is non-null and `len > 0`, `ptr` must be valid for reads of `len` bytes.
pub unsafe fn borrowed_slice<'a>(
    ptr: *const u8,
    len: usize,
    name: &str,
) -> Result<&'a [u8], (BlvmStatus, String)> {
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err((
            BlvmStatus::BlvmInvalidArg,
            format!("{name} pointer is null with non-zero len {len}"),
        ));
    }
    if len > isize::MAX as usize {
        return Err((
            BlvmStatus::BlvmInvalidArg,
            format!("{name} length {len} exceeds isize::MAX"),
        ));
    }
    Ok(unsafe { slice::from_raw_parts(ptr, len) })
}

/// Validate a caller-borrowed typed slice `(ptr, count)`.
///
/// # Safety
/// If `ptr` is non-null and `count > 0`, `ptr` must be aligned and valid for `count` `T`s.
pub unsafe fn borrowed_typed_slice<'a, T>(
    ptr: *const T,
    count: usize,
    name: &str,
) -> Result<&'a [T], (BlvmStatus, String)> {
    if count == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err((
            BlvmStatus::BlvmInvalidArg,
            format!("{name} pointer is null with non-zero count {count}"),
        ));
    }
    let byte_len = count.checked_mul(std::mem::size_of::<T>()).ok_or_else(|| {
        (
            BlvmStatus::BlvmInvalidArg,
            format!("{name} count {count} overflows byte size"),
        )
    })?;
    if byte_len > isize::MAX as usize {
        return Err((
            BlvmStatus::BlvmInvalidArg,
            format!("{name} byte size {byte_len} exceeds isize::MAX"),
        ));
    }
    Ok(unsafe { slice::from_raw_parts(ptr, count) })
}

/// Validate a non-null output pointer and write `value` into it.
///
/// # Safety
/// If `out` is non-null, it must be properly aligned and valid for writes of `T`.
pub unsafe fn write_out<T>(out: *mut T, value: T, name: &str) -> Result<(), (BlvmStatus, String)> {
    if out.is_null() {
        return Err((
            BlvmStatus::BlvmInvalidArg,
            format!("output pointer {name} is null"),
        ));
    }
    unsafe {
        std::ptr::write(out, value);
    }
    Ok(())
}

/// Return the packed ABI version `(major << 16) | (minor << 8) | patch`.
#[unsafe(no_mangle)]
pub extern "C" fn blvm_abi_version() -> u32 {
    BLVM_ABI_VERSION_PACKED
}

/// Release a `BlvmBuffer` allocated by `blvm-ffi`.
///
/// # Safety
/// `buf` must not be freed more than once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_buffer_free(buf: BlvmBuffer) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        buf.free();
    }));
}

/// Return the byte length (excluding trailing NUL) of the last error message on
/// the calling thread. Returns `0` if the last call succeeded.
#[unsafe(no_mangle)]
pub extern "C" fn blvm_last_error_len() -> usize {
    LAST_ERROR.with(|slot| slot.borrow().len())
}

/// Copy the current thread's last error message into `out_buf` as a NUL-terminated UTF-8 string.
///
/// # Safety
/// If `out_buf` is non-null, it must be valid for writes of `out_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_last_error_copy(out_buf: *mut u8, out_cap: usize) -> usize {
    if out_buf.is_null() || out_cap == 0 {
        return 0;
    }
    LAST_ERROR.with(|slot| {
        let msg = slot.borrow();
        let bytes = msg.as_bytes();
        let copy_len = bytes.len().min(out_cap - 1);
        unsafe {
            if copy_len > 0 {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, copy_len);
            }
            *out_buf.add(copy_len) = 0;
        }
        copy_len
    })
}

/// Allocate a zero-initialized `BlvmBuffer` of `len` bytes using Rust's allocator.
#[unsafe(no_mangle)]
pub extern "C" fn blvm_buffer_alloc(len: usize) -> BlvmBuffer {
    if len == 0 || len > isize::MAX as usize {
        return BlvmBuffer::empty();
    }
    match catch_unwind(|| BlvmBuffer::from_vec(vec![0u8; len])) {
        Ok(buf) => buf,
        Err(_) => BlvmBuffer::empty(),
    }
}

/// Diagnostic helper used by `blvm-ffi` tests to verify `catch_unwind` blocks
/// panics without unwinding across the C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn blvm_abi_selftest_panic() -> i32 {
    ffi_guard(|| -> Result<i32, (BlvmStatus, String)> {
        panic!("intentional selftest panic");
    })
}
