//! Binary serialization contract for `blvm-ffi` (`codec.rs`).

use std::collections::HashSet;
use std::sync::Arc;

use blvm_consensus::reorganization::{BlockUndoLog, UndoEntry};
use blvm_consensus::serialization::varint::{decode_varint, encode_varint};
use blvm_consensus::types::{OutPoint, UTXO, UtxoSet};

use crate::abi_core::{BlvmBuffer, BlvmStatus};

pub const BLVM_OUTPOINT_ENCODED_LEN: usize = 36;
pub const BLVM_UNDO_CODEC_VERSION: u8 = 0x01;
pub const BLVM_UNDO_FLAG_HAS_PREV: u8 = 0x01;
pub const BLVM_UNDO_FLAG_HAS_NEW: u8 = 0x02;
pub const BLVM_DELTA_CODEC_VERSION: u8 = 0x01;
pub const BLVM_DELTA_ACTION_REMOVE: u8 = 0x00;
pub const BLVM_DELTA_ACTION_RESTORE: u8 = 0x01;

const MAX_COIN_SCRIPT_LEN: usize = 4_000_000;

/// C-ABI batch UTXO lookup callback.
///
/// Return `BLVM_OK` (`0`) on success, `BLVM_DB_READ_FAILED` (`-8`) on storage
/// read failure, or another negative `BlvmStatus` on error.
pub type BlvmUtxoLookupBatchFn = Option<
    unsafe extern "C" fn(
        ctx: *mut core::ffi::c_void,
        outpoints_ptr: *const u8,
        outpoint_count: u32,
        out_coins_buf: *mut BlvmBuffer,
    ) -> i32,
>;

#[inline]
pub fn encode_outpoint(outpoint: &OutPoint, dst: &mut Vec<u8>) {
    dst.extend_from_slice(&outpoint.hash);
    dst.extend_from_slice(&outpoint.index.to_le_bytes());
}

pub fn encode_coin(utxo: &UTXO, dst: &mut Vec<u8>) -> Result<(), (BlvmStatus, String)> {
    let height_u32 = u32::try_from(utxo.height).map_err(|_| {
        (
            BlvmStatus::BlvmMalformedInput,
            format!("UTXO height {} exceeds u32 max for codec", utxo.height),
        )
    })?;
    if height_u32 > (u32::MAX >> 1) {
        return Err((
            BlvmStatus::BlvmMalformedInput,
            format!("UTXO height {height_u32} exceeds 31-bit packed field"),
        ));
    }
    let packed = (height_u32 << 1) | u32::from(utxo.is_coinbase);
    dst.extend_from_slice(&packed.to_le_bytes());
    dst.extend_from_slice(&utxo.value.to_le_bytes());
    let script_len_varint = encode_varint(utxo.script_pubkey.len() as u64);
    dst.extend_from_slice(&script_len_varint);
    dst.extend_from_slice(utxo.script_pubkey.as_ref());
    Ok(())
}

