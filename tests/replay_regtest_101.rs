//! Replay the vendored Core regtest-101 fixture through the C ABI and
//! compare accept/reject plus undo outpoints with consensus `connect_block`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use blvm_consensus::block::{BlockValidationContext, StrictConnectInputs, connect_block};
use blvm_consensus::serialization::block::deserialize_block_with_witnesses;
use blvm_consensus::transaction::is_coinbase;
use blvm_consensus::types::{OutPoint, UTXO, UtxoSet, ValidationResult};
use blvm_ffi::abi_core::{BlvmBuffer, BlvmStatus, blvm_buffer_free};
use blvm_ffi::codec::encode_coin;
use blvm_ffi::consensus::{
    BlvmHeightBitsTime, blvm_block_header_hash, blvm_collect_block_outpoints,
    blvm_connect_block_with_utxos, blvm_disconnect_block,
};

const MAGIC: [u8; 4] = [0xfa, 0xbf, 0xb5, 0xda];
const INTERNAL_TIP: [u8; 32] = [
    0x9c, 0xfd, 0xfe, 0x77, 0x6e, 0x62, 0x8b, 0x2f, 0x44, 0xec, 0xd8, 0x3d, 0xa4, 0x30, 0x13, 0xc4,
    0x13, 0x86, 0x2a, 0xfd, 0x1c, 0x7e, 0xfd, 0x36, 0x8e, 0x02, 0xb0, 0x92, 0x53, 0x67, 0x4c, 0x77,
];

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/core-regtest-101")
}

fn xor_file(data: &[u8], key: &[u8]) -> Vec<u8> {
    data.iter()
        .enumerate()
        .map(|(i, b)| b ^ key[i % key.len()])
        .collect()
}

fn parse_blocks(xorred: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 8 <= xorred.len() {
        if xorred[off..off + 4] != MAGIC {
            break;
        }
        let size = u32::from_le_bytes(xorred[off + 4..off + 8].try_into().unwrap()) as usize;
        let start = off + 8;
        let end = start + size;
        assert!(end <= xorred.len(), "truncated block record");
        out.push(xorred[start..end].to_vec());
        off = end;
    }
    out
}

fn median_time_past(timestamps: &[u64], height: u64) -> u64 {
    if height == 0 {
        return 0;
    }
    let end = height as usize;
    let start = end.saturating_sub(11);
    let mut window = timestamps[start..end].to_vec();
    window.sort_unstable();
    window[window.len() / 2]
}

fn encode_lookup(requested: &[OutPoint], utxos: &HashMap<OutPoint, UTXO>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(requested.len() as u32).to_le_bytes());
    for op in requested {
        match utxos.get(op) {
            None => out.push(0),
            Some(coin) => {
                out.push(1);
                encode_coin(coin, &mut out).unwrap();
            }
        }
    }
    out
}

fn requested_outpoints(block: &[u8]) -> Vec<OutPoint> {
    let mut buf = BlvmBuffer::empty();
    let rc = unsafe { blvm_collect_block_outpoints(block.as_ptr(), block.len(), &mut buf) };
    assert_eq!(rc, BlvmStatus::BlvmOk as i32);
    let bytes = unsafe { std::slice::from_raw_parts(buf.ptr, buf.len) };
    assert_eq!(bytes.len() % 36, 0);
    let mut ops = Vec::new();
    for chunk in bytes.chunks_exact(36) {
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&chunk[..32]);
        let index = u32::from_le_bytes(chunk[32..36].try_into().unwrap());
        ops.push(OutPoint { hash, index });
    }
    unsafe { blvm_buffer_free(buf) };
    ops
}

fn apply_block(utxos: &mut HashMap<OutPoint, UTXO>, raw: &[u8], height: u64) {
    let (block, _) = deserialize_block_with_witnesses(raw).unwrap();
    for tx in &block.transactions {
        if !is_coinbase(tx) {
            for inp in &tx.inputs {
                utxos.remove(&inp.prevout);
            }
        }
        if height == 0 {
            continue;
        }
        let txid = blvm_consensus::block::calculate_tx_id(tx);
        for (vout, output) in tx.outputs.iter().enumerate() {
            if output.script_pubkey.first() == Some(&0x6a) {
                continue;
            }
            utxos.insert(
                OutPoint {
                    hash: txid,
                    index: vout as u32,
                },
                UTXO {
                    value: output.value,
                    script_pubkey: output.script_pubkey.clone().into(),
                    height,
                    is_coinbase: is_coinbase(tx),
                },
            );
        }
    }
}

