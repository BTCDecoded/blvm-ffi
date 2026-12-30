# blvm-ffi

Thin C-ABI (`extern "C"`) shim over [`BTCDecoded/blvm-consensus`](https://github.com/BTCDecoded/blvm-consensus) and [`BTCDecoded/blvm-protocol`](https://github.com/BTCDecoded/blvm-protocol).

This repository is intentionally its own build root with `panic = "unwind"` so `std::panic::catch_unwind` guards every `extern "C"` entry point (returning `BLVM_INTERNAL_PANIC = -99` instead of aborting or unwinding across the C ABI).

## Key Design Points (ABI `v0.2.0`)

- **Naming:** `blvm_*` functions, `BLVM_*` enum variants and constants (`include/blvm_ffi.h`, generated via `cbindgen`).
- **Strict validation context:** `blvm_connect_block` and `blvm_connect_block_with_utxos` build `BlockValidationContext::strict` (`blvm-consensus =0.1.113`) requiring `expected_prev_hash32`, `mtp_unix`, `network_time_unix`, and `difficulty_ancestor` entries. `ConsensusError::ContextUnavailable` maps to `BLVM_CALLBACK_FAILED (-6)`—never `BLVM_CONSENSUS_INVALID (-3)`.
- **BIP30 duplicate-txid protection:** `blvm_collect_block_outpoints` and `blvm_connect_block*` include both spent input outpoints and newly created output outpoints; `found == 0` misses on newly created outpoints and intra-block spends are treated as normal.
- **Exact pins + `Cargo.lock`:** Pins `blvm-consensus = "=0.1.113"` and `blvm-protocol = "=0.1.71"` with `Cargo.lock` committed.
- **Header sync helpers:** Exposes `blvm_next_required_bits` and `blvm_median_time_past`.
- **Distinct status codes:** Separates `BLVM_DB_READ_FAILED (-8)`, `BLVM_CALLBACK_FAILED (-6)`, `BLVM_MISSING_UTXO (-7)`, `BLVM_INVALID_ARG (-1)`, and `BLVM_INTERNAL_PANIC (-99)` from `BLVM_CONSENSUS_INVALID (-3)`.

## Building & Testing

```bash
# Rust build and unit tests
cargo build --locked
cargo test --locked

# Strict C11 harness + ASan/UBSan + TSan + Valgrind
make -C tests/c_harness test-all

# Python ctypes smoke test
python3 tests/python_smoke.py
```

Note for downstream linkers on Linux: `sha2-asm` may emit an executable-stack flag on some toolchains; link with `-Wl,-z,noexecstack` where needed.

## Documentation

- [`docs/RFC-blvm-ffi.md`](docs/RFC-blvm-ffi.md) — ABI RFC and naming conventions
- [`CODEC.md`](CODEC.md) — Wire encoding for batch UTXO lookups and undo logs
- [`include/blvm_ffi.h`](include/blvm_ffi.h) — Generated C11 header (`cbindgen`)

## License

MIT — see [`LICENSE`](LICENSE).
