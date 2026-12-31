//! Deterministic unit & adversarial fuzz-smoke tests for `blvm-ffi` (v1.0.0).

use blvm_consensus::types::{OutPoint, UtxoSet};
use blvm_ffi::abi_core::{
    BLVM_ABI_VERSION_PACKED, BlvmBuffer, BlvmStatus, blvm_abi_selftest_panic, blvm_abi_version,
    blvm_buffer_alloc, blvm_buffer_free, blvm_last_error_copy, blvm_last_error_len,
};
use blvm_ffi::codec::decode_batch_utxo_response;
use blvm_ffi::consensus::{
    blvm_check_proof_of_work, blvm_check_transaction, blvm_collect_block_outpoints,
    blvm_connect_block, blvm_median_time_past, blvm_next_required_bits,
};
use blvm_ffi::protocol::{
    blvm_decode_p2p_frame, blvm_encode_p2p_frame, blvm_validate_message_limits,
};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn bytes(&mut self, max_len: usize) -> Vec<u8> {
        let len = (self.next() as usize) % (max_len + 1);
        (0..len).map(|_| (self.next() & 0xff) as u8).collect()
    }
}

#[test]
fn abi_version_and_panic_guard() {
    assert_eq!(blvm_abi_version(), BLVM_ABI_VERSION_PACKED);
    assert_eq!(
        blvm_abi_selftest_panic(),
        BlvmStatus::BlvmInternalPanic as i32
    );
    let len = blvm_last_error_len();
    assert!(len > 0);
    let mut out = vec![0u8; len + 1];
    let copied = unsafe { blvm_last_error_copy(out.as_mut_ptr(), out.len()) };
    assert_eq!(copied, len);
    let msg = std::str::from_utf8(&out[..copied]).unwrap();
    assert!(msg.contains("panic"));

    unsafe { blvm_buffer_free(BlvmBuffer::empty()) };
    let b = blvm_buffer_alloc(128);
    assert_eq!(b.len, 128);
    unsafe { blvm_buffer_free(b) };
}

#[test]
fn fuzz_smoke_all_entry_points_never_crash() {
    let mut rng = Rng(0x0246_8ace_1357_9bdf);
    for _ in 0..1_000 {
        let data = rng.bytes(512);
        let _ = unsafe { blvm_check_proof_of_work(data.as_ptr(), data.len()) };
        let _ = unsafe { blvm_check_transaction(data.as_ptr(), data.len()) };
        let _ = unsafe {
            blvm_validate_message_limits(data.as_ptr(), data.len().min(32), rng.next() as usize)
        };

        let mut mtp = 0u64;
        let _ = unsafe { blvm_median_time_past(data.as_ptr(), data.len() / 80, &mut mtp) };

        let mut bits = 0u32;
        let _ =
            unsafe { blvm_next_required_bits(0, 1, 1231006505, std::ptr::null(), 0, &mut bits) };

        let mut ops = BlvmBuffer::empty();
        if unsafe { blvm_collect_block_outpoints(data.as_ptr(), data.len(), &mut ops) }
            == BlvmStatus::BlvmOk as i32
        {
            unsafe { blvm_buffer_free(ops) };
        }

        let mut cmd = BlvmBuffer::empty();
        let mut pay = BlvmBuffer::empty();
        if unsafe { blvm_decode_p2p_frame(0, data.as_ptr(), data.len(), &mut cmd, &mut pay) }
            == BlvmStatus::BlvmOk as i32
        {
            unsafe {
                blvm_buffer_free(cmd);
                blvm_buffer_free(pay);
            }
        }

        let mut frame = BlvmBuffer::empty();
        if unsafe {
            blvm_encode_p2p_frame(
                0,
                b"ping".as_ptr(),
                4,
                data.as_ptr(),
                data.len(),
                &mut frame,
            )
        } == BlvmStatus::BlvmOk as i32
        {
            unsafe { blvm_buffer_free(frame) };
        }

        let mut undo = BlvmBuffer::empty();
        let mut delta = BlvmBuffer::empty();
        if unsafe {
            blvm_connect_block(
                0,
                data.as_ptr(),
                data.len(),
                std::ptr::null(),
                std::ptr::null_mut(),
                None,
                0,
                0,
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                false,
                &mut undo,
                &mut delta,
            )
        } == BlvmStatus::BlvmOk as i32
        {
            unsafe {
                blvm_buffer_free(undo);
                blvm_buffer_free(delta);
            }
        }

        let mut out = UtxoSet::default();
        let req = [OutPoint {
            hash: [0x42; 32],
            index: 0,
        }];
        let _ = decode_batch_utxo_response(&req, &data, &mut out);
    }
}