fn consensus_utxo_set(map: &HashMap<OutPoint, UTXO>) -> UtxoSet {
    let mut set = UtxoSet::default();
    for (op, coin) in map {
        set.insert(*op, Arc::new(coin.clone()));
    }
    set
}

fn undo_outpoints(undo: &[u8]) -> HashSet<OutPoint> {
    assert!(undo.len() >= 5);
    assert_eq!(undo[0], 1);
    let count = u32::from_le_bytes(undo[1..5].try_into().unwrap()) as usize;
    let mut cursor = 5usize;
    let mut out = HashSet::new();
    for _ in 0..count {
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&undo[cursor..cursor + 32]);
        let index = u32::from_le_bytes(undo[cursor + 32..cursor + 36].try_into().unwrap());
        cursor += 36;
        let flags = undo[cursor];
        cursor += 1;
        if flags & 1 != 0 {
            cursor = skip_coin(undo, cursor);
        }
        if flags & 2 != 0 {
            cursor = skip_coin(undo, cursor);
        }
        out.insert(OutPoint { hash, index });
    }
    out
}

fn skip_coin(data: &[u8], mut cursor: usize) -> usize {
    cursor += 12;
    let (script_len, n) = {
        let b = data[cursor];
        if b < 0xfd {
            (b as usize, 1)
        } else {
            panic!("unexpected varint in undo coin");
        }
    };
    cursor + n + script_len
}

