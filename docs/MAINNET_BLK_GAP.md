# Mainnet blk gap

Recorded 2026-12-31.

A bounded mainnet prefix through block 100 needs a local Core mainnet `blk` file with magic `f9beb4d9`. No such file was found on this host. Hashcover stores use BLVM magic `424c5646`. Vendored Core fixtures are XOR-masked regtest (`fabfb5da` after XOR).

This gap blocks a mainnet-ready claim. It does not block ABI `0.4.0` or the `1.0` freeze.

Do not dest. Do not download a full IBD dest for this plan.
