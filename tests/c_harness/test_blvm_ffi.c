#define _POSIX_C_SOURCE 200809L

#include <assert.h>
#include <pthread.h>
#include <stdbool.h>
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

static const uint8_t MAINNET_GENESIS_HASH[32] = {
    0x6f, 0xe2, 0x8c, 0x0a, 0xb6, 0xf1, 0xb3, 0x72, 0xc1, 0xa6, 0xa2, 0x46,
    0xae, 0x63, 0xf7, 0x4f, 0x93, 0x1e, 0x83, 0x65, 0xe1, 0x5a, 0x08, 0x9c,
    0x68, 0xd6, 0x19, 0x00, 0x00, 0x00, 0x00, 0x00,
};

static const uint8_t MAINNET_GENESIS_TXID[32] = {
    0x3b, 0xa3, 0xed, 0xfd, 0x7a, 0x7b, 0x12, 0xb2, 0x7a, 0xc7, 0x2c, 0x3e,
    0x67, 0x76, 0x8f, 0x61, 0x7f, 0xc8, 0x1b, 0xc3, 0x88, 0x8a, 0x51, 0x32,
    0x3a, 0x9f, 0xb8, 0xaa, 0x4b, 0x1e, 0x5e, 0x4a,
};

static const uint8_t REGTEST_GENESIS_HASH[32] = {
    0x06, 0x22, 0x6e, 0x46, 0x11, 0x1a, 0x0b, 0x59, 0xca, 0xaf, 0x12, 0x60,
    0x43, 0xeb, 0x5b, 0xbf, 0x28, 0xc3, 0x4f, 0x3a, 0x5e, 0x33, 0x2a, 0x1f,
    0xc7, 0xb2, 0xb7, 0x3c, 0xf1, 0x88, 0x91, 0x0f,
};

static const uint8_t REGTEST_SPEND_BLOCK[205] = {
    0x04, 0x00, 0x00, 0x00, 0x06, 0x22, 0x6e, 0x46, 0x11, 0x1a, 0x0b, 0x59,
    0xca, 0xaf, 0x12, 0x60, 0x43, 0xeb, 0x5b, 0xbf, 0x28, 0xc3, 0x4f, 0x3a,
    0x5e, 0x33, 0x2a, 0x1f, 0xc7, 0xb2, 0xb7, 0x3c, 0xf1, 0x88, 0x91, 0x0f,
    0x77, 0xd3, 0x27, 0xfe, 0x6b, 0x6e, 0x3b, 0x22, 0xe1, 0x14, 0xb9, 0x75,
    0x05, 0xe6, 0x68, 0xec, 0xd1, 0x1a, 0xc0, 0x20, 0x7b, 0x07, 0x7c, 0x72,
    0x2e, 0xa4, 0xd7, 0xd2, 0xbf, 0xe3, 0x18, 0xbd, 0x32, 0xe8, 0x49, 0x4d,
    0xff, 0xff, 0x7f, 0x20, 0x02, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00,
    0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff,
    0xff, 0xff, 0x02, 0x51, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01, 0xf4, 0xf3,
    0x05, 0x2a, 0x01, 0x00, 0x00, 0x00, 0x01, 0x51, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x01, 0xe8,
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x51, 0x00, 0x00, 0x00,
    0x00,
};

