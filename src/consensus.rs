//! C-ABI wrappers around `BTCDecoded/blvm-consensus` (`consensus.rs`).
//!
//! Hardened per `BTCDecoded` review:
//!   - `blvm_connect_block` / `blvm_connect_block_with_utxos` require full
//!     `BlockValidationContext` (`mtp_unix`, `network_time_unix`, `difficulty_ancestor`,
//!     and `expected_prev_hash32`) for `height > 0`, returning `BLVM_INVALID_ARG` if missing.
//!   - BIP30 duplicate-txid protection: `blvm_collect_block_outpoints` and
//!     `blvm_connect_block*` look up BOTH spent input `OutPoint`s AND newly
//!     created output `OutPoint`s.
//!   - Exposes `blvm_next_required_bits` and `blvm_median_time_past` for header sync.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use blvm_consensus::bip113::get_median_time_past;
use blvm_consensus::block::{
    BlockValidationContext, DifficultyAncestor, SequencePrevMtp, StrictConnectInputs,
    compute_block_tx_ids, connect_block, connect_block_ibd_with_undo,
};
use blvm_consensus::economic::get_block_subsidy;
use blvm_consensus::error::ConsensusError;
use blvm_consensus::mempool::{
    Mempool, MempoolResult, accept_to_memory_pool, is_final_tx, is_standard_tx,
    relative_lock_unsatisfied,
};
use blvm_consensus::mining::calculate_merkle_root_from_tx_ids;
use blvm_consensus::pow::{U256, check_proof_of_work, get_block_proof, next_required_bits};
use blvm_consensus::reorganization::disconnect_block;
use blvm_consensus::serialization::block::{
    deserialize_block_header, deserialize_block_with_witnesses,
};
use blvm_consensus::serialization::transaction::deserialize_transaction_with_witness;
use blvm_consensus::transaction::{check_transaction, check_tx_inputs_with_utxos, is_coinbase};
use blvm_consensus::types::{Block, Hash, Network, OutPoint, TimeContext, ValidationResult};

use crate::abi_core::{
    BlvmBuffer, BlvmStatus, borrowed_slice, borrowed_typed_slice, ffi_guard, write_out,
};
use crate::codec::{
    BlvmUtxoLookupBatchFn, decode_batch_utxo_response, decode_undo_log, encode_outpoint,
    encode_undo_log, encode_utxo_delta, fetch_utxos_via_callback,
};
use crate::protocol::network_id_to_consensus;

pub const BLVM_VERIFY_FLAG_STANDARD: u32 = 1 << 0;
pub const BLVM_VERIFY_FLAG_FULL_SCRIPTS: u32 = 1 << 1;

/// Ancestor compact target `bits` and `timestamp` at a given `height`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct BlvmHeightBitsTime {
    pub height: u64,
    pub bits: u32,
    pub _pad: u32,
    pub timestamp: u64,
}

/// Precomputed Median-Time-Past (`mtp_unix`) for a block `height` (used for BIP68).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct BlvmHeightMtp {
    pub height: u64,
    pub mtp_unix: u64,
}

fn collect_block_unique_outpoints(block: &Block) -> Vec<OutPoint> {
    let tx_ids = compute_block_tx_ids(block);
    let mut seen = HashSet::new();
    let mut unique = Vec::new();

    // 1. All spent input outpoints (non-coinbase)
    for tx in &block.transactions {
        if !is_coinbase(tx) {
            for inp in &tx.inputs {
                if seen.insert(inp.prevout) {
                    unique.push(inp.prevout);
                }
            }
        }
    }

    // 2. All newly created output outpoints (BIP30 duplicate-txid protection)
    for (tx, txid) in block.transactions.iter().zip(tx_ids.iter()) {
        for vout in 0..tx.outputs.len() {
            let op = OutPoint {
                hash: *txid,
                index: vout as u32,
            };
            if seen.insert(op) {
                unique.push(op);
            }
        }
    }

    unique
}

