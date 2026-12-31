# RFC: Upstream `blvm-ffi` C-ABI Shim for `BTCDecoded`

**Status:** Sprint 1 Early-Review Draft  
**Prototype Location:** `ffi/blvm-ffi/` (in `gilrobertsiii/OrangeHeart`)  
**Upstream Pins Tested:**
- `blvm-consensus` `0.1.112` (commit `3b015c5b269f153d8a263a5a149ce809e3bd0268`, MIT)
- `blvm-protocol` `0.1.71` (commit `ef633cec4c74b39e5f9ef411476e85ee68cf137f`, MIT)

---

## Summary

We built **`blvm-ffi`**, a minimal, zero-Blood C-ABI bridge (`staticlib` + `cdylib` + `cbindgen`-generated `blvm_ffi.h`) over `blvm-consensus` and `blvm-protocol`. It allows any C-ABI-compatible language (**Blood, C, C++, Zig, Go, Swift, Python**, etc.) to consume BTCDecoded's verified consensus and wire-protocol crates **without forking or rewriting them** and with **zero changes to `#[spec_locked]` proofs**.

The domain-agnostic ABI primitives (`abi_core.rs`: `OhBuffer`, `OhStatus`, `ffi_guard`, `oh_abi_version`, thread-local error messages) have zero Bitcoin dependencies and will separately seed **Stent** (a reusable multi-language Rust ↔ C-ABI / Blood integrator).

## Goals for Early Review with the `BTCDecoded` Team

1. **Crate Placement & Naming:** Target dedicated `BTCDecoded/blvm-ffi` repo (`panic = "unwind"` root) with `blvm_` function prefix and `BLVM_` enum prefix.
2. **ABI Surface Feedback:** Review the 21 exported functions (v0.2.0) covering:
   - Core ABI: `blvm_abi_version`, `blvm_buffer_alloc`, `blvm_buffer_free`, `blvm_last_error_len`, `blvm_last_error_copy`, `blvm_abi_selftest_panic`
   - Consensus: `blvm_check_proof_of_work`, `blvm_get_block_subsidy`, `blvm_merkle_root`, `blvm_check_transaction`, `blvm_next_required_bits`, `blvm_median_time_past`, `blvm_collect_tx_outpoints`, `blvm_collect_block_outpoints`, `blvm_verify_tx_inputs`, `blvm_verify_tx_inputs_with_utxos`, `blvm_connect_block`, `blvm_connect_block_with_utxos`, `blvm_calculate_chain_work`, `blvm_should_reorganize`
   - Protocol: `blvm_network_params`, `blvm_validate_message_limits`, `blvm_p2p_checksum`, `blvm_encode_p2p_frame`, `blvm_decode_p2p_frame` *(25 total including callback-free UTXO buffer variants)*
3. **Binary Codec (`ffi/blvm-ffi/CODEC.md`):** Confirm `OutPoint`, `Coin`, batch UTXO lookup callback (`BlvmUtxoLookupBatchFn`), and undo/delta blob format (`BLVM_UNDO_CODEC_VERSION = 1`).
4. **Release Profile Note:** `blvm-ffi` sets `panic = "unwind"` in `[profile.release]` so `std::panic::catch_unwind` blocks panics from unwinding across the C ABI.

## Verification Results (Sprint 1, `x86_64-unknown-linux-gnu`)

| Check | Status | Details |
| :--- | :---: | :--- |
| `cargo test -p blvm-ffi` | Pass | Unit tests + 1,000-iteration deterministic adversarial fuzz-smoke across all entry points |
| C11 strict (`clang -std=c11 -Wall -Wextra -Werror -Wpedantic`) | Pass | Genesis block PoW + `connect_block`, subsidy halvings, Merkle root, chain work/reorg, `verify_tx_inputs` callback errors, P2P round-trip, panic guard, 8-thread stress test |
| ASan + UBSan + LSan (`gcc`) | Pass | Zero address, UB, or leak errors |
| TSan (`gcc`) | Pass | 8 threads × 200 concurrent iterations, zero data races |
| Valgrind (`--leak-check=full --error-exitcode=1`) | Pass | 28,150 allocs / 28,150 frees, **0 bytes leaked**, 0 errors |
| Blood `v0.0.26` smoke test (`blood_smoke`) | Pass | Linked `libblvm_ffi.a`, verified ABI version, alloc/free, panic guard, halvings, Genesis PoW, network params, message limits, frame encode, chain work/reorg |
| Python 3 `ctypes` smoke test (`python_smoke.py`) | Pass | Loaded `libblvm_ffi.so`, verified round-trip encode/decode, params, subsidy, buffer free |
| `cargo-fuzz` harnesses | Ready | Targets under `ffi/blvm-ffi/fuzz/` (`fuzz_consensus`, `fuzz_protocol`, `fuzz_utxo_codec`) |

## Real-World Interop Findings (Blood `v0.0.26` & Transitive Deps)

These Sprint 1 discoveries will also guide the **Stent** toolkit design:
1. **No handle fields in `mut` C out-param structs in Blood:** Blood `v0.0.26` refuses `mut out: OhBuffer` when `OhBuffer.ptr` is typed as `std.ffi.MutPtr<u8>` (to prevent C from forging handles). Using a flat 64-bit scalar view `{ ptr: u64, len: u64, cap: u64 }` matches the exact 24-byte C ABI layout without requiring `std.Unsafe`. For a future `v0.2` ABI (and `Stent`), returning `OhBuffer` by value or exposing opaque handles avoids this altogether.
2. **Explicit `@ptr` on fixed-size pointer params:** In Blood `extern service` signatures, `[u8]` passes `(ptr, size_t)`; single-pointer params like `uint8_t *out_work32_be` must carry `@ptr`.
3. **Blood link paths:** Linux `$ORIGIN` is refused; static/shared libs must live under an in-package path (e.g., `vendor/lib`) or standard system directories.
4. **Linker note from `sha2-asm`:** Linking `libblvm_ffi.a` emits `warning: sha256_x64.o: missing .note.GNU-stack section implies executable stack`. Worth tracking upstream in `sha2-asm` / `blvm-consensus`.
5. **`cbindgen` `enum` constants:** Currently `OhStatus` variants emit unscoped names (`OK`, `INVALID_ARG`, etc.). Before upstreaming to `BTCDecoded`, consider prefixing (`OH_OK` / `BLVM_OK`) to eliminate any collision risk in large C/C++ codebases.

## Next Steps Before Upstream PR

1. Confirm upstream naming prefix (`blvm_*`) and `enum` variant prefixing with the `BTCDecoded` team.
2. Run `arm64` CI verification on GitHub Actions `ubuntu-24.04-arm`.
3. Exercise `oh_connect_block` and `oh_verify_tx_inputs` under real Regtest/Testnet IBD in `orangeheart-node` (Sprint 2+) to finalize batch sizing and error granularity before freezing `v1.0` ABI.
