#define _POSIX_C_SOURCE 200809L

#include <assert.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "blvm_ffi.h"

static const uint8_t MAINNET_GENESIS_BLOCK[285] = {
    0x01, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x3b, 0xa3, 0xed, 0xfd, 0x7a, 0x7b, 0x12, 0xb2,
    0x7a, 0xc7, 0x2c, 0x3e, 0x67, 0x76, 0x8f, 0x61,
    0x7f, 0xc8, 0x1b, 0xc3, 0x88, 0x8a, 0x51, 0x32,
    0x3a, 0x9f, 0xb8, 0xaa, 0x4b, 0x1e, 0x5e, 0x4a,
    0x29, 0xab, 0x5f, 0x49,
    0xff, 0xff, 0x00, 0x1d,
    0x1d, 0xac, 0x2b, 0x7c,
    0x01,
    0x01, 0x00, 0x00, 0x00, 0x01,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0xff, 0xff, 0xff, 0xff, 0x4d, 0x04, 0xff, 0xff,
    0x00, 0x1d, 0x01, 0x04, 0x45, 0x54, 0x68, 0x65,
    0x20, 0x54, 0x69, 0x6d, 0x65, 0x73, 0x20, 0x30,
    0x33, 0x2f, 0x4a, 0x61, 0x6e, 0x2f, 0x32, 0x30,
    0x30, 0x39, 0x20, 0x43, 0x68, 0x61, 0x6e, 0x63,
    0x65, 0x6c, 0x6c, 0x6f, 0x72, 0x20, 0x6f, 0x6e,
    0x20, 0x62, 0x72, 0x69, 0x6e, 0x6b, 0x20, 0x6f,
    0x66, 0x20, 0x73, 0x65, 0x63, 0x6f, 0x6e, 0x64,
    0x20, 0x62, 0x61, 0x69, 0x6c, 0x6f, 0x75, 0x74,
    0x20, 0x66, 0x6f, 0x72, 0x20, 0x62, 0x61, 0x6e,
    0x6b, 0x73, 0xff, 0xff, 0xff, 0xff, 0x01, 0x00,
    0xf2, 0x05, 0x2a, 0x01, 0x00, 0x00, 0x00, 0x43,
    0x41, 0x04, 0x67, 0x8a, 0xfd, 0xb0, 0xfe, 0x55,
    0x48, 0x27, 0x19, 0x67, 0xf1, 0xa6, 0x71, 0x30,
    0xb7, 0x10, 0x5c, 0xd6, 0xa8, 0x28, 0xe0, 0x39,
    0x09, 0xa6, 0x79, 0x62, 0xe0, 0xea, 0x1f, 0x61,
    0xde, 0xb6, 0x49, 0xf6, 0xbc, 0x3f, 0x4c, 0xef,
    0x38, 0xc4, 0xf3, 0x55, 0x04, 0xe5, 0x1e, 0xc1,
    0x12, 0xde, 0x5c, 0x38, 0x4d, 0xf7, 0xba, 0x0b,
    0x8d, 0x57, 0x8a, 0x4c, 0x70, 0x2b, 0x6b, 0xf1,
    0x1d, 0x5f, 0xac, 0x00, 0x00, 0x00, 0x00,
};

static const uint8_t SAMPLE_SPEND_TX[] = {
    0x01, 0x00, 0x00, 0x00,
    0x01,
    0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x00, 0x00, 0x00, 0x00,
    0x00,
    0xff, 0xff, 0xff, 0xff,
    0x01,
    0xe8, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x51,
    0x00, 0x00, 0x00, 0x00,
};

static int32_t mock_lookup_missing(void *ctx, const uint8_t *ops, uint32_t count, struct BlvmBuffer *out) {
    (void)ctx; (void)ops;
    struct BlvmBuffer buf = blvm_buffer_alloc(4u + (uintptr_t)count);
    if (buf.ptr == NULL) return BLVM_CALLBACK_FAILED;
    buf.ptr[0] = (uint8_t)(count & 0xffu);
    buf.ptr[1] = (uint8_t)((count >> 8) & 0xffu);
    buf.ptr[2] = (uint8_t)((count >> 16) & 0xffu);
    buf.ptr[3] = (uint8_t)((count >> 24) & 0xffu);
    *out = buf;
    return BLVM_OK;
}