fn map_consensus_err(label: &str, e: ConsensusError) -> (BlvmStatus, String) {
    match e {
        ConsensusError::ContextUnavailable(msg) => {
            (BlvmStatus::BlvmCallbackFailed, format!("{label}: {msg}"))
        }
        other => (
            BlvmStatus::BlvmConsensusInvalid,
            format!("{label}: {other}"),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_validated_block_context(
    network: Network,
    block: &Block,
    height: u64,
    expected_prev_hash32: *const u8,
    mtp_unix: u64,
    network_time_unix: u64,
    ancestors: &[BlvmHeightBitsTime],
    prev_mtps: &[BlvmHeightMtp],
) -> Result<BlockValidationContext, (BlvmStatus, String)> {
    if height > 0 {
        let prev_slice =
            unsafe { borrowed_slice(expected_prev_hash32, 32, "expected_prev_hash32")? };
        if expected_prev_hash32.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "expected_prev_hash32 is required for height > 0".to_string(),
            ));
        }
        if block.header.prev_block_hash.as_slice() != prev_slice {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                "block prev_block_hash does not match expected_prev_hash32".to_string(),
            ));
        }
    }

    let mut anc_map: HashMap<u64, (u64, u64)> = HashMap::with_capacity(ancestors.len());
    for a in ancestors {
        anc_map.insert(a.height, (u64::from(a.bits), a.timestamp));
    }
    let anc_fn: DifficultyAncestor = Arc::new(move |h: u64| anc_map.get(&h).copied());

    let mut mtp_map: HashMap<u64, u64> = HashMap::with_capacity(prev_mtps.len());
    for m in prev_mtps {
        mtp_map.insert(m.height, m.mtp_unix);
    }
    let mtp_fn: SequencePrevMtp = Arc::new(move |h: u64| mtp_map.get(&h).copied());

    let inputs = StrictConnectInputs {
        height,
        network,
        network_time: network_time_unix,
        median_time_past: mtp_unix,
        difficulty_ancestor: anc_fn,
        sequence_prev_mtp: mtp_fn,
        bip34_hash_matches: false,
        signet_challenge: None,
        bip54_activation_override: None,
        bip54_boundary: None,
    };

    BlockValidationContext::strict(inputs).map_err(|e| match e {
        ConsensusError::ContextUnavailable(msg) => (
            BlvmStatus::BlvmCallbackFailed,
            format!("strict context unavailable: {msg}"),
        ),
        other => (
            BlvmStatus::BlvmInvalidArg,
            format!("invalid strict context: {other}"),
        ),
    })
}

/// # Safety
/// `header_ptr` must be valid for reads of `header_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_check_proof_of_work(header_ptr: *const u8, header_len: usize) -> i32 {
    ffi_guard(|| {
        let bytes = unsafe { borrowed_slice(header_ptr, header_len, "header")? };
        if bytes.len() != 80 {
            return Err((
                BlvmStatus::BlvmMalformedInput,
                format!("block header must be 80 bytes, got {}", bytes.len()),
            ));
        }
        let header = deserialize_block_header(bytes).map_err(|e| {
            (
                BlvmStatus::BlvmMalformedInput,
                format!("failed to deserialize block header: {e}"),
            )
        })?;
        match check_proof_of_work(&header) {
            Ok(true) => Ok(BlvmStatus::BlvmOk as i32),
            Ok(false) => Err((
                BlvmStatus::BlvmConsensusInvalid,
                "block header proof-of-work does not meet target".to_string(),
            )),
            Err(e) => Err((
                BlvmStatus::BlvmConsensusInvalid,
                format!("invalid proof-of-work target: {e}"),
            )),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn blvm_get_block_subsidy(height: u64) -> u64 {
    let s = get_block_subsidy(height);
    if s <= 0 { 0 } else { s as u64 }
}

/// # Safety
/// `tx_hashes_ptr` must be valid for `tx_count * 32` bytes; `out_hash32` for 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_merkle_root(
    tx_hashes_ptr: *const u8,
    tx_count: usize,
    out_hash32: *mut u8,
) -> i32 {
    ffi_guard(|| {
        if out_hash32.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_hash32 is null".to_string(),
            ));
        }
        let total_bytes = tx_count.checked_mul(32).ok_or_else(|| {
            (
                BlvmStatus::BlvmInvalidArg,
                "tx_count * 32 overflows usize".to_string(),
            )
        })?;
        let raw = unsafe { borrowed_slice(tx_hashes_ptr, total_bytes, "tx_hashes")? };
        if raw.is_empty() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "cannot compute merkle root of empty tx list".to_string(),
            ));
        }
        let mut ids = Vec::with_capacity(tx_count);
        for chunk in raw.chunks_exact(32) {
            let mut h = [0u8; 32];
            h.copy_from_slice(chunk);
            ids.push(h);
        }
        let root: Hash = calculate_merkle_root_from_tx_ids(&ids).map_err(|e| {
            (
                BlvmStatus::BlvmConsensusInvalid,
                format!("merkle root calculation failed: {e}"),
            )
        })?;
        unsafe {
            std::ptr::copy_nonoverlapping(root.as_ptr(), out_hash32, 32);
        }
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// # Safety
/// `tx_ptr` must be valid for reads of `tx_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_check_transaction(tx_ptr: *const u8, tx_len: usize) -> i32 {
    ffi_guard(|| {
        let raw = unsafe { borrowed_slice(tx_ptr, tx_len, "tx")? };
        let (tx, _witnesses, consumed) =
            deserialize_transaction_with_witness(raw).map_err(|e| {
                (
                    BlvmStatus::BlvmMalformedInput,
                    format!("failed to deserialize transaction: {e}"),
                )
            })?;
        if consumed != raw.len() {
            return Err((
                BlvmStatus::BlvmMalformedInput,
                format!(
                    "transaction has {} trailing bytes after byte {consumed}",
                    raw.len() - consumed
                ),
            ));
        }
        match check_transaction(&tx) {
            Ok(ValidationResult::Valid) => Ok(BlvmStatus::BlvmOk as i32),
            Ok(ValidationResult::Invalid(reason)) => {
                Err((BlvmStatus::BlvmConsensusInvalid, reason))
            }
            Err(e) => Err((
                BlvmStatus::BlvmConsensusInvalid,
                format!("transaction check error: {e}"),
            )),
        }
    })
}

