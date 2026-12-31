# `blvm-ffi` Binary Codec Specification (`v1`)

All integers are **little-endian** unless suffixed with `_be`.

## `OutPoint` (36 bytes fixed)
| Offset | Size | Field |
| ---: | ---: | :--- |
| 0 | 32 | `hash` (internal byte order) |
| 32 | 4 | `index` (`u32le`) |

## `Coin` (`UTXO`, variable length)
| Field | Encoding | Notes |
| :--- | :--- | :--- |
| `height_and_coinbase` | `u32le` | `(height << 1) \| (is_coinbase ? 1 : 0)` (max height: `2^31 - 1`) |
| `value_sats` | `i64le` | Output value in satoshis |
| `script_len` | Bitcoin varint | Max `4_000_000` bytes |
| `script_pubkey` | `[u8; script_len]` | Raw locking script bytes |

## Batch UTXO Lookup Callback (`BlvmUtxoLookupBatchFn`)
- **Request (`outpoints_ptr`, `outpoint_count`):** `outpoint_count` contiguous 36-byte `OutPoint` records (deduplicated by `blvm-ffi`).
- **Response (`*out_coins_buf`, allocated via `blvm_buffer_alloc`):**
  - `count: u32le` (must equal `outpoint_count`)
  - `count` entries in the **same order** as the request, each:
    - `found: u8` (`0` = missing, `1` = present)
    - if `found == 1`: `Coin`
  - No trailing bytes permitted.
- **Ownership:** Caller allocates `*out_coins_buf` via `blvm_buffer_alloc` and returns `BLVM_OK` (`0`), `BLVM_DB_READ_FAILED` (`-8`) on storage read error, or another negative `BlvmStatus`. `blvm-ffi` always frees `*out_coins_buf` before returning.

Connect looks up spent inputs and newly created outputs. A missing spent input is `BLVM_MISSING_UTXO`. A missing new-output lookup is a normal miss used for BIP30.

## Undo Blob (`blvm_connect_block*` → `out_undo_buf`)
| Field | Encoding | Notes |
| :--- | :--- | :--- |
| `version` | `u8` | `0x01` (`BLVM_UNDO_CODEC_VERSION`) |
| `entry_count` | `u32le` | Number of `UndoEntry` records |
| `entries[entry_count]` | variable | Each: `outpoint[36] \|\| flags: u8 \|\| [prev_coin] \|\| [new_coin]` |

`flags`:
- `bit 0` (`0x01`, `BLVM_UNDO_FLAG_HAS_PREV`): `previous_utxo` `Coin` follows (spent coin; restore on reorg).
- `bit 1` (`0x02`, `BLVM_UNDO_FLAG_HAS_NEW`): `new_utxo` `Coin` follows (created coin; remove on reorg).

Both bits may be set for intra-block or overwritten (BIP30) entries, preserving lossless forward and backward transitions.

Genesis connect currently returns an empty undo log (`entry_count = 0`) because the genesis coinbase is unspendable.

## Connect Delta Blob (`blvm_connect_block*` → `out_delta_buf`)
Same layout as the disconnect delta. After a successful connect, each named outpoint is restored if it is present in the post-connect set and removed otherwise. The entry count matches the undo log.

## Disconnect Delta Blob (`blvm_disconnect_block` → `out_delta_buf`)
| Field | Encoding | Notes |
| :--- | :--- | :--- |
| `version` | `u8` | `0x01` (`BLVM_DELTA_CODEC_VERSION`) |
| `entry_count` | `u32le` | Number of unique affected `OutPoint` records |
| `entries[entry_count]` | variable | Each: `outpoint[36] \|\| action: u8 \|\| [coin]` |

`action`:
- `0x00` (`BLVM_DELTA_ACTION_REMOVE`): Delete `outpoint` from the UTXO set.
- `0x01` (`BLVM_DELTA_ACTION_RESTORE`): Insert/overwrite `outpoint` with the following `Coin`.

Disconnect rejects an undo log whose outpoints do not match the block's spends and creates.
