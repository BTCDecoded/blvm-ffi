# blvm-ffi

Thin C ABI (`extern "C"`) over [`BTCDecoded/blvm-consensus`](https://github.com/BTCDecoded/blvm-consensus) and [`BTCDecoded/blvm-protocol`](https://github.com/BTCDecoded/blvm-protocol). A foreign node can hash headers and transactions, validate a header, connect and disconnect a block, verify a mempool transaction, and frame P2P messages without rewriting those rules.

This repository is its own build root with `panic = "unwind"` so `std::panic::catch_unwind` guards every `extern "C"` entry point. A panic returns `BLVM_INTERNAL_PANIC = -99`.

ABI `0.4.0`. `0.4.x` may add exports. `1.0` freezes the C surface after a foreign-node IBD on the published crate.

## Pins

- `blvm-consensus = "=0.1.117"`
- `blvm-protocol = "=0.1.76"`
- Transitive `blvm-primitives = 0.1.53` in `Cargo.lock`

All come from crates.io. There is no git pin and no committed `[patch.crates-io]` override.

## Contracts

- Header timestamp must be strictly later than MTP when a time context is present. Equality is invalid.
- Parent linkage is `child.prev_block_hash == BlockHeaderHash(parent)`. `blvm_validate_prev_block_hash` checks that. `connect_block` still compares `expected_prev_hash32` to `header.prev_block_hash`.
- `blvm_validate_block_header` runs `validate_block_header`, BIP90, required bits, and proof of work. Height 0 has no parent, so the bits equality check is skipped there, matching connect.
- `BLVM_OK` on verify means scripts ran, unless the caller set `BLVM_VERIFY_FLAG_INPUTS_ONLY`. `BLVM_VERIFY_FLAG_STANDARD` adds policy.
- `tip_height` is the inclusion height: the height of the block that would include the transaction. Node mempool uses `tip + 1`.
- A missing spent coin is `BLVM_MISSING_UTXO`. A missing BIP30 output lookup is a normal miss.
- Time-based BIP68 uses previous MTPs. Verify rejects `mtp_unix == 0` when `tip_height > 0`.
- Block decode consumes the whole buffer on connect, collect, and disconnect.
- Connect uses caller `network_time`. Zero is rejected. Connect returns undo and a forward UTXO delta.
- Optional BIP54 boundary timestamps may be supplied. Null means none. A missing required boundary is `BLVM_INVALID_ARG` or `BLVM_CALLBACK_FAILED`, never `BLVM_CONSENSUS_INVALID`.
- `blvm_wtx_id` follows BIP141. Coinbase wtxid is 32 zero bytes.
- `blvm_encode_p2p_frame` uses the same Bitcoin command allowlist as decode.
- Disconnect rejects an undo log whose outpoints do not match the block's spends and creates.
- `bip34_hash_matches` is a caller flag. Start false. When connecting a block, if `blvm_is_known_bip34_block` is true for that height and hash, set the flag true, then connect. Skip still requires `height > activation`, so the activation block itself still runs BIP30.
- `blvm_bip30_lookup_skippable` is true only on mainnet and testnet3 after activation with the flag true.
- Signet uses the default challenge.

## Building and testing

```bash
cargo build --locked
cargo test --locked
make -C tests/c_harness test-all
python3 tests/python_smoke.py
make install PREFIX=/usr/local
```

On this host, Valgrind may need matching glibc debuginfo. `tests/c_harness/run-valgrind.sh` keeps the leak check and falls back to an Arch container when the host cannot start Valgrind.

## Documentation

- [`docs/RFC-blvm-ffi.md`](docs/RFC-blvm-ffi.md) — ABI surface and status codes
- [`CODEC.md`](CODEC.md) — batch UTXO lookup, undo, and delta encodings
- [`include/blvm_ffi.h`](include/blvm_ffi.h) — generated C header (`cbindgen`)
- [`docs/MAINNET_BLK_GAP.md`](docs/MAINNET_BLK_GAP.md) — missing Core mainnet `blk` source

## License

MIT — see [`LICENSE`](LICENSE).