/// Compute the required compact target `bits` for `height` given `block_timestamp`
/// and ancestor `(height, bits, timestamp)` records.
///
/// # Safety
/// `ancestors_ptr` must be valid for `ancestor_count` items; `out_bits` must be non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_next_required_bits(
    network_id: u32,
    height: u64,
    block_timestamp: u64,
    ancestors_ptr: *const BlvmHeightBitsTime,
    ancestor_count: usize,
    out_bits: *mut u32,
) -> i32 {
    ffi_guard(|| {
        if out_bits.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_bits is null".to_string(),
            ));
        }
        let network = network_id_to_consensus(network_id)?;
        let ancestors =
            unsafe { borrowed_typed_slice(ancestors_ptr, ancestor_count, "ancestors")? };
        if height > 0 && ancestors.is_empty() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "ancestors must be non-empty for height > 0".to_string(),
            ));
        }
        let mut map: HashMap<u64, (u64, u64)> = HashMap::with_capacity(ancestors.len());
        for a in ancestors {
            map.insert(a.height, (u64::from(a.bits), a.timestamp));
        }
        let bits_opt =
            next_required_bits(network, height, block_timestamp, &|h| map.get(&h).copied())
                .map_err(|e| {
                    (
                        BlvmStatus::BlvmConsensusInvalid,
                        format!("next_required_bits failed: {e}"),
                    )
                })?;
        let bits = bits_opt.ok_or_else(|| {
            (
                BlvmStatus::BlvmInvalidArg,
                format!("missing required ancestor data for height {height}"),
            )
        })?;
        let bits_u32 = u32::try_from(bits).map_err(|_| {
            (
                BlvmStatus::BlvmConsensusInvalid,
                format!("next_required_bits {bits} exceeds u32"),
            )
        })?;
        unsafe { write_out(out_bits, bits_u32, "out_bits")? };
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// Compute BIP113 Median-Time-Past (MTP) from `header_count` packed 80-byte
/// block headers (ordered oldest-to-newest; up to the last 11 are used).
///
/// # Safety
/// `headers_ptr` must be valid for `header_count * 80` bytes; `out_mtp_unix` must be non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_median_time_past(
    headers_ptr: *const u8,
    header_count: usize,
    out_mtp_unix: *mut u64,
) -> i32 {
    ffi_guard(|| {
        if out_mtp_unix.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_mtp_unix is null".to_string(),
            ));
        }
        let total_bytes = header_count.checked_mul(80).ok_or_else(|| {
            (
                BlvmStatus::BlvmInvalidArg,
                "header_count * 80 overflows usize".to_string(),
            )
        })?;
        let raw = unsafe { borrowed_slice(headers_ptr, total_bytes, "headers")? };
        if raw.is_empty() {
            unsafe { write_out(out_mtp_unix, 0u64, "out_mtp_unix")? };
            return Ok(BlvmStatus::BlvmOk as i32);
        }
        let mut headers = Vec::with_capacity(header_count);
        for chunk in raw.chunks_exact(80) {
            let h = deserialize_block_header(chunk).map_err(|e| {
                (
                    BlvmStatus::BlvmMalformedInput,
                    format!("failed to deserialize header in MTP list: {e}"),
                )
            })?;
            headers.push(h);
        }
        let mtp = get_median_time_past(&headers);
        unsafe { write_out(out_mtp_unix, mtp, "out_mtp_unix")? };
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// # Safety
/// `tx_ptr` must be valid for reads of `tx_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_verify_tx_inputs(
    network_id: u32,
    tx_ptr: *const u8,
    tx_len: usize,
    lookup_ctx: *mut core::ffi::c_void,
    lookup_cb: BlvmUtxoLookupBatchFn,
    tip_height: u64,
    mtp_unix: u64,
    network_time_unix: u64,
    flags: u32,
    out_fee_sats: *mut u64,
) -> i32 {
    ffi_guard(|| {
        let network: Network = network_id_to_consensus(network_id)?;
        let raw = unsafe { borrowed_slice(tx_ptr, tx_len, "tx")? };
        let (tx, witnesses, consumed) = deserialize_transaction_with_witness(raw).map_err(|e| {
            (
                BlvmStatus::BlvmMalformedInput,
                format!("failed to deserialize transaction: {e}"),
            )
        })?;
        if consumed != raw.len() {
            return Err((
                BlvmStatus::BlvmMalformedInput,
                format!("transaction has {} trailing bytes", raw.len() - consumed),
            ));
        }

        match check_transaction(&tx) {
            Ok(ValidationResult::Valid) => {}
            Ok(ValidationResult::Invalid(reason)) => {
                return Err((BlvmStatus::BlvmConsensusInvalid, reason));
            }
            Err(e) => {
                return Err((
                    BlvmStatus::BlvmConsensusInvalid,
                    format!("transaction check error: {e}"),
                ));
            }
        }
        if is_coinbase(&tx) {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                "coinbase transactions are not valid for mempool input verification".to_string(),
            ));
        }
        if (flags & BLVM_VERIFY_FLAG_STANDARD) != 0 {
            match is_standard_tx(&tx) {
                Ok(true) => {}
                Ok(false) => {
                    return Err((
                        BlvmStatus::BlvmPolicyRejected,
                        "transaction failed standardness policy".to_string(),
                    ));
                }
                Err(e) => {
                    return Err((
                        BlvmStatus::BlvmPolicyRejected,
                        format!("standardness check error: {e}"),
                    ));
                }
            }
        }

        let outpoints: Vec<OutPoint> = tx.inputs.iter().map(|inp| inp.prevout).collect();
        let utxo_set = unsafe { fetch_utxos_via_callback(&outpoints, lookup_ctx, lookup_cb)? };
        for op in &outpoints {
            if !utxo_set.contains_key(op) {
                return Err((
                    BlvmStatus::BlvmMissingUtxo,
                    format!("missing UTXO for input {:?}:{}", op.hash, op.index),
                ));
            }
        }

        let lock_time_ref = if mtp_unix > 0 {
            mtp_unix
        } else {
            network_time_unix
        };
        if !is_final_tx(&tx, tip_height, lock_time_ref) {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                "transaction is not final at tip_height/mtp_unix".to_string(),
            ));
        }
        let (input_res, fee) = check_tx_inputs_with_utxos(&tx, &utxo_set, tip_height, None)
            .map_err(|e| {
                (
                    BlvmStatus::BlvmConsensusInvalid,
                    format!("check_tx_inputs failed: {e}"),
                )
            })?;
        if let ValidationResult::Invalid(reason) = input_res {
            return Err((BlvmStatus::BlvmConsensusInvalid, reason));
        }
        if fee < 0 {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                format!("negative transaction fee: {fee}"),
            ));
        }
        let rel_unsat =
            relative_lock_unsatisfied(&tx, &utxo_set, tip_height, lock_time_ref, None, network)
                .map_err(|e| {
                    (
                        BlvmStatus::BlvmConsensusInvalid,
                        format!("relative locktime check failed: {e}"),
                    )
                })?;
        if rel_unsat {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                "BIP68/112 relative locktime unsatisfied".to_string(),
            ));
        }
        if (flags & BLVM_VERIFY_FLAG_FULL_SCRIPTS) != 0 {
            let mempool = Mempool::new();
            let time_ctx = if mtp_unix > 0 || network_time_unix > 0 {
                Some(TimeContext {
                    network_time: network_time_unix,
                    median_time_past: mtp_unix,
                })
            } else {
                None
            };
            let wit_opt = if witnesses.is_empty() {
                None
            } else {
                Some(witnesses.as_slice())
            };
            match accept_to_memory_pool(
                &tx, wit_opt, &utxo_set, &mempool, tip_height, time_ctx, network, None,
            ) {
                Ok(MempoolResult::Accepted) => {}
                Ok(MempoolResult::Rejected(reason)) => {
                    return Err((BlvmStatus::BlvmPolicyRejected, reason));
                }
                Err(e) => {
                    return Err((
                        BlvmStatus::BlvmConsensusInvalid,
                        format!("accept_to_memory_pool error: {e}"),
                    ));
                }
            }
        }
        if !out_fee_sats.is_null() {
            unsafe { write_out(out_fee_sats, fee as u64, "out_fee_sats")? };
        }
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// Validate and connect a full serialized Bitcoin block with full
/// `BlockValidationContext` enforcement and BIP30 duplicate-txid lookups.
///
/// # Safety
/// Pointer parameters must be valid for reads/writes of their documented sizes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_connect_block(
    network_id: u32,
    block_ptr: *const u8,
    block_len: usize,
    expected_prev_hash32: *const u8,
    lookup_ctx: *mut core::ffi::c_void,
    lookup_cb: BlvmUtxoLookupBatchFn,
    height: u64,
    mtp_unix: u64,
    network_time_unix: u64,
    ancestors_ptr: *const BlvmHeightBitsTime,
    ancestor_count: usize,
    prev_mtps_ptr: *const BlvmHeightMtp,
    prev_mtp_count: usize,
    skip_scripts: bool,
    out_undo_buf: *mut BlvmBuffer,
) -> i32 {
    ffi_guard(|| {
        if out_undo_buf.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_undo_buf is null".to_string(),
            ));
        }
        let network = network_id_to_consensus(network_id)?;
        let raw = unsafe { borrowed_slice(block_ptr, block_len, "block")? };
        let ancestors =
            unsafe { borrowed_typed_slice(ancestors_ptr, ancestor_count, "ancestors")? };
        let prev_mtps =
            unsafe { borrowed_typed_slice(prev_mtps_ptr, prev_mtp_count, "prev_mtps")? };

        let (block, witnesses) = deserialize_block_with_witnesses(raw).map_err(|e| {
            (
                BlvmStatus::BlvmMalformedInput,
                format!("failed to deserialize block: {e}"),
            )
        })?;
        let context = build_validated_block_context(
            network,
            &block,
            height,
            expected_prev_hash32,
            mtp_unix,
            network_time_unix,
            ancestors,
            prev_mtps,
        )?;

        let outpoints = collect_block_unique_outpoints(&block);
        let utxo_set = unsafe { fetch_utxos_via_callback(&outpoints, lookup_ctx, lookup_cb)? };

        let (result, undo_log) = if skip_scripts {
            let (res, _new_utxos, _txids, _delta, undo) = connect_block_ibd_with_undo(
                &block, &witnesses, utxo_set, height, &context, None, None, None, None, None, None,
                true, true,
            )
            .map_err(|e| map_consensus_err("connect_block_ibd_with_undo error", e))?;
            (res, undo)
        } else {
            let (res, _new_utxos, undo) =
                connect_block(&block, &witnesses, utxo_set, height, &context)
                    .map_err(|e| map_consensus_err("connect_block error", e))?;
            (res, undo)
        };
        if let ValidationResult::Invalid(reason) = result {
            return Err((BlvmStatus::BlvmConsensusInvalid, reason));
        }

        let undo_bytes = encode_undo_log(&undo_log)?;
        unsafe {
            write_out(
                out_undo_buf,
                BlvmBuffer::from_vec(undo_bytes),
                "out_undo_buf",
            )?
        };
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// # Safety
/// `out_work32_be` must be valid for writes of 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_calculate_chain_work(bits: u32, out_work32_be: *mut u8) -> i32 {
    ffi_guard(|| {
        if out_work32_be.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_work32_be is null".to_string(),
            ));
        }
        let work = get_block_proof(u64::from(bits)).map_err(|e| {
            (
                BlvmStatus::BlvmConsensusInvalid,
                format!("get_block_proof failed for bits 0x{bits:08x}: {e}"),
            )
        })?;
        let be = work.to_be_bytes();
        unsafe {
            std::ptr::copy_nonoverlapping(be.as_ptr(), out_work32_be, 32);
        }
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// # Safety
/// Both pointers must be valid for reads of 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_should_reorganize(
    tip_work32_be: *const u8,
    cand_work32_be: *const u8,
) -> i32 {
    ffi_guard(|| {
        let tip_slice = unsafe { borrowed_slice(tip_work32_be, 32, "tip_work32_be")? };
        let cand_slice = unsafe { borrowed_slice(cand_work32_be, 32, "cand_work32_be")? };
        let mut tip_arr = [0u8; 32];
        let mut cand_arr = [0u8; 32];
        tip_arr.copy_from_slice(tip_slice);
        cand_arr.copy_from_slice(cand_slice);
        let tip = U256::from_be_bytes(&tip_arr);
        let cand = U256::from_be_bytes(&cand_arr);
        Ok(i32::from(cand > tip))
    })
}