static int32_t mock_lookup_found_op_true(void *ctx, const uint8_t *ops, uint32_t count, struct BlvmBuffer *out) {
    (void)ctx; (void)ops;
    assert(count == 1);
    struct BlvmBuffer buf = blvm_buffer_alloc(19);
    if (buf.ptr == NULL) return BLVM_CALLBACK_FAILED;
    uint8_t *p = buf.ptr;
    p[0] = 1; p[1] = 0; p[2] = 0; p[3] = 0;
    p[4] = 1;
    p[5] = 20; p[6] = 0; p[7] = 0; p[8] = 0;
    p[9] = 0xdc; p[10] = 0x05; p[11] = 0; p[12] = 0;
    p[13] = 0; p[14] = 0; p[15] = 0; p[16] = 0;
    p[17] = 1;
    p[18] = 0x51;
    *out = buf;
    return BLVM_OK;
}

static int32_t mock_lookup_db_error(void *ctx, const uint8_t *ops, uint32_t count, struct BlvmBuffer *out) {
    (void)ctx; (void)ops; (void)count; (void)out;
    return BLVM_DB_READ_FAILED;
}

static int32_t mock_lookup_error(void *ctx, const uint8_t *ops, uint32_t count, struct BlvmBuffer *out) {
    (void)ctx; (void)ops; (void)count; (void)out;
    return -42;
}

static int32_t mock_lookup_garbage(void *ctx, const uint8_t *ops, uint32_t count, struct BlvmBuffer *out) {
    (void)ctx; (void)ops; (void)count;
    struct BlvmBuffer buf = blvm_buffer_alloc(6);
    buf.ptr[0] = 1; buf.ptr[1] = 0; buf.ptr[2] = 0; buf.ptr[3] = 0;
    buf.ptr[4] = 9;
    buf.ptr[5] = 0;
    *out = buf;
    return BLVM_OK;
}

static void check_last_error_nonempty(void) {
    uintptr_t len = blvm_last_error_len();
    assert(len > 0);
    uint8_t msg[256];
    uintptr_t copied = blvm_last_error_copy(msg, sizeof(msg));
    assert(copied > 0 && copied < sizeof(msg));
    assert(msg[copied] == 0);
}

static void test_abi_core(void) {
    assert(blvm_abi_version() == BLVM_ABI_VERSION_PACKED);

    struct BlvmBuffer empty = { NULL, 0, 0 };
    blvm_buffer_free(empty);

    struct BlvmBuffer buf = blvm_buffer_alloc(64);
    assert(buf.ptr != NULL && buf.len == 64 && buf.cap >= 64);
    memset(buf.ptr, 0xaa, 64);
    blvm_buffer_free(buf);

    int32_t rc = blvm_abi_selftest_panic();
    assert(rc == BLVM_INTERNAL_PANIC);
    check_last_error_nonempty();
    printf("[ok] abi_core\n");
}

