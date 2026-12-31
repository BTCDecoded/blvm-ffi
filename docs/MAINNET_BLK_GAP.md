# Mainnet prefix

Recorded 2026-12-31. Closed the same day.

A bounded mainnet prefix through block 100 needs Core-format blocks with magic `f9beb4d9`. No live Core mainnet datadir was on this host. Hashcover stores use BLVM magic `424c5646`. The vendored Core regtest fixture is XOR-masked (`fabfb5da` after XOR).

The prefix now uses `tests/fixtures/core-mainnet-100/`: raw mainnet blocks `0..=100` fetched from blockstream.info, each header hash checked locally, then assembled as an unmasked Core `blk00000.dat`. Genesis is `000000000019d6689c085ae165831e934ff763ae46a2a6c172b3f1b60a8ce26f`. Block 100 is `000000007bc154e0fa7ea32218a72fe2c1bb9f86cf8c9ebf9a715ed27fdb229a`. Those 101 blocks are coinbase-only. Spendable `utxo_count` after connect is 100.

`tests/replay_mainnet_100.rs` connects and disconnects that prefix through the C ABI and matches consensus `connect_block`. `tests/foreign_ibd/sync_mainnet.c` does the same C-only soak.

This prefix cannot prove BIP30 skip. Mainnet skip starts at height `227_932`.

Do not dest. Do not download a full IBD dest for this plan.