/// # Safety
/// `tx_ptr` must be valid for reads of `tx_len` bytes. `out_outpoints_buf` must be valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_collect_tx_outpoints(
    tx_ptr: *const u8,
    tx_len: usize,
    out_outpoints_buf: *mut BlvmBuffer,
) -> i32 {
    ffi_guard(|| {
        if out_outpoints_buf.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_outpoints_buf is null".to_string(),
            ));
        }
        let raw = unsafe { borrowed_slice(tx_ptr, tx_len, "tx")? };
        let (tx, _witnesses, consumed) =
            deserialize_transaction_with_witness(raw).map_err(|e| {
                (
                    BlvmStatus::BlvmMalformedInput,
                    format!("failed to deserialize transaction: {e}"),
                )
            })?;
        if consumed != raw.len() {
            return Err((
                BlvmStatus::BlvmMalformedInput,
                format!("transaction has {} trailing bytes", raw.len() - consumed),
            ));
        }
        let mut out = Vec::with_capacity(tx.inputs.len() * crate::codec::BLVM_OUTPOINT_ENCODED_LEN);
        if !is_coinbase(&tx) {
            let mut seen = HashSet::with_capacity(tx.inputs.len());
            for inp in &tx.inputs {
                if seen.insert(inp.prevout) {
                    encode_outpoint(&inp.prevout, &mut out);
                }
            }
        }
        unsafe {
            write_out(
                out_outpoints_buf,
                BlvmBuffer::from_vec(out),
                "out_outpoints_buf",
            )?
        };
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// Extract all unique 36-byte `OutPoint`s required to validate a block:
/// BOTH spent input `OutPoint`s AND newly created output `OutPoint`s (for BIP30).
///
/// # Safety
/// `block_ptr` must be valid for reads of `block_len` bytes. `out_outpoints_buf` must be valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_collect_block_outpoints(
    block_ptr: *const u8,
    block_len: usize,
    out_outpoints_buf: *mut BlvmBuffer,
) -> i32 {
    ffi_guard(|| {
        if out_outpoints_buf.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_outpoints_buf is null".to_string(),
            ));
        }
        let raw = unsafe { borrowed_slice(block_ptr, block_len, "block")? };
        let (block, _witnesses) = deserialize_block_with_witnesses(raw).map_err(|e| {
            (
                BlvmStatus::BlvmMalformedInput,
                format!("failed to deserialize block: {e}"),
            )
        })?;
        let unique = collect_block_unique_outpoints(&block);
        let mut out = Vec::with_capacity(unique.len() * crate::codec::BLVM_OUTPOINT_ENCODED_LEN);
        for op in &unique {
            encode_outpoint(op, &mut out);
        }
        unsafe {
            write_out(
                out_outpoints_buf,
                BlvmBuffer::from_vec(out),
                "out_outpoints_buf",
            )?
        };
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// Callback-free variant of `blvm_verify_tx_inputs`.
///
/// # Safety
/// `tx_ptr` and `utxos_ptr` must be valid for reads of their lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_verify_tx_inputs_with_utxos(
    network_id: u32,
    tx_ptr: *const u8,
    tx_len: usize,
    utxos_ptr: *const u8,
    utxos_len: usize,
    tip_height: u64,
    mtp_unix: u64,
    network_time_unix: u64,
    flags: u32,
    out_fee_sats: *mut u64,
) -> i32 {
    ffi_guard(|| {
        let network: Network = network_id_to_consensus(network_id)?;
        let raw = unsafe { borrowed_slice(tx_ptr, tx_len, "tx")? };
        let utxos_raw = unsafe { borrowed_slice(utxos_ptr, utxos_len, "utxos")? };
        let (tx, witnesses, consumed) = deserialize_transaction_with_witness(raw).map_err(|e| {
            (
                BlvmStatus::BlvmMalformedInput,
                format!("failed to deserialize transaction: {e}"),
            )
        })?;
        if consumed != raw.len() {
            return Err((
                BlvmStatus::BlvmMalformedInput,
                format!("transaction has {} trailing bytes", raw.len() - consumed),
            ));
        }
        match check_transaction(&tx) {
            Ok(ValidationResult::Valid) => {}
            Ok(ValidationResult::Invalid(reason)) => {
                return Err((BlvmStatus::BlvmConsensusInvalid, reason));
            }
            Err(e) => {
                return Err((
                    BlvmStatus::BlvmConsensusInvalid,
                    format!("transaction check error: {e}"),
                ));
            }
        }
        if is_coinbase(&tx) {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                "coinbase transactions are not valid for mempool input verification".to_string(),
            ));
        }
        if (flags & BLVM_VERIFY_FLAG_STANDARD) != 0 {
            match is_standard_tx(&tx) {
                Ok(true) => {}
                Ok(false) => {
                    return Err((
                        BlvmStatus::BlvmPolicyRejected,
                        "transaction failed standardness policy".to_string(),
                    ));
                }
                Err(e) => {
                    return Err((
                        BlvmStatus::BlvmPolicyRejected,
                        format!("standardness check error: {e}"),
                    ));
                }
            }
        }

        let mut unique = Vec::with_capacity(tx.inputs.len());
        let mut seen = HashSet::with_capacity(tx.inputs.len());
        for inp in &tx.inputs {
            if seen.insert(inp.prevout) {
                unique.push(inp.prevout);
            }
        }
        let mut utxo_set = blvm_consensus::types::UtxoSet::default();
        if !unique.is_empty() {
            decode_batch_utxo_response(&unique, utxos_raw, &mut utxo_set)?;
        }
        for op in &unique {
            if !utxo_set.contains_key(op) {
                return Err((
                    BlvmStatus::BlvmMissingUtxo,
                    format!("missing UTXO for input {:?}:{}", op.hash, op.index),
                ));
            }
        }

        let lock_time_ref = if mtp_unix > 0 {
            mtp_unix
        } else {
            network_time_unix
        };
        if !is_final_tx(&tx, tip_height, lock_time_ref) {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                "transaction is not final at tip_height/mtp_unix".to_string(),
            ));
        }
        let (input_res, fee) = check_tx_inputs_with_utxos(&tx, &utxo_set, tip_height, None)
            .map_err(|e| {
                (
                    BlvmStatus::BlvmConsensusInvalid,
                    format!("check_tx_inputs failed: {e}"),
                )
            })?;
        if let ValidationResult::Invalid(reason) = input_res {
            return Err((BlvmStatus::BlvmConsensusInvalid, reason));
        }
        if fee < 0 {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                format!("negative transaction fee: {fee}"),
            ));
        }
        let rel_unsat =
            relative_lock_unsatisfied(&tx, &utxo_set, tip_height, lock_time_ref, None, network)
                .map_err(|e| {
                    (
                        BlvmStatus::BlvmConsensusInvalid,
                        format!("relative locktime check failed: {e}"),
                    )
                })?;
        if rel_unsat {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                "BIP68/112 relative locktime unsatisfied".to_string(),
            ));
        }
        if (flags & BLVM_VERIFY_FLAG_FULL_SCRIPTS) != 0 {
            let mempool = Mempool::new();
            let time_ctx = if mtp_unix > 0 || network_time_unix > 0 {
                Some(TimeContext {
                    network_time: network_time_unix,
                    median_time_past: mtp_unix,
                })
            } else {
                None
            };
            let wit_opt = if witnesses.is_empty() {
                None
            } else {
                Some(witnesses.as_slice())
            };
            match accept_to_memory_pool(
                &tx, wit_opt, &utxo_set, &mempool, tip_height, time_ctx, network, None,
            ) {
                Ok(MempoolResult::Accepted) => {}
                Ok(MempoolResult::Rejected(reason)) => {
                    return Err((BlvmStatus::BlvmPolicyRejected, reason));
                }
                Err(e) => {
                    return Err((
                        BlvmStatus::BlvmConsensusInvalid,
                        format!("accept_to_memory_pool error: {e}"),
                    ));
                }
            }
        }
        if !out_fee_sats.is_null() {
            unsafe { write_out(out_fee_sats, fee as u64, "out_fee_sats")? };
        }
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// Callback-free variant of `blvm_connect_block` with full `BlockValidationContext`
/// enforcement and BIP30 new-output lookup.
///
/// # Safety
/// Pointer parameters must be valid for reads/writes of their documented sizes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_connect_block_with_utxos(
    network_id: u32,
    block_ptr: *const u8,
    block_len: usize,
    expected_prev_hash32: *const u8,
    utxos_ptr: *const u8,
    utxos_len: usize,
    height: u64,
    mtp_unix: u64,
    network_time_unix: u64,
    ancestors_ptr: *const BlvmHeightBitsTime,
    ancestor_count: usize,
    prev_mtps_ptr: *const BlvmHeightMtp,
    prev_mtp_count: usize,
    skip_scripts: bool,
    out_undo_buf: *mut BlvmBuffer,
) -> i32 {
    ffi_guard(|| {
        if out_undo_buf.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_undo_buf is null".to_string(),
            ));
        }
        let network = network_id_to_consensus(network_id)?;
        let raw = unsafe { borrowed_slice(block_ptr, block_len, "block")? };
        let utxos_raw = unsafe { borrowed_slice(utxos_ptr, utxos_len, "utxos")? };
        let ancestors =
            unsafe { borrowed_typed_slice(ancestors_ptr, ancestor_count, "ancestors")? };
        let prev_mtps =
            unsafe { borrowed_typed_slice(prev_mtps_ptr, prev_mtp_count, "prev_mtps")? };

        let (block, witnesses) = deserialize_block_with_witnesses(raw).map_err(|e| {
            (
                BlvmStatus::BlvmMalformedInput,
                format!("failed to deserialize block: {e}"),
            )
        })?;
        let context = build_validated_block_context(
            network,
            &block,
            height,
            expected_prev_hash32,
            mtp_unix,
            network_time_unix,
            ancestors,
            prev_mtps,
        )?;

        let outpoints = collect_block_unique_outpoints(&block);
        let mut utxo_set = blvm_consensus::types::UtxoSet::default();
        if !outpoints.is_empty() {
            decode_batch_utxo_response(&outpoints, utxos_raw, &mut utxo_set)?;
        }

        let (result, undo_log) = if skip_scripts {
            let (res, _new_utxos, _txids, _delta, undo) = connect_block_ibd_with_undo(
                &block, &witnesses, utxo_set, height, &context, None, None, None, None, None, None,
                true, true,
            )
            .map_err(|e| map_consensus_err("connect_block_ibd_with_undo error", e))?;
            (res, undo)
        } else {
            let (res, _new_utxos, undo) =
                connect_block(&block, &witnesses, utxo_set, height, &context)
                    .map_err(|e| map_consensus_err("connect_block error", e))?;
            (res, undo)
        };
        if let ValidationResult::Invalid(reason) = result {
            return Err((BlvmStatus::BlvmConsensusInvalid, reason));
        }
        let undo_bytes = encode_undo_log(&undo_log)?;
        unsafe {
            write_out(
                out_undo_buf,
                BlvmBuffer::from_vec(undo_bytes),
                "out_undo_buf",
            )?
        };
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// Disconnect a previously connected block using the undo log returned by
/// `blvm_connect_block` / `blvm_connect_block_with_utxos`.
///
/// Calls `blvm_consensus::reorganization::disconnect_block` and encodes the
/// resulting UTXO delta (`BLVM_DELTA_CODEC_VERSION`) into `out_delta_buf`:
///   - `version: u8` (`0x01`)
///   - `count: u32 LE`
///   - `count` entries of `(outpoint[36], action: u8, [coin])` where
///     `action == 0` means remove and `action == 1` means restore.
///
/// Note: as documented upstream, `undo_log` must match `block`; `disconnect_block`
/// applies the undo log as given without re-checking that it belongs to `block`.
///
/// # Safety
/// Pointer parameters must be valid for reads/writes of their documented sizes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_disconnect_block(
    block_ptr: *const u8,
    block_len: usize,
    undo_ptr: *const u8,
    undo_len: usize,
    height: u64,
    out_delta_buf: *mut BlvmBuffer,
) -> i32 {
    ffi_guard(|| {
        if out_delta_buf.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_delta_buf is null".to_string(),
            ));
        }
        let block_raw = unsafe { borrowed_slice(block_ptr, block_len, "block")? };
        let undo_raw = unsafe { borrowed_slice(undo_ptr, undo_len, "undo")? };

        let (block, _witnesses) = deserialize_block_with_witnesses(block_raw).map_err(|e| {
            (
                BlvmStatus::BlvmMalformedInput,
                format!("failed to deserialize block: {e}"),
            )
        })?;
        let undo_log = decode_undo_log(undo_raw)?;

        // Seed the working set with the coins created by this block (post-block state)
        // and collect unique outpoints in deterministic order for the output delta.
        let mut initial_utxos = blvm_consensus::types::UtxoSet::default();
        let mut seen = HashSet::with_capacity(undo_log.entries.len());
        let mut ordered_ops = Vec::with_capacity(undo_log.entries.len());
        for entry in &undo_log.entries {
            if seen.insert(entry.outpoint) {
                ordered_ops.push(entry.outpoint);
            }
            if let Some(new_coin) = &entry.new_utxo {
                initial_utxos.insert(entry.outpoint, Arc::clone(new_coin));
            }
        }

        let updated_utxos = disconnect_block(&block, &undo_log, initial_utxos, height)
            .map_err(|e| map_consensus_err("disconnect_block error", e))?;

        let delta_bytes = encode_utxo_delta(&ordered_ops, &updated_utxos)?;
        unsafe {
            write_out(
                out_delta_buf,
                BlvmBuffer::from_vec(delta_bytes),
                "out_delta_buf",
            )?
        };
        Ok(BlvmStatus::BlvmOk as i32)
    })
}