static void test_consensus_vectors(void) {
    assert(blvm_get_block_subsidy(0) == 5000000000ULL);
    assert(blvm_get_block_subsidy(209999) == 5000000000ULL);
    assert(blvm_get_block_subsidy(210000) == 2500000000ULL);
    assert(blvm_get_block_subsidy(420000) == 1250000000ULL);
    assert(blvm_get_block_subsidy(840000) == 312500000ULL);
    assert(blvm_get_block_subsidy(6930000) == 0ULL);
    assert(blvm_get_block_subsidy(UINT64_MAX) == 0ULL);

    assert(blvm_check_proof_of_work(MAINNET_GENESIS_BLOCK, 80) == BLVM_OK);
    assert(blvm_last_error_len() == 0);

    uint8_t bad_hdr[80];
    memcpy(bad_hdr, MAINNET_GENESIS_BLOCK, 80);
    bad_hdr[79] ^= 0xff;
    assert(blvm_check_proof_of_work(bad_hdr, 80) == BLVM_CONSENSUS_INVALID);
    check_last_error_nonempty();

    assert(blvm_check_proof_of_work(MAINNET_GENESIS_BLOCK, 79) == BLVM_MALFORMED_INPUT);
    assert(blvm_check_proof_of_work(NULL, 80) == BLVM_INVALID_ARG);

    uint8_t txid[32], root[32];
    for (int i = 0; i < 32; i++) txid[i] = (uint8_t)i;
    assert(blvm_merkle_root(txid, 1, root) == BLVM_OK);
    assert(memcmp(txid, root, 32) == 0);
    assert(blvm_merkle_root(NULL, 0, root) == BLVM_INVALID_ARG);
    assert(blvm_merkle_root(txid, 1, NULL) == BLVM_INVALID_ARG);

    assert(blvm_check_transaction(MAINNET_GENESIS_BLOCK + 81, 204) == BLVM_OK);
    assert(blvm_check_transaction(NULL, 10) == BLVM_INVALID_ARG);
    assert(blvm_check_transaction(MAINNET_GENESIS_BLOCK + 81, 10) == BLVM_MALFORMED_INPUT);

    uint8_t tx_trailing[205];
    memcpy(tx_trailing, MAINNET_GENESIS_BLOCK + 81, 204);
    tx_trailing[204] = 0x00;
    assert(blvm_check_transaction(tx_trailing, 205) == BLVM_MALFORMED_INPUT);

    uint8_t w1[32], w2[32];
    assert(blvm_calculate_chain_work(0x1d00ffffu, w1) == BLVM_OK);
    assert(blvm_calculate_chain_work(0x1c00ffffu, w2) == BLVM_OK);
    assert(blvm_should_reorganize(w1, w2) == 1);
    assert(blvm_should_reorganize(w2, w1) == 0);
    assert(blvm_should_reorganize(w1, w1) == 0);
    assert(blvm_should_reorganize(NULL, w1) == BLVM_INVALID_ARG);

    /* Median-Time-Past & next_required_bits */
    uint64_t mtp = 0;
    assert(blvm_median_time_past(MAINNET_GENESIS_BLOCK, 1, &mtp) == BLVM_OK);
    assert(mtp == 1231006505ULL);

    struct BlvmHeightBitsTime anc = { 0, 0x1d00ffffu, 0, 1231006505ULL };
    uint32_t next_bits = 0;
    assert(blvm_next_required_bits(BLVM_NET_MAINNET, 1, 1231007105ULL, &anc, 1, &next_bits) == BLVM_OK);
    assert(next_bits == 0x1d00ffffu);
    assert(blvm_next_required_bits(BLVM_NET_MAINNET, 1, 1231007105ULL, NULL, 0, &next_bits) == BLVM_INVALID_ARG);

    /* BIP30: collect_block_outpoints must include the genesis coinbase's newly created output! */
    struct BlvmBuffer blk_ops = { NULL, 0, 0 };
    assert(blvm_collect_block_outpoints(MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK), &blk_ops) == BLVM_OK);
    assert(blk_ops.len == 36);
    blvm_buffer_free(blk_ops);

    /* Connect Mainnet Genesis block (height 0): lookup callback returns found=0 for new output (no BIP30 collision) */
    struct BlvmBuffer undo = { NULL, 0, 0 };
    int32_t conn_rc = blvm_connect_block(
        BLVM_NET_MAINNET, MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        NULL, NULL, mock_lookup_missing, 0, 0, 1231006505ULL,
        NULL, 0, NULL, 0, false, &undo
    );
    assert(conn_rc == BLVM_OK);
    assert(undo.ptr != NULL && undo.len >= 5);
    assert(undo.ptr[0] == BLVM_UNDO_CODEC_VERSION);

    /* Round-trip disconnect_block using the exact undo log from connect_block */
    struct BlvmBuffer delta = { NULL, 0, 0 };
    int32_t disc_rc = blvm_disconnect_block(
        MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        undo.ptr, undo.len, 0, &delta
    );
    assert(disc_rc == BLVM_OK);
    assert(delta.ptr != NULL && delta.len >= 5);
    assert(delta.ptr[0] == BLVM_DELTA_CODEC_VERSION);
    blvm_buffer_free(delta);

    /* Malformed undo blob & null output pointer checks */
    uint8_t bad_undo[5] = { 0x99, 0x00, 0x00, 0x00, 0x00 };
    assert(blvm_disconnect_block(
        MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        bad_undo, sizeof(bad_undo), 0, &delta
    ) == BLVM_MALFORMED_INPUT);
    assert(blvm_disconnect_block(
        MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        undo.ptr, undo.len, 0, NULL
    ) == BLVM_INVALID_ARG);
    blvm_buffer_free(undo);

    /* Height > 0 WITHOUT required context must be rejected with BLVM_INVALID_ARG */
    assert(blvm_connect_block(
        BLVM_NET_MAINNET, MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        NULL, NULL, mock_lookup_missing, 1, 0, 0,
        NULL, 0, NULL, 0, false, &undo
    ) == BLVM_INVALID_ARG);

    /* Height > 0 WITH mismatched expected_prev_hash32 must return BLVM_CONSENSUS_INVALID */
    uint8_t wrong_prev[32];
    memset(wrong_prev, 0xaa, 32);
    assert(blvm_connect_block(
        BLVM_NET_MAINNET, MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        wrong_prev, NULL, mock_lookup_missing, 1, 1231006505ULL, 1231006505ULL,
        &anc, 1, NULL, 0, false, &undo
    ) == BLVM_CONSENSUS_INVALID);

    /* Height > 0 WITH missing parent ancestor (height - 1) must return BLVM_CALLBACK_FAILED (never BLVM_CONSENSUS_INVALID) */
    uint8_t zero_prev[32];
    memset(zero_prev, 0x00, 32);
    assert(blvm_connect_block(
        BLVM_NET_MAINNET, MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        zero_prev, NULL, mock_lookup_missing, 1, 1231006505ULL, 1231006505ULL,
        NULL, 0, NULL, 0, false, &undo
    ) == BLVM_CALLBACK_FAILED);

    /* Height == 0 WITH network_time_unix == 0 must return BLVM_INVALID_ARG */
    assert(blvm_connect_block(
        BLVM_NET_MAINNET, MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        NULL, NULL, mock_lookup_missing, 0, 0, 0,
        NULL, 0, NULL, 0, false, &undo
    ) == BLVM_INVALID_ARG);

    /* blvm_verify_tx_inputs with callbacks & distinct DB error */
    uint64_t fee = 0;
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_found_op_true, 200, 1700000000ULL, 1700000000ULL,
        0, &fee
    ) == BLVM_OK);
    assert(fee == 500ULL);

    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_missing, 200, 1700000000ULL, 1700000000ULL,
        0, &fee
    ) == BLVM_MISSING_UTXO);

    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_db_error, 200, 1700000000ULL, 1700000000ULL,
        0, &fee
    ) == BLVM_DB_READ_FAILED);

    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_error, 200, 1700000000ULL, 1700000000ULL,
        0, &fee
    ) == BLVM_CALLBACK_FAILED);

    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_garbage, 200, 1700000000ULL, 1700000000ULL,
        0, &fee
    ) == BLVM_CALLBACK_FAILED);

    printf("[ok] consensus_vectors\n");
}

