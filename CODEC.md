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

## Batch UTXO Lookup Callback (`OhUtxoLookupBatchFn`)
- **Request (`outpoints_ptr`, `outpoint_count`):** `outpoint_count` contiguous 36-byte `OutPoint` records (deduplicated by `blvm-ffi`).
- **Response (`*out_coins_buf`, allocated via `oh_buffer_alloc`):**
  - `count: u32le` (must equal `outpoint_count`)
  - `count` entries in the **same order** as the request, each:
    - `found: u8` (`0` = missing, `1` = present)
    - if `found == 1`: `Coin`
  - No trailing bytes permitted.
- **Ownership:** Caller allocates `*out_coins_buf` via `oh_buffer_alloc` and returns `0` (`OK`). `blvm-ffi` always frees `*out_coins_buf` before returning.

## Undo / Delta Blob (`oh_connect_block` → `out_undo_buf`)
| Field | Encoding | Notes |
| :--- | :--- | :--- |
| `version` | `u8` | `0x01` (`UNDO_CODEC_VERSION`) |
| `entry_count` | `u32le` | Number of `UndoEntry` records |
| `entries[entry_count]` | variable | Each: `outpoint[36] \|\| flags: u8 \|\| [prev_coin] \|\| [new_coin]` |

`flags`:
- `bit 0` (`0x01`, `UNDO_FLAG_HAS_PREV`): `previous_utxo` `Coin` follows (spent coin; restore on reorg).
- `bit 1` (`0x02`, `UNDO_FLAG_HAS_NEW`): `new_utxo` `Coin` follows (created coin; remove on reorg).

Wait: both bits may be set for intra-block or overwritten (BIP30) entries, preserving lossless forward and backward transitions.