static const uint8_t BIP68_TIME_TX[61] = {
    0x02, 0x00, 0x00, 0x00, 0x01, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x40, 0x00, 0x01, 0xe8,
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x51, 0x00, 0x00, 0x00,
    0x00,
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

static int32_t mock_lookup_script_byte(uint8_t script_byte, const uint8_t *ops, uint32_t count, struct BlvmBuffer *out) {
    size_t len = 4;
    for (uint32_t i = 0; i < count; i++) {
        const uint8_t *op = ops + (size_t)i * 36u;
        int match = 1;
        for (int j = 0; j < 32; j++) {
            if (op[j] != 0x11) { match = 0; break; }
        }
        if (match && op[32] == 0 && op[33] == 0 && op[34] == 0 && op[35] == 0) {
            len += 1 + 14;
        } else {
            len += 1;
        }
    }
    struct BlvmBuffer buf = blvm_buffer_alloc(len);
    if (buf.ptr == NULL) return BLVM_CALLBACK_FAILED;
    uint8_t *p = buf.ptr;
    p[0] = (uint8_t)(count & 0xffu);
    p[1] = (uint8_t)((count >> 8) & 0xffu);
    p[2] = (uint8_t)((count >> 16) & 0xffu);
    p[3] = (uint8_t)((count >> 24) & 0xffu);
    size_t off = 4;
    for (uint32_t i = 0; i < count; i++) {
        const uint8_t *op = ops + (size_t)i * 36u;
        int match = 1;
        for (int j = 0; j < 32; j++) {
            if (op[j] != 0x11) { match = 0; break; }
        }
        if (match && op[32] == 0 && op[33] == 0 && op[34] == 0 && op[35] == 0) {
            p[off++] = 1;
            /* height 10, not coinbase: packed = 20 */
            p[off++] = 20; p[off++] = 0; p[off++] = 0; p[off++] = 0;
            p[off++] = 0xdc; p[off++] = 0x05; p[off++] = 0; p[off++] = 0;
            p[off++] = 0; p[off++] = 0; p[off++] = 0; p[off++] = 0;
            p[off++] = 1;
            p[off++] = script_byte;
        } else {
            p[off++] = 0;
        }
    }
    buf.len = off;
    *out = buf;
    return BLVM_OK;
}

static int32_t mock_lookup_batch_op_true(void *ctx, const uint8_t *ops, uint32_t count, struct BlvmBuffer *out) {
    (void)ctx;
    return mock_lookup_script_byte(0x51, ops, count, out);
}

static int32_t mock_lookup_batch_op_false(void *ctx, const uint8_t *ops, uint32_t count, struct BlvmBuffer *out) {
    (void)ctx;
    return mock_lookup_script_byte(0x00, ops, count, out);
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
    struct BlvmBuffer connect_delta = { NULL, 0, 0 };
    int32_t conn_rc = blvm_connect_block(
        BLVM_NET_MAINNET, MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        NULL, NULL, mock_lookup_missing, 0, 0, 1231006505ULL,
        NULL, 0, NULL, 0, NULL, false, &undo, &connect_delta
    );
    assert(conn_rc == BLVM_OK);
    assert(undo.ptr != NULL && undo.len >= 5);
    assert(undo.ptr[0] == BLVM_UNDO_CODEC_VERSION);
    assert(connect_delta.ptr != NULL && connect_delta.len >= 5);
    assert(connect_delta.ptr[0] == BLVM_DELTA_CODEC_VERSION);
    /* Genesis coinbase is unspendable, so undo and connect delta are both empty. */
    assert(undo.len == 5 && connect_delta.len == 5);
    assert(undo.ptr[1] == 0 && undo.ptr[2] == 0 && undo.ptr[3] == 0 && undo.ptr[4] == 0);
    assert(connect_delta.ptr[1] == 0 && connect_delta.ptr[2] == 0 &&
           connect_delta.ptr[3] == 0 && connect_delta.ptr[4] == 0);
    blvm_buffer_free(connect_delta);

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
        NULL, 0, NULL, 0, NULL, false, &undo, &connect_delta
    ) == BLVM_INVALID_ARG);

    /* Height > 0 WITH mismatched expected_prev_hash32 must return BLVM_CONSENSUS_INVALID */
    uint8_t wrong_prev[32];
    memset(wrong_prev, 0xaa, 32);
    assert(blvm_connect_block(
        BLVM_NET_MAINNET, MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        wrong_prev, NULL, mock_lookup_missing, 1, 1231006505ULL, 1231006505ULL,
        &anc, 1, NULL, 0, NULL, false, &undo, &connect_delta
    ) == BLVM_CONSENSUS_INVALID);

    /* Height > 0 WITH missing parent ancestor (height - 1) must return BLVM_CALLBACK_FAILED (never BLVM_CONSENSUS_INVALID) */
    uint8_t zero_prev[32];
    memset(zero_prev, 0x00, 32);
    assert(blvm_connect_block(
        BLVM_NET_MAINNET, MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        zero_prev, NULL, mock_lookup_missing, 1, 1231006505ULL, 1231006505ULL,
        NULL, 0, NULL, 0, NULL, false, &undo, &connect_delta
    ) == BLVM_CALLBACK_FAILED);

    /* Height == 0 WITH network_time_unix == 0 must return BLVM_INVALID_ARG */
    assert(blvm_connect_block(
        BLVM_NET_MAINNET, MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        NULL, NULL, mock_lookup_missing, 0, 0, 0,
        NULL, 0, NULL, 0, NULL, false, &undo, &connect_delta
    ) == BLVM_INVALID_ARG);

    /* blvm_verify_tx_inputs with callbacks & distinct DB error */
    uint64_t fee = 0;
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_found_op_true, 200, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_OK);
    assert(fee == 500ULL);

    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_missing, 200, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_MISSING_UTXO);

    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_db_error, 200, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_DB_READ_FAILED);

    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_error, 200, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_CALLBACK_FAILED);

    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_garbage, 200, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_CALLBACK_FAILED);

    /* Trailing block byte fails connect, collect, and disconnect. */
    uint8_t genesis_trailing[286];
    memcpy(genesis_trailing, MAINNET_GENESIS_BLOCK, 285);
    genesis_trailing[285] = 0x00;
    assert(blvm_collect_block_outpoints(genesis_trailing, 286, &blk_ops) == BLVM_MALFORMED_INPUT);
    assert(blvm_connect_block(
        BLVM_NET_MAINNET, genesis_trailing, 286,
        NULL, NULL, mock_lookup_missing, 0, 0, 1231006505ULL,
        NULL, 0, NULL, 0, NULL, false, &undo, &connect_delta
    ) == BLVM_MALFORMED_INPUT);
    {
        uint8_t dummy_undo[5] = { BLVM_UNDO_CODEC_VERSION, 0, 0, 0, 0 };
        assert(blvm_disconnect_block(
            genesis_trailing, 286, dummy_undo, sizeof(dummy_undo), 0, &delta
        ) == BLVM_MALFORMED_INPUT);
    }

    /* flags = 0 runs scripts. OP_FALSE coin with empty scriptSig is invalid. */
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_batch_op_false, 200, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_CONSENSUS_INVALID);
    /* Same spend with inputs-only may succeed if inputs and fees pass. */
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_batch_op_false, 200, 1700000000ULL, 1700000000ULL,
        NULL, 0, BLVM_VERIFY_FLAG_INPUTS_ONLY, &fee
    ) == BLVM_OK);

    /* Verify with tip_height > 0 and mtp_unix = 0 is BLVM_INVALID_ARG. */
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        NULL, mock_lookup_found_op_true, 200, 0, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_INVALID_ARG);

    /* Time-based BIP68 without prev_mtps fails. */
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, BIP68_TIME_TX, sizeof(BIP68_TIME_TX),
        NULL, mock_lookup_batch_op_true, 200, 1700000000ULL, 1700001000ULL,
        NULL, 0, BLVM_VERIFY_FLAG_INPUTS_ONLY, &fee
    ) == BLVM_CONSENSUS_INVALID);
    struct BlvmHeightMtp coin_mtp = { 10, 1699990000ULL };
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, BIP68_TIME_TX, sizeof(BIP68_TIME_TX),
        NULL, mock_lookup_batch_op_true, 200, 1700000000ULL, 1700001000ULL,
        &coin_mtp, 1, BLVM_VERIFY_FLAG_INPUTS_ONLY, &fee
    ) == BLVM_OK);

    /* Hash helpers. */
    uint8_t hash32[32];
    uint8_t zeros32[32];
    memset(zeros32, 0, 32);
    assert(blvm_block_header_hash(MAINNET_GENESIS_BLOCK, 80, hash32) == BLVM_OK);
    assert(memcmp(hash32, MAINNET_GENESIS_HASH, 32) == 0);
    assert(blvm_tx_id(MAINNET_GENESIS_BLOCK + 81, 204, hash32) == BLVM_OK);
    assert(memcmp(hash32, MAINNET_GENESIS_TXID, 32) == 0);
    assert(blvm_wtx_id(MAINNET_GENESIS_BLOCK + 81, 204, hash32) == BLVM_OK);
    assert(memcmp(hash32, zeros32, 32) == 0);

    /* Parent hash helper. */
    uint8_t child_hdr[80];
    memcpy(child_hdr, MAINNET_GENESIS_BLOCK, 80);
    memcpy(child_hdr + 4, MAINNET_GENESIS_HASH, 32);
    assert(blvm_validate_prev_block_hash(child_hdr, 80, MAINNET_GENESIS_BLOCK, 80) == BLVM_OK);
    child_hdr[4] ^= 0xff;
    assert(blvm_validate_prev_block_hash(child_hdr, 80, MAINNET_GENESIS_BLOCK, 80) == BLVM_CONSENSUS_INVALID);

    /* Header helper: genesis accepted; timestamp equal to MTP at height > 0 rejected. */
    assert(blvm_validate_block_header(
        BLVM_NET_MAINNET, MAINNET_GENESIS_BLOCK, 80, 0, 0, 1231006505ULL, NULL, 0
    ) == BLVM_OK);
    uint8_t later_hdr[80];
    memcpy(later_hdr, MAINNET_GENESIS_BLOCK, 80);
    /* Force timestamp equal to MTP; PoW may also fail, but MTP equality is enough to reject. */
    later_hdr[68] = (uint8_t)(1231006505ULL & 0xff);
    later_hdr[69] = (uint8_t)((1231006505ULL >> 8) & 0xff);
    later_hdr[70] = (uint8_t)((1231006505ULL >> 16) & 0xff);
    later_hdr[71] = (uint8_t)((1231006505ULL >> 24) & 0xff);
    assert(blvm_validate_block_header(
        BLVM_NET_MAINNET, later_hdr, 80, 1, 1231006505ULL, 1231007105ULL, &anc, 1
    ) == BLVM_CONSENSUS_INVALID);
    /* Height > 0 header that is strictly later than MTP, with PoW and bits. */
    struct BlvmHeightBitsTime reg_hdr_anc = { 0, 0x207fffffu, 0, 1296688602ULL };
    assert(blvm_validate_block_header(
        BLVM_NET_REGTEST, REGTEST_SPEND_BLOCK, 80, 1, 1296688602ULL, 1296689202ULL,
        &reg_hdr_anc, 1
    ) == BLVM_OK);

    /* Height > 0 real spend succeeds with the coin present. */
    struct BlvmHeightBitsTime reg_anc = { 0, 0x207fffffu, 0, 1296688602ULL };
    struct BlvmBuffer spend_undo = { NULL, 0, 0 };
    struct BlvmBuffer spend_delta = { NULL, 0, 0 };
    int32_t spend_rc = blvm_connect_block(
        BLVM_NET_REGTEST, REGTEST_SPEND_BLOCK, sizeof(REGTEST_SPEND_BLOCK),
        REGTEST_GENESIS_HASH, NULL, mock_lookup_batch_op_true, 1, 1296688602ULL, 1296689202ULL,
        &reg_anc, 1, NULL, 0, NULL, false, &spend_undo, &spend_delta
    );
    if (spend_rc != BLVM_OK) {
        fprintf(stderr, "spend connect failed: %d\n", spend_rc);
        uint8_t msg[256];
        blvm_last_error_copy(msg, sizeof(msg));
        fprintf(stderr, "%s\n", msg);
    }
    assert(spend_rc == BLVM_OK);
    assert(spend_undo.ptr[0] == BLVM_UNDO_CODEC_VERSION);
    assert(spend_delta.ptr[0] == BLVM_DELTA_CODEC_VERSION);
    /* Connect delta names the same outpoints as the undo log. */
    {
        uint32_t undo_count = (uint32_t)spend_undo.ptr[1] | ((uint32_t)spend_undo.ptr[2] << 8) |
                              ((uint32_t)spend_undo.ptr[3] << 16) | ((uint32_t)spend_undo.ptr[4] << 24);
        uint32_t delta_count = (uint32_t)spend_delta.ptr[1] | ((uint32_t)spend_delta.ptr[2] << 8) |
                               ((uint32_t)spend_delta.ptr[3] << 16) | ((uint32_t)spend_delta.ptr[4] << 24);
        assert(undo_count > 0);
        assert(delta_count == undo_count);
    }
    /* Missing spent coin is BLVM_MISSING_UTXO. */
    assert(blvm_connect_block(
        BLVM_NET_REGTEST, REGTEST_SPEND_BLOCK, sizeof(REGTEST_SPEND_BLOCK),
        REGTEST_GENESIS_HASH, NULL, mock_lookup_missing, 1, 1296688602ULL, 1296689202ULL,
        &reg_anc, 1, NULL, 0, NULL, false, &undo, &connect_delta
    ) == BLVM_MISSING_UTXO);
    /* Disconnect with an undo log from a different block fails. */
    assert(blvm_disconnect_block(
        MAINNET_GENESIS_BLOCK, sizeof(MAINNET_GENESIS_BLOCK),
        spend_undo.ptr, spend_undo.len, 0, &delta
    ) != BLVM_OK);
    assert(blvm_disconnect_block(
        REGTEST_SPEND_BLOCK, sizeof(REGTEST_SPEND_BLOCK),
        spend_undo.ptr, spend_undo.len, 1, &delta
    ) == BLVM_OK);
    blvm_buffer_free(delta);
    blvm_buffer_free(spend_undo);
    blvm_buffer_free(spend_delta);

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
    assert(blvm_encode_p2p_frame(BLVM_NET_MAINNET, (const uint8_t *)"evilcmd", 7, payload, 8, &frame) == BLVM_PROTOCOL_INVALID);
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

