//! `blvm-ffi` — Thin, zero-Blood C-ABI shim over `BTCDecoded/blvm-consensus`
//! and `BTCDecoded/blvm-protocol`.

pub mod abi_core;
pub mod codec;
pub mod consensus;
pub mod protocol;

pub use abi_core::{
    BLVM_ABI_VERSION_MAJOR, BLVM_ABI_VERSION_MINOR, BLVM_ABI_VERSION_PACKED,
    BLVM_ABI_VERSION_PATCH, BlvmBuffer, BlvmStatus, blvm_abi_selftest_panic, blvm_abi_version,
    blvm_buffer_alloc, blvm_buffer_free, blvm_last_error_copy, blvm_last_error_len,
};
pub use codec::BlvmUtxoLookupBatchFn;
pub use consensus::{
    BLVM_VERIFY_FLAG_INPUTS_ONLY, BLVM_VERIFY_FLAG_STANDARD, BlvmBip54Boundary, BlvmHeightBitsTime,
    BlvmHeightMtp, blvm_bip30_lookup_skippable, blvm_block_header_hash, blvm_calculate_chain_work,
    blvm_check_proof_of_work, blvm_check_transaction, blvm_collect_block_outpoints,
    blvm_collect_tx_outpoints, blvm_connect_block, blvm_connect_block_with_utxos,
    blvm_get_block_subsidy, blvm_is_known_bip34_block, blvm_median_time_past, blvm_merkle_root,
    blvm_next_required_bits, blvm_should_reorganize, blvm_tx_id, blvm_validate_block_header,
    blvm_validate_prev_block_hash, blvm_verify_tx_inputs, blvm_verify_tx_inputs_with_utxos,
    blvm_wtx_id,
};
pub use protocol::{
    BlvmNetworkId, BlvmNetworkParams, blvm_decode_p2p_frame, blvm_encode_p2p_frame,
    blvm_network_params, blvm_p2p_checksum, blvm_validate_message_limits,
};