pub fn decode_coin(data: &[u8], cursor: &mut usize) -> Result<UTXO, (BlvmStatus, String)> {
    let rem = data.get(*cursor..).ok_or_else(|| {
        (
            BlvmStatus::BlvmCallbackFailed,
            "UTXO codec cursor out of bounds".to_string(),
        )
    })?;
    if rem.len() < 12 {
        return Err((
            BlvmStatus::BlvmCallbackFailed,
            format!("truncated Coin header: {} bytes remaining", rem.len()),
        ));
    }
    let packed = u32::from_le_bytes([rem[0], rem[1], rem[2], rem[3]]);
    let value = i64::from_le_bytes([
        rem[4], rem[5], rem[6], rem[7], rem[8], rem[9], rem[10], rem[11],
    ]);
    *cursor += 12;

    let rem_script = data.get(*cursor..).ok_or_else(|| {
        (
            BlvmStatus::BlvmCallbackFailed,
            "truncated Coin before script_len varint".to_string(),
        )
    })?;
    let (script_len_u64, varint_len) = decode_varint(rem_script).map_err(|e| {
        (
            BlvmStatus::BlvmCallbackFailed,
            format!("invalid Coin script_len varint: {e}"),
        )
    })?;
    *cursor += varint_len;

    let script_len = usize::try_from(script_len_u64).map_err(|_| {
        (
            BlvmStatus::BlvmCallbackFailed,
            "Coin script_len overflows usize".to_string(),
        )
    })?;
    if script_len > MAX_COIN_SCRIPT_LEN {
        return Err((
            BlvmStatus::BlvmCallbackFailed,
            format!("Coin script_len {script_len} exceeds limit {MAX_COIN_SCRIPT_LEN}"),
        ));
    }
    let end = cursor.checked_add(script_len).ok_or_else(|| {
        (
            BlvmStatus::BlvmCallbackFailed,
            "Coin script_len addition overflow".to_string(),
        )
    })?;
    let script_bytes = data.get(*cursor..end).ok_or_else(|| {
        (
            BlvmStatus::BlvmCallbackFailed,
            format!("truncated Coin script_pubkey: need {script_len} bytes"),
        )
    })?;
    *cursor = end;

    Ok(UTXO {
        value,
        script_pubkey: script_bytes.to_vec().into(),
        height: u64::from(packed >> 1),
        is_coinbase: (packed & 1) != 0,
    })
}

/// Invoke the caller's batch UTXO lookup callback for `outpoints` and build a `UtxoSet`.
/// Preserves `BLVM_DB_READ_FAILED` (`-8`) when returned by the callback so storage
/// errors are never confused with consensus rejections.
///
/// # Safety
/// `lookup_cb` (when `Some`) and `lookup_ctx` must be valid for the duration of this call.
pub unsafe fn fetch_utxos_via_callback(
    outpoints: &[OutPoint],
    lookup_ctx: *mut core::ffi::c_void,
    lookup_cb: BlvmUtxoLookupBatchFn,
) -> Result<UtxoSet, (BlvmStatus, String)> {
    let mut utxo_set = UtxoSet::default();
    if outpoints.is_empty() {
        return Ok(utxo_set);
    }

    let mut seen = HashSet::with_capacity(outpoints.len());
    let mut unique = Vec::with_capacity(outpoints.len());
    for op in outpoints {
        if seen.insert(*op) {
            unique.push(*op);
        }
    }

    let count = u32::try_from(unique.len()).map_err(|_| {
        (
            BlvmStatus::BlvmInvalidArg,
            format!("unique outpoint count {} exceeds u32 max", unique.len()),
        )
    })?;

    let cb = lookup_cb.ok_or_else(|| {
        (
            BlvmStatus::BlvmInvalidArg,
            "utxo_lookup_batch_cb is null while outpoints require UTXO lookup".to_string(),
        )
    })?;

    let mut req = Vec::with_capacity(unique.len() * BLVM_OUTPOINT_ENCODED_LEN);
    for op in &unique {
        encode_outpoint(op, &mut req);
    }

    let mut resp_buf = BlvmBuffer::empty();
    let rc = unsafe { cb(lookup_ctx, req.as_ptr(), count, &mut resp_buf) };
    struct Guard(BlvmBuffer);
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe { self.0.free() };
        }
    }
    let _guard = Guard(resp_buf);

    if rc != BlvmStatus::BlvmOk as i32 {
        let status = if rc == BlvmStatus::BlvmDbReadFailed as i32 {
            BlvmStatus::BlvmDbReadFailed
        } else {
            BlvmStatus::BlvmCallbackFailed
        };
        return Err((
            status,
            format!("utxo_lookup_batch_cb returned error code {rc}"),
        ));
    }

    if resp_buf.len == 0 {
        return Err((
            BlvmStatus::BlvmCallbackFailed,
            "utxo_lookup_batch_cb returned empty buffer".to_string(),
        ));
    }
    if resp_buf.ptr.is_null() || resp_buf.len > isize::MAX as usize {
        return Err((
            BlvmStatus::BlvmCallbackFailed,
            "utxo_lookup_batch_cb returned invalid buffer pointer/length".to_string(),
        ));
    }

    let data = unsafe { std::slice::from_raw_parts(resp_buf.ptr, resp_buf.len) };
    decode_batch_utxo_response(&unique, data, &mut utxo_set)?;
    Ok(utxo_set)
}