static void test_protocol_vectors(void) {
    struct BlvmNetworkParams p;
    assert(blvm_network_params(BLVM_NET_MAINNET, &p) == BLVM_OK);
    assert(p.default_port == 8333);
    assert(p.magic[0] == 0xf9 && p.magic[1] == 0xbe && p.magic[2] == 0xb4 && p.magic[3] == 0xd9);
    assert(p.halving_interval == 210000);

    assert(blvm_network_params(BLVM_NET_REGTEST, &p) == BLVM_OK);
    assert(p.default_port == 18444);
    assert(blvm_network_params(99, &p) == BLVM_INVALID_ARG);
    assert(blvm_network_params(BLVM_NET_MAINNET, NULL) == BLVM_INVALID_ARG);

    assert(blvm_validate_message_limits((const uint8_t *)"ping", 4, 8) == BLVM_OK);
    assert(blvm_validate_message_limits((const uint8_t *)"evilcmd", 7, 8) == BLVM_PROTOCOL_INVALID);
    assert(blvm_validate_message_limits((const uint8_t *)"block", 5, 5000000) == BLVM_PROTOCOL_INVALID);

    const uint8_t payload[8] = { 1, 2, 3, 4, 5, 6, 7, 8 };
    struct BlvmBuffer frame = { NULL, 0, 0 };
    assert(blvm_encode_p2p_frame(BLVM_NET_MAINNET, (const uint8_t *)"ping", 4, payload, 8, &frame) == BLVM_OK);
    assert(frame.len == 24 + 8);

    struct BlvmBuffer cmd = { NULL, 0, 0 };
    struct BlvmBuffer dec = { NULL, 0, 0 };
    assert(blvm_decode_p2p_frame(BLVM_NET_MAINNET, frame.ptr, frame.len, &cmd, &dec) == BLVM_OK);
    assert(cmd.len == 4 && memcmp(cmd.ptr, "ping", 4) == 0);
    assert(dec.len == 8 && memcmp(dec.ptr, payload, 8) == 0);
    blvm_buffer_free(cmd);
    blvm_buffer_free(dec);

    assert(blvm_decode_p2p_frame(BLVM_NET_REGTEST, frame.ptr, frame.len, &cmd, &dec) == BLVM_PROTOCOL_INVALID);

    frame.ptr[frame.len - 1] ^= 0x01;
    assert(blvm_decode_p2p_frame(BLVM_NET_MAINNET, frame.ptr, frame.len, &cmd, &dec) == BLVM_PROTOCOL_INVALID);
    blvm_buffer_free(frame);

    uint8_t csum[4];
    assert(blvm_p2p_checksum(NULL, 0, csum) == BLVM_OK);
    assert(csum[0] == 0x5d && csum[1] == 0xf6 && csum[2] == 0xe0 && csum[3] == 0xe2);

    printf("[ok] protocol_vectors\n");
}

