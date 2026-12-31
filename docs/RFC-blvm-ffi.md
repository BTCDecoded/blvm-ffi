# RFC: `blvm-ffi` C ABI

**Status:** ABI `0.4.0`  
**Repository:** `BTCDecoded/blvm-ffi`  
**Pins:** `blvm-consensus` `0.1.117`, `blvm-protocol` `0.1.76`

## Summary

`blvm-ffi` is a C ABI over BLVM consensus validation and protocol framing. The caller owns chain state: UTXO lookup, ancestors, previous MTPs, network time, and an optional BIP54 boundary. The crate does not store a chain, run IBD, or speak to peers.

Every `extern "C"` function catches panics and returns `BLVM_INTERNAL_PANIC` (`-99`). Variable-length outputs are `BlvmBuffer` values allocated by Rust and freed with `blvm_buffer_free`.

## Status codes

| Code | Name | Meaning |
| ---: | :--- | :--- |
| 0 | `BLVM_OK` | Success |
| -1 | `BLVM_INVALID_ARG` | Null pointer, bad length, unknown network, or missing required context |
| -2 | `BLVM_MALFORMED_INPUT` | Bytes failed wire decoding, including leftover block or transaction bytes |
| -3 | `BLVM_CONSENSUS_INVALID` | Consensus rejected a well-formed input |
| -4 | `BLVM_POLICY_REJECTED` | Standardness policy rejected the transaction |
| -5 | `BLVM_PROTOCOL_INVALID` | P2P magic, checksum, command, or size check failed |
| -6 | `BLVM_CALLBACK_FAILED` | Lookup callback failed or returned a malformed buffer |
| -7 | `BLVM_MISSING_UTXO` | A required spent coin was not supplied |
| -8 | `BLVM_DB_READ_FAILED` | Caller storage read failed |
| -99 | `BLVM_INTERNAL_PANIC` | Rust panic caught at the boundary |

Missing difficulty ancestors map to `BLVM_CALLBACK_FAILED`, never `BLVM_CONSENSUS_INVALID`.

## Exports

Core: `blvm_abi_version`, `blvm_buffer_alloc`, `blvm_buffer_free`, `blvm_last_error_len`, `blvm_last_error_copy`, `blvm_abi_selftest_panic`.

Consensus and chain helpers: `blvm_check_proof_of_work`, `blvm_get_block_subsidy`, `blvm_merkle_root`, `blvm_check_transaction`, `blvm_next_required_bits`, `blvm_median_time_past`, `blvm_collect_tx_outpoints`, `blvm_collect_block_outpoints`, `blvm_verify_tx_inputs`, `blvm_verify_tx_inputs_with_utxos`, `blvm_connect_block`, `blvm_connect_block_with_utxos`, `blvm_disconnect_block`, `blvm_calculate_chain_work`, `blvm_should_reorganize`, `blvm_block_header_hash`, `blvm_tx_id`, `blvm_wtx_id`, `blvm_validate_prev_block_hash`, `blvm_validate_block_header`, `blvm_is_known_bip34_block`, `blvm_bip30_lookup_skippable`.

Protocol: `blvm_network_params`, `blvm_validate_message_limits`, `blvm_p2p_checksum`, `blvm_encode_p2p_frame`, `blvm_decode_p2p_frame`.

## Header validation

`blvm_validate_block_header` decodes 80 bytes, requires nonzero `network_time_unix`, requires nonzero MTP above height 0, then runs:

1. `validate_block_header` with a `TimeContext`. Timestamp equal to MTP is invalid.
2. `check_bip90_network`.
3. `next_required_bits` compared with `header.bits`, except at height 0 where there is no parent.
4. `check_proof_of_work`.

Parent hash linkage is `blvm_validate_prev_block_hash`. Connect still requires `expected_prev_hash32` above height 0.

## Connect and disconnect

Connect takes `network_time_unix`, MTP, difficulty ancestors, previous MTPs, an optional `BlvmBip54Boundary`, and `bip34_hash_matches`. It routes through `BitcoinProtocolEngine::validate_and_connect_block_strict_with_undo_bip34`. The helper rejects `network_time == 0` and, above height 0, `median_time_past == 0`. It does not use the wall clock.

Start `bip34_hash_matches` false. When connecting a block, if `blvm_is_known_bip34_block` is true for that height and internal hash, set the flag true, then connect with that flag. Skip still requires `height > activation`.

Connect looks up spent inputs and BIP30 outputs. Intra-block spends are skipped. A missing spent coin is `BLVM_MISSING_UTXO`. Success writes an undo log and a forward UTXO delta.

Disconnect decodes the block with leftover-byte rejection, checks that the undo log names this block's spends and creates, then applies `disconnect_block`.

## Verify

Default verify checks transaction structure, finality, inputs, fees, BIP68, and scripts. Scripts use the consensus flag set for the inclusion height and network. `tip_height` is that inclusion height. Node mempool uses `tip + 1`. `BLVM_VERIFY_FLAG_INPUTS_ONLY` skips scripts. `BLVM_VERIFY_FLAG_STANDARD` also requires `is_standard_tx`.

Time-based BIP68 needs `prev_mtps`. Above height 0, `mtp_unix == 0` is `BLVM_INVALID_ARG`. There is no fallback from MTP to `network_time`.

## Hashes

- `blvm_block_header_hash` is the 80-byte header id in internal byte order.
- `blvm_tx_id` hashes the non-witness serialization.
- `blvm_wtx_id` hashes the witness serialization. A coinbase returns 32 zero bytes.

## P2P framing

Encode and decode accept the same Bitcoin command allowlist, including `wtxidrelay`. Unknown commands return `BLVM_PROTOCOL_INVALID`. Commons module commands are not in the allowlist.

## Tests

- `cargo test --locked`
- `make -C tests/c_harness test-all`
- `python3 tests/python_smoke.py`
- cbindgen header diff
- short codec, leftover-byte, and P2P decode fuzz smoke

There is no `fuzz/` cargo-fuzz tree in this repository.