pub fn decode_batch_utxo_response(
    requested: &[OutPoint],
    data: &[u8],
    out: &mut UtxoSet,
) -> Result<(), (BlvmStatus, String)> {
    if data.len() < 4 {
        return Err((
            BlvmStatus::BlvmCallbackFailed,
            format!("batch UTXO response too short: {} bytes", data.len()),
        ));
    }
    let resp_count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if resp_count != requested.len() {
        return Err((
            BlvmStatus::BlvmCallbackFailed,
            format!(
                "batch UTXO response count mismatch: got {resp_count}, expected {}",
                requested.len()
            ),
        ));
    }

    let mut cursor = 4usize;
    for op in requested {
        let found = *data.get(cursor).ok_or_else(|| {
            (
                BlvmStatus::BlvmCallbackFailed,
                "truncated batch UTXO response before found flag".to_string(),
            )
        })?;
        cursor += 1;
        match found {
            0 => {}
            1 => {
                let coin = decode_coin(data, &mut cursor)?;
                out.insert(*op, Arc::new(coin));
            }
            other => {
                return Err((
                    BlvmStatus::BlvmCallbackFailed,
                    format!("invalid found flag {other} in batch UTXO response (expected 0 or 1)"),
                ));
            }
        }
    }

    if cursor != data.len() {
        return Err((
            BlvmStatus::BlvmCallbackFailed,
            format!(
                "batch UTXO response has {} trailing bytes",
                data.len() - cursor
            ),
        ));
    }
    Ok(())
}

pub fn encode_undo_log(undo: &BlockUndoLog) -> Result<Vec<u8>, (BlvmStatus, String)> {
    let count = u32::try_from(undo.entries.len()).map_err(|_| {
        (
            BlvmStatus::BlvmMalformedInput,
            format!("undo entry count {} exceeds u32 max", undo.entries.len()),
        )
    })?;
    let mut out = Vec::with_capacity(5 + undo.entries.len() * 64);
    out.push(BLVM_UNDO_CODEC_VERSION);
    out.extend_from_slice(&count.to_le_bytes());

    for entry in &undo.entries {
        encode_outpoint(&entry.outpoint, &mut out);
        let mut flags = 0u8;
        if entry.previous_utxo.is_some() {
            flags |= BLVM_UNDO_FLAG_HAS_PREV;
        }
        if entry.new_utxo.is_some() {
            flags |= BLVM_UNDO_FLAG_HAS_NEW;
        }
        out.push(flags);
        if let Some(prev) = &entry.previous_utxo {
            encode_coin(prev.as_ref(), &mut out)?;
        }
        if let Some(new_u) = &entry.new_utxo {
            encode_coin(new_u.as_ref(), &mut out)?;
        }
    }
    Ok(out)
}

pub fn decode_outpoint(data: &[u8], cursor: &mut usize) -> Result<OutPoint, (BlvmStatus, String)> {
    let end = cursor
        .checked_add(BLVM_OUTPOINT_ENCODED_LEN)
        .ok_or_else(|| {
            (
                BlvmStatus::BlvmMalformedInput,
                "outpoint cursor overflow".to_string(),
            )
        })?;
    let bytes = data.get(*cursor..end).ok_or_else(|| {
        (
            BlvmStatus::BlvmMalformedInput,
            "truncated outpoint bytes".to_string(),
        )
    })?;
    let mut hash = [0u8; 32];
    hash.copy_from_slice(&bytes[..32]);
    let index = u32::from_le_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]);
    *cursor = end;
    Ok(OutPoint { hash, index })
}