#[test]
fn replay_core_regtest_101_and_differential() {
    let dir = fixture_dir();
    let key = fs::read(dir.join("blocks/xor.dat")).unwrap();
    assert_eq!(key, hex_key());
    let raw = fs::read(dir.join("blocks/blk00000.dat")).unwrap();
    let blocks = parse_blocks(&xor_file(&raw, &key));
    assert_eq!(blocks.len(), 102);

    let mut headers = Vec::new();
    let mut timestamps = Vec::new();
    for raw_block in &blocks {
        headers.push(raw_block[..80].to_vec());
        timestamps.push(u32::from_le_bytes(raw_block[68..72].try_into().unwrap()) as u64);
    }

    let mut ffi_utxos: HashMap<OutPoint, UTXO> = HashMap::new();
    let mut cons_utxos: HashMap<OutPoint, UTXO> = HashMap::new();
    let mut undos: Vec<Vec<u8>> = Vec::new();

    for (height, raw_block) in blocks.iter().enumerate() {
        let height = height as u64;
        let (block, witnesses) = deserialize_block_with_witnesses(raw_block).unwrap();
        let mtp = median_time_past(&timestamps, height);
        let network_time = timestamps[height as usize] + 1;
        let mut ancestors = Vec::new();
        if height > 0 {
            for h in 0..height {
                ancestors.push(BlvmHeightBitsTime {
                    height: h,
                    bits: u32::from_le_bytes(headers[h as usize][72..76].try_into().unwrap()),
                    _pad: 0,
                    timestamp: timestamps[h as usize],
                });
            }
        }
        let prev = if height == 0 {
            None
        } else {
            let mut hash = [0u8; 32];
            let rc = unsafe {
                blvm_block_header_hash(headers[height as usize - 1].as_ptr(), 80, hash.as_mut_ptr())
            };
            assert_eq!(rc, 0);
            Some(hash)
        };

        let requested = requested_outpoints(raw_block);
        let lookup = encode_lookup(&requested, &ffi_utxos);
        let mut undo = BlvmBuffer::empty();
        let mut delta = BlvmBuffer::empty();
        let rc = unsafe {
            blvm_connect_block_with_utxos(
                2,
                raw_block.as_ptr(),
                raw_block.len(),
                prev.as_ref()
                    .map(|h| h.as_ptr())
                    .unwrap_or(std::ptr::null()),
                lookup.as_ptr(),
                lookup.len(),
                height,
                mtp,
                network_time,
                ancestors.as_ptr(),
                ancestors.len(),
                std::ptr::null(),
                0,
                std::ptr::null(),
                false,
                &mut undo,
                &mut delta,
            )
        };
        if rc != 0 {
            let mut msg = vec![0u8; 512];
            let n =
                unsafe { blvm_ffi::abi_core::blvm_last_error_copy(msg.as_mut_ptr(), msg.len()) };
            panic!(
                "FFI connect height {height} rc={rc} {}",
                String::from_utf8_lossy(&msg[..n])
            );
        }
        let undo_bytes = unsafe { std::slice::from_raw_parts(undo.ptr, undo.len) }.to_vec();
        unsafe {
            blvm_buffer_free(undo);
            blvm_buffer_free(delta);
        }

        let parent_height = height.saturating_sub(1);
        let anc_owned = ancestors.clone();
        let timestamps_owned = timestamps.clone();
        let ctx = BlockValidationContext::strict(StrictConnectInputs {
            height,
            network: blvm_consensus::types::Network::Regtest,
            network_time,
            median_time_past: if height == 0 { 0 } else { mtp },
            difficulty_ancestor: Arc::new(move |h| {
                anc_owned
                    .iter()
                    .find(|a| a.height == h)
                    .map(|a| (u64::from(a.bits), a.timestamp))
            }),
            sequence_prev_mtp: Arc::new({
                let ts = timestamps_owned.clone();
                move |h| {
                    if h == 0 {
                        Some(0)
                    } else {
                        Some(median_time_past(&ts, h + 1))
                    }
                }
            }),
            bip34_hash_matches: false,
            signet_challenge: None,
            bip54_activation_override: None,
            bip54_boundary: None,
        })
        .unwrap();
        let _ = parent_height;
        let (result, _, cons_undo) = connect_block(
            &block,
            &witnesses,
            consensus_utxo_set(&cons_utxos),
            height,
            &ctx,
        )
        .unwrap();
        assert_eq!(result, ValidationResult::Valid, "consensus height {height}");
        let cons_ops: HashSet<OutPoint> = cons_undo.entries.iter().map(|e| e.outpoint).collect();
        assert_eq!(
            undo_outpoints(&undo_bytes),
            cons_ops,
            "undo height {height}"
        );

        apply_block(&mut ffi_utxos, raw_block, height);
        apply_block(&mut cons_utxos, raw_block, height);
        undos.push(undo_bytes);
    }

    assert_eq!(ffi_utxos.len(), 101);

    let mut tip_hash = [0u8; 32];
    let rc = unsafe { blvm_block_header_hash(headers[101].as_ptr(), 80, tip_hash.as_mut_ptr()) };
    assert_eq!(rc, 0);
    assert_eq!(tip_hash, INTERNAL_TIP);

    for height in (0..blocks.len()).rev() {
        let mut delta = BlvmBuffer::empty();
        let rc = unsafe {
            blvm_disconnect_block(
                blocks[height].as_ptr(),
                blocks[height].len(),
                undos[height].as_ptr(),
                undos[height].len(),
                height as u64,
                &mut delta,
            )
        };
        assert_eq!(rc, 0, "disconnect height {height}");
        unsafe { blvm_buffer_free(delta) };
        let (block, _) = deserialize_block_with_witnesses(&blocks[height]).unwrap();
        for tx in &block.transactions {
            let txid = blvm_consensus::block::calculate_tx_id(tx);
            for vout in 0..tx.outputs.len() {
                ffi_utxos.remove(&OutPoint {
                    hash: txid,
                    index: vout as u32,
                });
            }
            if !is_coinbase(tx) {
                // spends restored below from prior state by full rebuild
            }
        }
        ffi_utxos.clear();
        for (h, raw) in blocks.iter().enumerate().take(height) {
            apply_block(&mut ffi_utxos, raw, h as u64);
        }
    }
    assert!(ffi_utxos.is_empty());
}

fn hex_key() -> Vec<u8> {
    vec![0x9f, 0x96, 0x2b, 0xe9, 0x63, 0xb2, 0x5a, 0xb9]
}
