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

use blvm_consensus::bip_validation::{
    bip30_lookup_skippable, check_bip90_network, is_known_bip34_block,
};
use blvm_consensus::bip113::get_median_time_past;
use blvm_consensus::block::calculate_script_flags_for_block_network;
use blvm_consensus::block::{
    BlockValidationContext, DifficultyAncestor, SequencePrevMtp, StrictConnectInputs,
    block_header_hash, calculate_tx_id, compute_block_tx_ids, validate_block_header,
    validate_prev_block_hash,
};
use blvm_consensus::economic::get_block_subsidy;
use blvm_consensus::error::ConsensusError;
use blvm_consensus::mempool::{is_final_tx, is_standard_tx, relative_lock_unsatisfied};
use blvm_consensus::mining::calculate_merkle_root_from_tx_ids;
use blvm_consensus::pow::{U256, check_proof_of_work, get_block_proof, next_required_bits};
use blvm_consensus::reorganization::{BlockUndoLog, disconnect_block};
use blvm_consensus::script::verify_script_with_context;
use blvm_consensus::serialization::block::{
    deserialize_block_header, deserialize_block_with_witnesses,
};
use blvm_consensus::serialization::transaction::{
    deserialize_transaction_with_witness, serialize_transaction_with_witness,
};
use blvm_consensus::serialization::varint::decode_varint;
use blvm_consensus::transaction::{check_transaction, check_tx_inputs_with_utxos, is_coinbase};
use blvm_consensus::types::{
    Bip54BoundaryTimestamps, Block, Hash, Network, OutPoint, TimeContext, TransactionOutput,
    UtxoSet, ValidationResult, Witness,
};
use blvm_protocol::BitcoinProtocolEngine;
use blvm_protocol::validation::ProtocolValidationContext;

use crate::abi_core::{
    BlvmBuffer, BlvmStatus, borrowed_slice, borrowed_typed_slice, ffi_guard, write_out,
};
use crate::codec::{
    BlvmUtxoLookupBatchFn, decode_batch_utxo_response, decode_undo_log, encode_outpoint,
    encode_undo_log, encode_utxo_delta, fetch_utxos_via_callback,
};
use crate::protocol::{network_id_to_consensus, network_id_to_protocol};

pub const BLVM_VERIFY_FLAG_STANDARD: u32 = 1 << 0;
pub const BLVM_VERIFY_FLAG_INPUTS_ONLY: u32 = 1 << 1;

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

/// Optional BIP54 boundary timestamps for a connect at a retarget edge.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct BlvmBip54Boundary {
    pub timestamp_n_minus_1: u64,
    pub timestamp_n_minus_2015: u64,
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

fn collect_block_spent_outpoints(block: &Block) -> Vec<OutPoint> {
    let mut seen = HashSet::new();
    let mut spent = Vec::new();
    for tx in &block.transactions {
        if is_coinbase(tx) {
            continue;
        }
        for inp in &tx.inputs {
            if seen.insert(inp.prevout) {
                spent.push(inp.prevout);
            }
        }
    }
    spent
}

fn collect_block_created_outpoints(block: &Block) -> Vec<OutPoint> {
    let tx_ids = compute_block_tx_ids(block);
    let mut created = Vec::new();
    for (tx, txid) in block.transactions.iter().zip(tx_ids.iter()) {
        for vout in 0..tx.outputs.len() {
            created.push(OutPoint {
                hash: *txid,
                index: vout as u32,
            });
        }
    }
    created
}

type BlockWitnesses = Vec<Vec<Witness>>;