pub fn decode_undo_log(data: &[u8]) -> Result<BlockUndoLog, (BlvmStatus, String)> {
    if data.len() < 5 {
        return Err((
            BlvmStatus::BlvmMalformedInput,
            format!("undo log too short: {} bytes (minimum 5)", data.len()),
        ));
    }
    if data[0] != BLVM_UNDO_CODEC_VERSION {
        return Err((
            BlvmStatus::BlvmMalformedInput,
            format!(
                "unsupported undo codec version 0x{:02x} (expected 0x{:02x})",
                data[0], BLVM_UNDO_CODEC_VERSION
            ),
        ));
    }
    let count = u32::from_le_bytes([data[1], data[2], data[3], data[4]]) as usize;
    let mut cursor = 5usize;
    let mut entries = Vec::with_capacity(count.min(4096));

    for _ in 0..count {
        let outpoint = decode_outpoint(data, &mut cursor)?;
        let flags = *data.get(cursor).ok_or_else(|| {
            (
                BlvmStatus::BlvmMalformedInput,
                "truncated undo entry before flags byte".to_string(),
            )
        })?;
        cursor += 1;
        let known_flags = BLVM_UNDO_FLAG_HAS_PREV | BLVM_UNDO_FLAG_HAS_NEW;
        if (flags & !known_flags) != 0 {
            return Err((
                BlvmStatus::BlvmMalformedInput,
                format!("unknown undo entry flags 0x{flags:02x}"),
            ));
        }
        let previous_utxo = if (flags & BLVM_UNDO_FLAG_HAS_PREV) != 0 {
            let coin = decode_coin(data, &mut cursor)
                .map_err(|(_, msg)| (BlvmStatus::BlvmMalformedInput, msg))?;
            Some(Arc::new(coin))
        } else {
            None
        };
        let new_utxo = if (flags & BLVM_UNDO_FLAG_HAS_NEW) != 0 {
            let coin = decode_coin(data, &mut cursor)
                .map_err(|(_, msg)| (BlvmStatus::BlvmMalformedInput, msg))?;
            Some(Arc::new(coin))
        } else {
            None
        };
        entries.push(UndoEntry {
            outpoint,
            previous_utxo,
            new_utxo,
        });
    }

    if cursor != data.len() {
        return Err((
            BlvmStatus::BlvmMalformedInput,
            format!("undo log has {} trailing bytes", data.len() - cursor),
        ));
    }

    Ok(BlockUndoLog { entries })
}

/// Encode the UTXO delta resulting from `disconnect_block` into a versioned
/// byte buffer for the caller's database.
///
/// Format:
///   - `version: u8` (`BLVM_DELTA_CODEC_VERSION = 0x01`)
///   - `count: u32 LE`
///   - `count` records of:
///     - `outpoint: 36 bytes` (`hash32 || index u32 LE`)
///     - `action: u8` (`0x00 = remove`, `0x01 = restore`)
///     - if `action == 0x01`: `Coin` (same encoding as batch UTXO / undo codec)
pub fn encode_utxo_delta(
    ordered_ops: &[OutPoint],
    updated_utxos: &UtxoSet,
) -> Result<Vec<u8>, (BlvmStatus, String)> {
    let count = u32::try_from(ordered_ops.len()).map_err(|_| {
        (
            BlvmStatus::BlvmMalformedInput,
            format!("delta entry count {} exceeds u32 max", ordered_ops.len()),
        )
    })?;
    let mut out = Vec::with_capacity(5 + ordered_ops.len() * 64);
    out.push(BLVM_DELTA_CODEC_VERSION);
    out.extend_from_slice(&count.to_le_bytes());

    for op in ordered_ops {
        encode_outpoint(op, &mut out);
        if let Some(coin) = updated_utxos.get(op) {
            out.push(BLVM_DELTA_ACTION_RESTORE);
            encode_coin(coin.as_ref(), &mut out)?;
        } else {
            out.push(BLVM_DELTA_ACTION_REMOVE);
        }
    }
    Ok(out)
}