static uint8_t *read_file(const char *path, size_t *len_out) {
    FILE *f = fopen(path, "rb");
    if (f == NULL) {
        fprintf(stderr, "open %s failed\n", path);
        return NULL;
    }
    if (fseek(f, 0, SEEK_END) != 0) {
        fclose(f);
        return NULL;
    }
    long n = ftell(f);
    if (n < 0) {
        fclose(f);
        return NULL;
    }
    rewind(f);
    uint8_t *buf = (uint8_t *)malloc((size_t)n);
    if (buf == NULL) {
        fclose(f);
        return NULL;
    }
    if (fread(buf, 1, (size_t)n, f) != (size_t)n) {
        free(buf);
        fclose(f);
        return NULL;
    }
    fclose(f);
    *len_out = (size_t)n;
    return buf;
}

static uint8_t *read_fixture(const char *rel, size_t *len_out) {
    char path[512];
    snprintf(path, sizeof(path), "../fixtures/%s", rel);
    uint8_t *buf = read_file(path, len_out);
    if (buf != NULL) {
        return buf;
    }
    snprintf(path, sizeof(path), "tests/fixtures/%s", rel);
    return read_file(path, len_out);
}

static int hex_nibble(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

static void hex_decode32(const char *hex, uint8_t out[32]) {
    for (int i = 0; i < 32; i++) {
        int hi = hex_nibble(hex[i * 2]);
        int lo = hex_nibble(hex[i * 2 + 1]);
        assert(hi >= 0 && lo >= 0);
        out[i] = (uint8_t)((hi << 4) | lo);
    }
}

struct CoinMatch {
    uint8_t hash[32];
    uint32_t index;
    uint32_t packed_height;
    int64_t value;
    const uint8_t *script;
    uint8_t script_len;
};

static int32_t lookup_one_coin(void *ctx, const uint8_t *ops, uint32_t count, struct BlvmBuffer *out) {
    const struct CoinMatch *coin = (const struct CoinMatch *)ctx;
    size_t len = 4;
    for (uint32_t i = 0; i < count; i++) {
        const uint8_t *op = ops + (size_t)i * 36u;
        int match = memcmp(op, coin->hash, 32) == 0 &&
                    op[32] == (uint8_t)(coin->index & 0xffu) &&
                    op[33] == (uint8_t)((coin->index >> 8) & 0xffu) &&
                    op[34] == (uint8_t)((coin->index >> 16) & 0xffu) &&
                    op[35] == (uint8_t)((coin->index >> 24) & 0xffu);
        len += match ? (1u + 4u + 8u + 1u + coin->script_len) : 1u;
    }
    struct BlvmBuffer buf = blvm_buffer_alloc(len);
    if (buf.ptr == NULL) return BLVM_CALLBACK_FAILED;
    uint8_t *p = buf.ptr;
    p[0] = (uint8_t)(count & 0xffu);
    p[1] = (uint8_t)((count >> 8) & 0xffu);
    p[2] = (uint8_t)((count >> 16) & 0xffu);
    p[3] = (uint8_t)((count >> 24) & 0xffu);
    size_t off = 4;
    for (uint32_t i = 0; i < count; i++) {
        const uint8_t *op = ops + (size_t)i * 36u;
        int match = memcmp(op, coin->hash, 32) == 0 &&
                    op[32] == (uint8_t)(coin->index & 0xffu) &&
                    op[33] == (uint8_t)((coin->index >> 8) & 0xffu) &&
                    op[34] == (uint8_t)((coin->index >> 16) & 0xffu) &&
                    op[35] == (uint8_t)((coin->index >> 24) & 0xffu);
        if (!match) {
            p[off++] = 0;
            continue;
        }
        p[off++] = 1;
        p[off++] = (uint8_t)(coin->packed_height & 0xffu);
        p[off++] = (uint8_t)((coin->packed_height >> 8) & 0xffu);
        p[off++] = (uint8_t)((coin->packed_height >> 16) & 0xffu);
        p[off++] = (uint8_t)((coin->packed_height >> 24) & 0xffu);
        uint64_t v = (uint64_t)coin->value;
        for (int b = 0; b < 8; b++) {
            p[off++] = (uint8_t)((v >> (8 * b)) & 0xffu);
        }
        p[off++] = coin->script_len;
        memcpy(p + off, coin->script, coin->script_len);
        off += coin->script_len;
    }
    buf.len = off;
    *out = buf;
    return BLVM_OK;
}

static void test_inclusion_height_and_scripts(void) {
    uint8_t op_true = 0x51;
    uint8_t spend_hash[32];
    memset(spend_hash, 0x11, 32);
    struct CoinMatch mature = {
        .index = 0,
        .packed_height = (1u << 1) | 1u,
        .value = 1500,
        .script = &op_true,
        .script_len = 1,
    };
    memcpy(mature.hash, spend_hash, 32);

    uint64_t fee = 0;
    /* Coinbase created at H=1. Inclusion H+99=100 fails maturity. */
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        &mature, lookup_one_coin, 100, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_CONSENSUS_INVALID);
    /* Inclusion H+100=101 succeeds. */
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        &mature, lookup_one_coin, 101, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_OK);
    /* Mixup: current tip is 100. Passing tip fails the spend node would accept. */
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        &mature, lookup_one_coin, 100, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_CONSENSUS_INVALID);
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX),
        &mature, lookup_one_coin, 101, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_OK);

    uint8_t lock_tx[sizeof(SAMPLE_SPEND_TX)];
    memcpy(lock_tx, SAMPLE_SPEND_TX, sizeof(SAMPLE_SPEND_TX));
    /* Non-final sequence. SEQUENCE_FINAL would ignore locktime. */
    lock_tx[42] = 0xfe;
    lock_tx[43] = 0xff;
    lock_tx[44] = 0xff;
    lock_tx[45] = 0xff;
    /* Height locktime equals current tip T=200. */
    lock_tx[57] = 200;
    lock_tx[58] = 0;
    lock_tx[59] = 0;
    lock_tx[60] = 0;
    struct CoinMatch aged = mature;
    aged.packed_height = (10u << 1);
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, lock_tx, sizeof(lock_tx),
        &aged, lookup_one_coin, 200, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_CONSENSUS_INVALID);
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, lock_tx, sizeof(lock_tx),
        &aged, lookup_one_coin, 201, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_OK);

    size_t signed_len = 0, bad_len = 0, wit_len = 0;
    uint8_t *signed_tx = read_fixture("script-vectors/p2pkh_signed.bin", &signed_len);
    uint8_t *bad_tx = read_fixture("script-vectors/p2pkh_bad_sig.bin", &bad_len);
    uint8_t *wit_tx = read_fixture("script-vectors/witness_tx.bin", &wit_len);
    assert(signed_tx && bad_tx && wit_tx);

    uint8_t p2pkh_script[25] = {
        0x76, 0xa9, 0x14,
        0x75, 0x1e, 0x76, 0xe8, 0x19, 0x91, 0x96, 0xd4, 0x54,
        0x94, 0x1c, 0x45, 0xd1, 0xb3, 0xa3, 0x23, 0xf1, 0x43,
        0x3b, 0xd6, 0x88, 0xac,
    };
    struct CoinMatch p2pkh = {
        .index = 0,
        .packed_height = (10u << 1),
        .value = 100000,
        .script = p2pkh_script,
        .script_len = 25,
    };
    memset(p2pkh.hash, 0x42, 32);
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, signed_tx, signed_len,
        &p2pkh, lookup_one_coin, 200, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_OK);
    assert(blvm_verify_tx_inputs(
        BLVM_NET_REGTEST, bad_tx, bad_len,
        &p2pkh, lookup_one_coin, 200, 1700000000ULL, 1700000000ULL,
        NULL, 0, 0, &fee
    ) == BLVM_CONSENSUS_INVALID);

    uint8_t txid[32], wtxid[32];
    assert(blvm_tx_id(wit_tx, wit_len, txid) == BLVM_OK);
    assert(blvm_wtx_id(wit_tx, wit_len, wtxid) == BLVM_OK);
    assert(memcmp(txid, wtxid, 32) != 0);

    free(signed_tx);
    free(bad_tx);
    free(wit_tx);
    printf("[ok] inclusion_height_and_scripts\n");
}