fn deserialize_block_exact(raw: &[u8]) -> Result<(Block, BlockWitnesses), (BlvmStatus, String)> {
    let (block, witnesses) = deserialize_block_with_witnesses(raw).map_err(|e| {
        (
            BlvmStatus::BlvmMalformedInput,
            format!("failed to deserialize block: {e}"),
        )
    })?;
    if raw.len() < 80 {
        return Err((
            BlvmStatus::BlvmMalformedInput,
            format!("block too short: {} bytes", raw.len()),
        ));
    }
    let mut offset = 80usize;
    let (tx_count, varint_len) = decode_varint(&raw[offset..]).map_err(|e| {
        (
            BlvmStatus::BlvmMalformedInput,
            format!("failed to decode block transaction count: {e}"),
        )
    })?;
    offset = offset.checked_add(varint_len).ok_or_else(|| {
        (
            BlvmStatus::BlvmMalformedInput,
            "block cursor overflow".to_string(),
        )
    })?;
    for _ in 0..tx_count {
        let (_tx, _wit, consumed) =
            deserialize_transaction_with_witness(&raw[offset..]).map_err(|e| {
                (
                    BlvmStatus::BlvmMalformedInput,
                    format!("failed to deserialize block transaction: {e}"),
                )
            })?;
        offset = offset.checked_add(consumed).ok_or_else(|| {
            (
                BlvmStatus::BlvmMalformedInput,
                "block cursor overflow".to_string(),
            )
        })?;
    }
    if offset != raw.len() {
        return Err((
            BlvmStatus::BlvmMalformedInput,
            format!(
                "block has {} trailing bytes after byte {offset}",
                raw.len().saturating_sub(offset)
            ),
        ));
    }
    Ok((block, witnesses))
}

fn require_spent_utxos(block: &Block, utxo_set: &UtxoSet) -> Result<(), (BlvmStatus, String)> {
    let created: HashSet<OutPoint> = collect_block_created_outpoints(block).into_iter().collect();
    for op in collect_block_spent_outpoints(block) {
        if created.contains(&op) {
            continue;
        }
        if !utxo_set.contains_key(&op) {
            return Err((
                BlvmStatus::BlvmMissingUtxo,
                format!("missing UTXO for spent input {:?}:{}", op.hash, op.index),
            ));
        }
    }
    Ok(())
}

fn undo_matches_block(
    block: &Block,
    undo: &BlockUndoLog,
    height: u64,
) -> Result<(), (BlvmStatus, String)> {
    let spent = collect_block_spent_outpoints(block);
    let created = collect_block_created_outpoints(block);
    let genesis_like = height == 0 && spent.is_empty() && undo.entries.is_empty();
    if genesis_like {
        return Ok(());
    }

    let mut undo_prev = HashSet::new();
    let mut undo_new = HashSet::new();
    let mut undo_ops = HashSet::new();
    for entry in &undo.entries {
        if !undo_ops.insert(entry.outpoint) {
            return Err((
                BlvmStatus::BlvmMalformedInput,
                "undo log repeats an outpoint".to_string(),
            ));
        }
        if entry.previous_utxo.is_some() {
            undo_prev.insert(entry.outpoint);
        }
        if entry.new_utxo.is_some() {
            undo_new.insert(entry.outpoint);
        }
    }

    let allowed: HashSet<OutPoint> = spent.iter().chain(created.iter()).copied().collect();
    for op in &undo_ops {
        if !allowed.contains(op) {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                "undo log contains an outpoint that this block neither spends nor creates"
                    .to_string(),
            ));
        }
    }
    for op in &spent {
        if !undo_prev.contains(op) {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                "undo log does not restore every coin spent by this block".to_string(),
            ));
        }
    }
    for op in &created {
        if !undo_new.contains(op) {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                "undo log does not record every coin created by this block".to_string(),
            ));
        }
    }
    Ok(())
}