static void *worker_fn(void *arg) {
    int id = *(int *)arg;
    for (int i = 0; i < 200; i++) {
        assert(blvm_abi_version() == BLVM_ABI_VERSION_PACKED);
        assert(blvm_get_block_subsidy((uint64_t)(i * 1000)) <= 5000000000ULL);
        assert(blvm_check_proof_of_work(MAINNET_GENESIS_BLOCK, 80) == BLVM_OK);
        if ((i + id) % 7 == 0) {
            assert(blvm_abi_selftest_panic() == BLVM_INTERNAL_PANIC);
            assert(blvm_last_error_len() > 0);
        }
        uint8_t payload[4] = { (uint8_t)id, (uint8_t)i, 0xaa, 0x55 };
        struct BlvmBuffer frame = { NULL, 0, 0 };
        struct BlvmBuffer cmd = { NULL, 0, 0 };
        struct BlvmBuffer dec = { NULL, 0, 0 };
        assert(blvm_encode_p2p_frame(BLVM_NET_TESTNET3, (const uint8_t *)"pong", 4, payload, 4, &frame) == BLVM_OK);
        assert(blvm_decode_p2p_frame(BLVM_NET_TESTNET3, frame.ptr, frame.len, &cmd, &dec) == BLVM_OK);
        assert(dec.len == 4 && memcmp(dec.ptr, payload, 4) == 0);
        blvm_buffer_free(frame);
        blvm_buffer_free(cmd);
        blvm_buffer_free(dec);
    }
    return NULL;
}

static void test_concurrency(void) {
    enum { NTHREADS = 8 };
    pthread_t threads[NTHREADS];
    int ids[NTHREADS];
    for (int i = 0; i < NTHREADS; i++) {
        ids[i] = i;
        assert(pthread_create(&threads[i], NULL, worker_fn, &ids[i]) == 0);
    }
    for (int i = 0; i < NTHREADS; i++) {
        assert(pthread_join(threads[i], NULL) == 0);
    }
    printf("[ok] concurrency (%d threads x 200 iters)\n", NTHREADS);
}

int main(void) {
    test_abi_core();
    test_consensus_vectors();
    test_protocol_vectors();
    test_concurrency();
    printf("ALL blvm-ffi C HARNESS TESTS PASSED\n");
    return 0;
}