static void test_bip34_helpers(void) {
    static const uint8_t MAINNET_BIP34[32] = {
        0xb8, 0x08, 0x08, 0x9c, 0x75, 0x6a, 0xdd, 0x15, 0x91, 0xb1, 0xd1, 0x7b,
        0xab, 0x44, 0xbb, 0xa3, 0xfe, 0xd9, 0xe0, 0x2f, 0x94, 0x2a, 0xb4, 0x89,
        0x4b, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    };
    bool known = false;
    assert(blvm_is_known_bip34_block(BLVM_NET_MAINNET, 227931, MAINNET_BIP34, &known) == BLVM_OK);
    assert(known);
    uint8_t zero[32];
    memset(zero, 0, 32);
    assert(blvm_is_known_bip34_block(BLVM_NET_MAINNET, 227931, zero, &known) == BLVM_OK);
    assert(!known);

    bool skip = false;
    assert(blvm_bip30_lookup_skippable(BLVM_NET_MAINNET, 227932, true, &skip) == BLVM_OK);
    assert(skip);
    assert(blvm_bip30_lookup_skippable(BLVM_NET_MAINNET, 227932, false, &skip) == BLVM_OK);
    assert(!skip);
    assert(blvm_bip30_lookup_skippable(BLVM_NET_TESTNET3, 21112, true, &skip) == BLVM_OK);
    assert(skip);
    assert(blvm_bip30_lookup_skippable(BLVM_NET_REGTEST, 200, true, &skip) == BLVM_OK);
    assert(!skip);
    printf("[ok] bip34_helpers\n");
}