fn encode_connect_delta(
    undo: &BlockUndoLog,
    new_utxos: &UtxoSet,
) -> Result<Vec<u8>, (BlvmStatus, String)> {
    let mut seen = HashSet::with_capacity(undo.entries.len());
    let mut ordered_ops = Vec::with_capacity(undo.entries.len());
    for entry in undo.entries.iter().rev() {
        if seen.insert(entry.outpoint) {
            ordered_ops.push(entry.outpoint);
        }
    }
    encode_utxo_delta(&ordered_ops, new_utxos)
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

fn require_verify_mtp(tip_height: u64, mtp_unix: u64) -> Result<u64, (BlvmStatus, String)> {
    if tip_height > 0 && mtp_unix == 0 {
        return Err((
            BlvmStatus::BlvmInvalidArg,
            "mtp_unix must be nonzero when tip_height > 0".to_string(),
        ));
    }
    Ok(mtp_unix)
}

fn verify_prev_mtp_slice(
    tx: &blvm_consensus::types::Transaction,
    utxo_set: &UtxoSet,
    prev_mtps: &[BlvmHeightMtp],
) -> Option<Vec<i64>> {
    if prev_mtps.is_empty() {
        return None;
    }
    let mut map = HashMap::with_capacity(prev_mtps.len());
    for m in prev_mtps {
        map.insert(m.height, m.mtp_unix);
    }
    let mut out = Vec::with_capacity(tx.inputs.len());
    for inp in &tx.inputs {
        let coin_height = utxo_set.get(&inp.prevout).map(|u| u.height).unwrap_or(0);
        match map.get(&coin_height) {
            Some(mtp) => out.push(*mtp as i64),
            None => out.push(-1),
        }
    }
    Some(out)
}

fn parse_bip54_boundary(
    ptr: *const BlvmBip54Boundary,
) -> Result<Option<Bip54BoundaryTimestamps>, (BlvmStatus, String)> {
    if ptr.is_null() {
        return Ok(None);
    }
    let boundary = unsafe { &*ptr };
    Ok(Some(Bip54BoundaryTimestamps {
        timestamp_n_minus_1: boundary.timestamp_n_minus_1,
        timestamp_n_minus_2015: boundary.timestamp_n_minus_2015,
    }))
}

fn verify_tx_scripts(
    tx: &blvm_consensus::types::Transaction,
    witnesses: &[Witness],
    utxo_set: &UtxoSet,
    tip_height: u64,
    network: Network,
) -> Result<(), (BlvmStatus, String)> {
    let has_witness = witnesses.iter().any(|w| !w.is_empty());
    let flags = calculate_script_flags_for_block_network(tx, has_witness, tip_height, network);
    let mut prevouts = Vec::with_capacity(tx.inputs.len());
    for inp in &tx.inputs {
        let utxo = utxo_set.get(&inp.prevout).ok_or_else(|| {
            (
                BlvmStatus::BlvmMissingUtxo,
                format!(
                    "missing UTXO for input {:?}:{}",
                    inp.prevout.hash, inp.prevout.index
                ),
            )
        })?;
        prevouts.push(TransactionOutput {
            value: utxo.value,
            script_pubkey: utxo.script_pubkey.to_vec(),
        });
    }
    for (i, inp) in tx.inputs.iter().enumerate() {
        let utxo = &prevouts[i];
        let witness = witnesses.get(i);
        let ok = verify_script_with_context(
            &inp.script_sig,
            utxo.script_pubkey.as_ref(),
            witness,
            flags,
            tx,
            i,
            &prevouts,
            Some(tip_height),
            network,
        )
        .map_err(|e| {
            (
                BlvmStatus::BlvmConsensusInvalid,
                format!("script verification error at input {i}: {e}"),
            )
        })?;
        if !ok {
            return Err((
                BlvmStatus::BlvmConsensusInvalid,
                format!("Invalid script at input {i}"),
            ));
        }
    }
    Ok(())
}

fn map_protocol_connect_err(e: blvm_protocol::ProtocolError) -> (BlvmStatus, String) {
    match e {
        blvm_protocol::ProtocolError::Consensus(ConsensusError::ContextUnavailable(msg)) => (
            BlvmStatus::BlvmCallbackFailed,
            format!("strict connect context unavailable: {msg}"),
        ),
        blvm_protocol::ProtocolError::Consensus(ConsensusError::BlockValidation(msg)) => (
            BlvmStatus::BlvmInvalidArg,
            format!("invalid strict context: {msg}"),
        ),
        blvm_protocol::ProtocolError::Validation(msg)
            if msg.contains("network_time")
                || msg.contains("median_time_past")
                || msg.contains("bip54") =>
        {
            (
                BlvmStatus::BlvmInvalidArg,
                format!("invalid strict context: {msg}"),
            )
        }
        other => (
            BlvmStatus::BlvmConsensusInvalid,
            format!("validate_and_connect_block_strict_with_undo: {other}"),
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
    bip54_boundary: Option<Bip54BoundaryTimestamps>,
    bip34_hash_matches: bool,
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
        bip34_hash_matches,
        signet_challenge: None,
        bip54_activation_override: None,
        bip54_boundary,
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

/// `tip_height` is the inclusion height: the height of the block that would
/// include this transaction. Node mempool uses `tip + 1`. Passing the current
/// tip is off by one for maturity, locktime, BIP68, and script flags.
///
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
    prev_mtps_ptr: *const BlvmHeightMtp,
    prev_mtp_count: usize,
    flags: u32,
    out_fee_sats: *mut u64,
) -> i32 {
    ffi_guard(|| {
        let network: Network = network_id_to_consensus(network_id)?;
        let raw = unsafe { borrowed_slice(tx_ptr, tx_len, "tx")? };
        let prev_mtps =
            unsafe { borrowed_typed_slice(prev_mtps_ptr, prev_mtp_count, "prev_mtps")? };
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

        let _ = network_time_unix;
        let lock_time_ref = require_verify_mtp(tip_height, mtp_unix)?;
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
        let mtp_vec = verify_prev_mtp_slice(&tx, &utxo_set, prev_mtps);
        let rel_unsat = relative_lock_unsatisfied(
            &tx,
            &utxo_set,
            tip_height,
            lock_time_ref,
            mtp_vec.as_deref(),
            network,
        )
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
        if (flags & BLVM_VERIFY_FLAG_INPUTS_ONLY) == 0 {
            verify_tx_scripts(&tx, &witnesses, &utxo_set, tip_height, network)?;
        }
        if !out_fee_sats.is_null() {
            unsafe { write_out(out_fee_sats, fee as u64, "out_fee_sats")? };
        }
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

#[allow(clippy::too_many_arguments)]
fn connect_decoded_block(
    network_id: u32,
    block: &Block,
    witnesses: &[Vec<blvm_consensus::types::Witness>],
    utxo_set: UtxoSet,
    height: u64,
    expected_prev_hash32: *const u8,
    mtp_unix: u64,
    network_time_unix: u64,
    ancestors: &[BlvmHeightBitsTime],
    prev_mtps: &[BlvmHeightMtp],
    bip54_boundary: Option<Bip54BoundaryTimestamps>,
    bip34_hash_matches: bool,
) -> Result<(Vec<u8>, Vec<u8>), (BlvmStatus, String)> {
    let network = network_id_to_consensus(network_id)?;
    let _validated = build_validated_block_context(
        network,
        block,
        height,
        expected_prev_hash32,
        mtp_unix,
        network_time_unix,
        ancestors,
        prev_mtps,
        bip54_boundary,
        bip34_hash_matches,
    )?;
    require_spent_utxos(block, &utxo_set)?;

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

    let pv = network_id_to_protocol(network_id)?;
    let engine = BitcoinProtocolEngine::new(pv).map_err(|e| {
        (
            BlvmStatus::BlvmInvalidArg,
            format!("protocol engine init failed: {e}"),
        )
    })?;
    let mut proto_ctx = ProtocolValidationContext::new(pv, height).map_err(|e| {
        (
            BlvmStatus::BlvmInvalidArg,
            format!("protocol context init failed: {e}"),
        )
    })?;
    proto_ctx.network_time = network_time_unix;
    proto_ctx.median_time_past = mtp_unix;

    let (result, new_utxos, undo_log) = engine
        .validate_and_connect_block_strict_with_undo_bip34(
            block,
            witnesses,
            &utxo_set,
            height,
            &proto_ctx,
            anc_fn,
            mtp_fn,
            bip54_boundary,
            None,
            bip34_hash_matches,
        )
        .map_err(map_protocol_connect_err)?;
    if let ValidationResult::Invalid(reason) = result {
        return Err((BlvmStatus::BlvmConsensusInvalid, reason));
    }
    let undo_bytes = encode_undo_log(&undo_log)?;
    let delta_bytes = encode_connect_delta(&undo_log, &new_utxos)?;
    Ok((undo_bytes, delta_bytes))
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
    bip54_boundary: *const BlvmBip54Boundary,
    bip34_hash_matches: bool,
    out_undo_buf: *mut BlvmBuffer,
    out_delta_buf: *mut BlvmBuffer,
) -> i32 {
    ffi_guard(|| {
        if out_undo_buf.is_null() || out_delta_buf.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointers out_undo_buf and out_delta_buf must be non-null".to_string(),
            ));
        }
        let raw = unsafe { borrowed_slice(block_ptr, block_len, "block")? };
        let ancestors =
            unsafe { borrowed_typed_slice(ancestors_ptr, ancestor_count, "ancestors")? };
        let prev_mtps =
            unsafe { borrowed_typed_slice(prev_mtps_ptr, prev_mtp_count, "prev_mtps")? };
        let bip54 = parse_bip54_boundary(bip54_boundary)?;

        let (block, witnesses) = deserialize_block_exact(raw)?;
        let outpoints = collect_block_unique_outpoints(&block);
        let utxo_set = unsafe { fetch_utxos_via_callback(&outpoints, lookup_ctx, lookup_cb)? };
        let (undo_bytes, delta_bytes) = connect_decoded_block(
            network_id,
            &block,
            &witnesses,
            utxo_set,
            height,
            expected_prev_hash32,
            mtp_unix,
            network_time_unix,
            ancestors,
            prev_mtps,
            bip54,
            bip34_hash_matches,
        )?;
        unsafe {
            write_out(
                out_undo_buf,
                BlvmBuffer::from_vec(undo_bytes),
                "out_undo_buf",
            )?;
            write_out(
                out_delta_buf,
                BlvmBuffer::from_vec(delta_bytes),
                "out_delta_buf",
            )?;
        }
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
        let (block, _witnesses) = deserialize_block_exact(raw)?;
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
/// `tip_height` is the inclusion height, same as `blvm_verify_tx_inputs`.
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
    prev_mtps_ptr: *const BlvmHeightMtp,
    prev_mtp_count: usize,
    flags: u32,
    out_fee_sats: *mut u64,
) -> i32 {
    ffi_guard(|| {
        let network: Network = network_id_to_consensus(network_id)?;
        let raw = unsafe { borrowed_slice(tx_ptr, tx_len, "tx")? };
        let utxos_raw = unsafe { borrowed_slice(utxos_ptr, utxos_len, "utxos")? };
        let prev_mtps =
            unsafe { borrowed_typed_slice(prev_mtps_ptr, prev_mtp_count, "prev_mtps")? };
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

        let _ = network_time_unix;
        let lock_time_ref = require_verify_mtp(tip_height, mtp_unix)?;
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
        let mtp_vec = verify_prev_mtp_slice(&tx, &utxo_set, prev_mtps);
        let rel_unsat = relative_lock_unsatisfied(
            &tx,
            &utxo_set,
            tip_height,
            lock_time_ref,
            mtp_vec.as_deref(),
            network,
        )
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
        if (flags & BLVM_VERIFY_FLAG_INPUTS_ONLY) == 0 {
            verify_tx_scripts(&tx, &witnesses, &utxo_set, tip_height, network)?;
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
    bip54_boundary: *const BlvmBip54Boundary,
    bip34_hash_matches: bool,
    out_undo_buf: *mut BlvmBuffer,
    out_delta_buf: *mut BlvmBuffer,
) -> i32 {
    ffi_guard(|| {
        if out_undo_buf.is_null() || out_delta_buf.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointers out_undo_buf and out_delta_buf must be non-null".to_string(),
            ));
        }
        let raw = unsafe { borrowed_slice(block_ptr, block_len, "block")? };
        let utxos_raw = unsafe { borrowed_slice(utxos_ptr, utxos_len, "utxos")? };
        let ancestors =
            unsafe { borrowed_typed_slice(ancestors_ptr, ancestor_count, "ancestors")? };
        let prev_mtps =
            unsafe { borrowed_typed_slice(prev_mtps_ptr, prev_mtp_count, "prev_mtps")? };
        let bip54 = parse_bip54_boundary(bip54_boundary)?;

        let (block, witnesses) = deserialize_block_exact(raw)?;
        let outpoints = collect_block_unique_outpoints(&block);
        let mut utxo_set = UtxoSet::default();
        if !outpoints.is_empty() {
            decode_batch_utxo_response(&outpoints, utxos_raw, &mut utxo_set)?;
        }
        let (undo_bytes, delta_bytes) = connect_decoded_block(
            network_id,
            &block,
            &witnesses,
            utxo_set,
            height,
            expected_prev_hash32,
            mtp_unix,
            network_time_unix,
            ancestors,
            prev_mtps,
            bip54,
            bip34_hash_matches,
        )?;
        unsafe {
            write_out(
                out_undo_buf,
                BlvmBuffer::from_vec(undo_bytes),
                "out_undo_buf",
            )?;
            write_out(
                out_delta_buf,
                BlvmBuffer::from_vec(delta_bytes),
                "out_delta_buf",
            )?;
        }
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
/// FFI rejects an undo log whose outpoints do not match this block's spends and creates.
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

        let (block, _witnesses) = deserialize_block_exact(block_raw)?;
        let undo_log = decode_undo_log(undo_raw)?;
        undo_matches_block(&block, &undo_log, height)?;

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

/// True when `block_hash32` is the known height-in-coinbase activation block.
/// Hash input is internal byte order, same as `blvm_block_header_hash`.
///
/// # Safety
/// `block_hash32` must be valid for 32 bytes; `out_known` must be non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_is_known_bip34_block(
    network_id: u32,
    height: u64,
    block_hash32: *const u8,
    out_known: *mut bool,
) -> i32 {
    ffi_guard(|| {
        if out_known.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_known is null".to_string(),
            ));
        }
        let network = network_id_to_consensus(network_id)?;
        let hash_slice = unsafe { borrowed_slice(block_hash32, 32, "block_hash32")? };
        let mut hash = [0u8; 32];
        hash.copy_from_slice(hash_slice);
        let known = is_known_bip34_block(network, height, &hash);
        unsafe { write_out(out_known, known, "out_known")? };
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// True when BIP30 duplicate lookup may be skipped at `height`.
/// Skip requires mainnet or testnet3, `height` after activation, and
/// `bip34_hash_matches`. Regtest, signet, and testnet4 stay unskippable.
///
/// # Safety
/// `out_skippable` must be non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_bip30_lookup_skippable(
    network_id: u32,
    height: u64,
    bip34_hash_matches: bool,
    out_skippable: *mut bool,
) -> i32 {
    ffi_guard(|| {
        if out_skippable.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_skippable is null".to_string(),
            ));
        }
        let network = network_id_to_consensus(network_id)?;
        let skippable = bip30_lookup_skippable(network, height, bip34_hash_matches);
        unsafe { write_out(out_skippable, skippable, "out_skippable")? };
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// Hash an 80-byte block header. Output is internal byte order.
///
/// # Safety
/// `header_ptr` must be valid for `header_len` bytes; `out_hash32` for 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_block_header_hash(
    header_ptr: *const u8,
    header_len: usize,
    out_hash32: *mut u8,
) -> i32 {
    ffi_guard(|| {
        if out_hash32.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_hash32 is null".to_string(),
            ));
        }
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
        let hash = block_header_hash(&header);
        unsafe {
            std::ptr::copy_nonoverlapping(hash.as_ptr(), out_hash32, 32);
        }
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// Compute the txid of a serialized transaction. Trailing bytes are rejected.
///
/// # Safety
/// `tx_ptr` must be valid for `tx_len` bytes; `out_hash32` for 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_tx_id(tx_ptr: *const u8, tx_len: usize, out_hash32: *mut u8) -> i32 {
    ffi_guard(|| {
        if out_hash32.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_hash32 is null".to_string(),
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
        let txid = calculate_tx_id(&tx);
        unsafe {
            std::ptr::copy_nonoverlapping(txid.as_ptr(), out_hash32, 32);
        }
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// Compute the BIP141 wtxid of a serialized transaction. Coinbase returns 32 zero bytes.
///
/// # Safety
/// `tx_ptr` must be valid for `tx_len` bytes; `out_hash32` for 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_wtx_id(tx_ptr: *const u8, tx_len: usize, out_hash32: *mut u8) -> i32 {
    ffi_guard(|| {
        if out_hash32.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_hash32 is null".to_string(),
            ));
        }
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
        let hash = if is_coinbase(&tx) {
            [0u8; 32]
        } else {
            let has_witness =
                witnesses.len() == tx.inputs.len() && witnesses.iter().any(|w| !w.is_empty());
            if has_witness {
                let serialized =
                    serialize_transaction_with_witness(&tx, &witnesses).map_err(|e| {
                        (
                            BlvmStatus::BlvmMalformedInput,
                            format!("failed to serialize witness transaction: {e}"),
                        )
                    })?;
                blvm_consensus::crypto::hash256(&serialized)
            } else {
                calculate_tx_id(&tx)
            }
        };
        unsafe {
            std::ptr::copy_nonoverlapping(hash.as_ptr(), out_hash32, 32);
        }
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// Check `child.prev_block_hash == BlockHeaderHash(parent)`.
///
/// # Safety
/// Both header pointers must be valid for 80 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_validate_prev_block_hash(
    child_ptr: *const u8,
    child_len: usize,
    parent_ptr: *const u8,
    parent_len: usize,
) -> i32 {
    ffi_guard(|| {
        let child_bytes = unsafe { borrowed_slice(child_ptr, child_len, "child_header")? };
        let parent_bytes = unsafe { borrowed_slice(parent_ptr, parent_len, "parent_header")? };
        if child_bytes.len() != 80 || parent_bytes.len() != 80 {
            return Err((
                BlvmStatus::BlvmMalformedInput,
                "child and parent headers must each be 80 bytes".to_string(),
            ));
        }
        let child = deserialize_block_header(child_bytes).map_err(|e| {
            (
                BlvmStatus::BlvmMalformedInput,
                format!("failed to deserialize child header: {e}"),
            )
        })?;
        let parent = deserialize_block_header(parent_bytes).map_err(|e| {
            (
                BlvmStatus::BlvmMalformedInput,
                format!("failed to deserialize parent header: {e}"),
            )
        })?;
        if validate_prev_block_hash(&child, &parent) {
            Ok(BlvmStatus::BlvmOk as i32)
        } else {
            Err((
                BlvmStatus::BlvmConsensusInvalid,
                "child prev_block_hash does not match parent header hash".to_string(),
            ))
        }
    })
}

/// Full header verdict: `validate_block_header`, BIP90, required bits, and PoW.
/// Parent linkage is a separate call.
///
/// # Safety
/// `header_ptr` must be 80 bytes; `ancestors_ptr` must hold `ancestor_count` records.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_validate_block_header(
    network_id: u32,
    header_ptr: *const u8,
    header_len: usize,
    height: u64,
    mtp_unix: u64,
    network_time_unix: u64,
    ancestors_ptr: *const BlvmHeightBitsTime,
    ancestor_count: usize,
) -> i32 {
    ffi_guard(|| {
        let network = network_id_to_consensus(network_id)?;
        if network_time_unix == 0 {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "network_time_unix must be nonzero".to_string(),
            ));
        }
        if height > 0 && mtp_unix == 0 {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "mtp_unix must be nonzero above height 0".to_string(),
            ));
        }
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
        let time_ctx = TimeContext {
            network_time: network_time_unix,
            median_time_past: mtp_unix,
        };
        match validate_block_header(&header, Some(&time_ctx)) {
            Ok(true) => {}
            Ok(false) => {
                return Err((
                    BlvmStatus::BlvmConsensusInvalid,
                    "block header failed structural or time checks".to_string(),
                ));
            }
            Err(e) => {
                return Err((
                    BlvmStatus::BlvmConsensusInvalid,
                    format!("validate_block_header error: {e}"),
                ));
            }
        }
        match check_bip90_network(header.version, height, network) {
            Ok(true) => {}
            Ok(false) => {
                return Err((
                    BlvmStatus::BlvmConsensusInvalid,
                    "block header version fails BIP90".to_string(),
                ));
            }
            Err(e) => {
                return Err((
                    BlvmStatus::BlvmConsensusInvalid,
                    format!("BIP90 check error: {e}"),
                ));
            }
        }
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
            next_required_bits(network, height, header.timestamp, &|h| map.get(&h).copied())
                .map_err(|e| {
                    (
                        BlvmStatus::BlvmConsensusInvalid,
                        format!("next_required_bits failed: {e}"),
                    )
                })?;
        // Height 0 has no parent; connect skips the bits equality check then.
        if let Some(required) = bits_opt {
            if header.bits != required {
                return Err((
                    BlvmStatus::BlvmConsensusInvalid,
                    format!(
                        "header bits 0x{:08x} do not equal required bits 0x{required:08x}",
                        header.bits
                    ),
                ));
            }
        }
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