static int32_t connect_skip_block(uint32_t net, const uint8_t *block, size_t block_len,
                                  const uint8_t prev[32], uint64_t height, uint64_t mtp,
                                  uint64_t network_time, const struct BlvmHeightBitsTime *anc,
                                  uintptr_t anc_count, bool flag, struct CoinMatch *dup) {
    struct BlvmBuffer undo = { NULL, 0, 0 };
    struct BlvmBuffer delta = { NULL, 0, 0 };
    int32_t rc = blvm_connect_block(
        net, block, block_len, prev, dup, lookup_one_coin, height, mtp, network_time,
        anc, anc_count, NULL, 0, NULL, flag, &undo, &delta
    );
    if (rc == BLVM_OK) {
        blvm_buffer_free(undo);
        blvm_buffer_free(delta);
    }
    return rc;
}

static void test_bip30_skip_connect(void) {
    size_t tn_len = 0, rt_len = 0;
    uint8_t *tn = read_fixture("bip30-skip-testnet/block.bin", &tn_len);
    uint8_t *rt = read_fixture("bip30-dup-regtest/block.bin", &rt_len);
    assert(tn && rt);

    uint8_t tn_prev[32], tn_txid[32], rt_prev[32], rt_txid[32];
    memset(tn_prev, 0x11, 32);
    memset(rt_prev, 0x33, 32);
    hex_decode32("0b892df5d9f37439015b3449692f670c21fd3df70793a8f5aac8a080e3ab8ec3", tn_txid);
    hex_decode32("3fef35775f873444f8955f9c6b41416e68ba44f1c6fe7b8f207234394041dc9d", rt_txid);

    uint8_t op_true = 0x51;
    struct CoinMatch tn_dup = {
        .index = 0,
        .packed_height = (1u << 1) | 1u,
        .value = 5000000000LL,
        .script = &op_true,
        .script_len = 1,
    };
    memcpy(tn_dup.hash, tn_txid, 32);
    struct CoinMatch rt_dup = tn_dup;
    memcpy(rt_dup.hash, rt_txid, 32);

    struct BlvmHeightBitsTime tn_anc = { 21111, 0x1d00ffffu, 0, 1700000000ULL };
    int32_t rc_false = connect_skip_block(
        BLVM_NET_TESTNET3, tn, tn_len, tn_prev, 21112, 1700000000ULL, 1700001202ULL,
        &tn_anc, 1, false, &tn_dup
    );
    if (rc_false != BLVM_CONSENSUS_INVALID) {
        fprintf(stderr, "testnet skip flag false rc=%d\n", rc_false);
        uint8_t msg[256];
        blvm_last_error_copy(msg, sizeof(msg));
        fprintf(stderr, "%s\n", msg);
    }
    assert(rc_false == BLVM_CONSENSUS_INVALID);

    int32_t rc_true = connect_skip_block(
        BLVM_NET_TESTNET3, tn, tn_len, tn_prev, 21112, 1700000000ULL, 1700001202ULL,
        &tn_anc, 1, true, &tn_dup
    );
    if (rc_true != BLVM_OK) {
        fprintf(stderr, "testnet skip flag true rc=%d\n", rc_true);
        uint8_t msg[256];
        blvm_last_error_copy(msg, sizeof(msg));
        fprintf(stderr, "%s\n", msg);
    }
    assert(rc_true == BLVM_OK);

    struct BlvmHeightBitsTime rt_anc[200];
    for (int i = 0; i < 200; i++) {
        rt_anc[i].height = (uint64_t)i;
        rt_anc[i].bits = 0x207fffffu;
        rt_anc[i]._pad = 0;
        rt_anc[i].timestamp = 1700000000ULL;
    }
    int32_t rc_reg = connect_skip_block(
        BLVM_NET_REGTEST, rt, rt_len, rt_prev, 200, 1700000000ULL, 1700000002ULL,
        rt_anc, 200, true, &rt_dup
    );
    if (rc_reg != BLVM_CONSENSUS_INVALID) {
        fprintf(stderr, "regtest dup flag true rc=%d\n", rc_reg);
        uint8_t msg[256];
        blvm_last_error_copy(msg, sizeof(msg));
        fprintf(stderr, "%s\n", msg);
    }
    assert(rc_reg == BLVM_CONSENSUS_INVALID);

    free(tn);
    free(rt);
    printf("[ok] bip30_skip_connect\n");
}

int main(void) {
    test_abi_core();
    test_consensus_vectors();
    test_inclusion_height_and_scripts();
    test_bip34_helpers();
    test_bip30_skip_connect();
    test_protocol_vectors();
    test_concurrency();
    printf("ALL blvm-ffi C HARNESS TESTS PASSED\n");
    return 0;
}
