/* Foreign-node IBD soak: sync the vendored Core regtest-101 fixture using only blvm_ffi.h. */

#define _POSIX_C_SOURCE 200809L

#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "blvm_ffi.h"

#define MAX_BLOCKS 128

static uint8_t *read_file(const char *path, size_t *len_out) {
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    if (fseek(f, 0, SEEK_END) != 0) {
        fclose(f);
        return NULL;
    }
    long n = ftell(f);
    rewind(f);
    uint8_t *buf = malloc((size_t)n);
    if (!buf || fread(buf, 1, (size_t)n, f) != (size_t)n) {
        free(buf);
        fclose(f);
        return NULL;
    }
    fclose(f);
    *len_out = (size_t)n;
    return buf;
}

/* Coinbase-only fixture: spent inputs are absent, and a missing BIP30 output is a miss. */
static int32_t lookup_missing(void *ctx, const uint8_t *ops, uint32_t count, struct BlvmBuffer *out) {
    (void)ctx;
    (void)ops;
    struct BlvmBuffer buf = blvm_buffer_alloc(4u + (uintptr_t)count);
    if (buf.ptr == NULL) return BLVM_CALLBACK_FAILED;
    buf.ptr[0] = (uint8_t)(count & 0xffu);
    buf.ptr[1] = (uint8_t)((count >> 8) & 0xffu);
    buf.ptr[2] = (uint8_t)((count >> 16) & 0xffu);
    buf.ptr[3] = (uint8_t)((count >> 24) & 0xffu);
    *out = buf;
    return BLVM_OK;
}

static uint64_t median_mtp(const uint64_t *ts, uint64_t height) {
    if (height == 0) return 0;
    uint64_t start = height > 11 ? height - 11 : 0;
    uint64_t window[11];
    size_t n = 0;
    for (uint64_t h = start; h < height; h++) window[n++] = ts[h];
    for (size_t i = 0; i < n; i++) {
        for (size_t j = i + 1; j < n; j++) {
            if (window[j] < window[i]) {
                uint64_t tmp = window[i];
                window[i] = window[j];
                window[j] = tmp;
            }
        }
    }
    return window[n / 2];
}

int main(void) {
    size_t blk_len = 0, xor_len = 0;
    uint8_t *blk = read_file("../fixtures/core-regtest-101/blocks/blk00000.dat", &blk_len);
    uint8_t *key = read_file("../fixtures/core-regtest-101/blocks/xor.dat", &xor_len);
    if (!blk) {
        blk = read_file("tests/fixtures/core-regtest-101/blocks/blk00000.dat", &blk_len);
        key = read_file("tests/fixtures/core-regtest-101/blocks/xor.dat", &xor_len);
    }
    assert(blk && key && xor_len == 8);
    for (size_t i = 0; i < blk_len; i++) blk[i] ^= key[i % 8];

    uint8_t *blocks[MAX_BLOCKS];
    size_t lens[MAX_BLOCKS];
    uint64_t timestamps[MAX_BLOCKS];
    uint8_t headers[MAX_BLOCKS][80];
    size_t nblocks = 0;
    size_t off = 0;
    while (off + 8 <= blk_len) {
        if (!(blk[off] == 0xfa && blk[off + 1] == 0xbf && blk[off + 2] == 0xb5 && blk[off + 3] == 0xda))
            break;
        uint32_t sz = (uint32_t)blk[off + 4] | ((uint32_t)blk[off + 5] << 8) |
                      ((uint32_t)blk[off + 6] << 16) | ((uint32_t)blk[off + 7] << 24);
        assert(off + 8 + sz <= blk_len);
        blocks[nblocks] = blk + off + 8;
        lens[nblocks] = sz;
        memcpy(headers[nblocks], blocks[nblocks], 80);
        timestamps[nblocks] = (uint64_t)headers[nblocks][68] | ((uint64_t)headers[nblocks][69] << 8) |
                              ((uint64_t)headers[nblocks][70] << 16) |
                              ((uint64_t)headers[nblocks][71] << 24);
        nblocks++;
        off += 8 + sz;
        assert(nblocks < MAX_BLOCKS);
    }
    assert(nblocks == 102);

    struct BlvmBuffer undos[MAX_BLOCKS];
    bool flag = false;
    for (size_t h = 0; h < nblocks; h++) {
        uint8_t prev[32];
        struct BlvmHeightBitsTime anc[MAX_BLOCKS];
        uintptr_t anc_count = 0;
        uint64_t mtp = median_mtp(timestamps, h);
        if (h > 0) {
            assert(blvm_block_header_hash(headers[h - 1], 80, prev) == BLVM_OK);
            for (size_t a = 0; a < h; a++) {
                anc[a].height = a;
                anc[a].bits = (uint32_t)headers[a][72] | ((uint32_t)headers[a][73] << 8) |
                              ((uint32_t)headers[a][74] << 16) | ((uint32_t)headers[a][75] << 24);
                anc[a]._pad = 0;
                anc[a].timestamp = timestamps[a];
            }
            anc_count = h;
        }
        uint8_t hash[32];
        assert(blvm_block_header_hash(headers[h], 80, hash) == BLVM_OK);
        bool known = false;
        assert(blvm_is_known_bip34_block(BLVM_NET_REGTEST, (uint64_t)h, hash, &known) == BLVM_OK);
        if (known) flag = true;

        struct BlvmBuffer delta = { NULL, 0, 0 };
        undos[h] = (struct BlvmBuffer){ NULL, 0, 0 };
        int32_t rc = blvm_connect_block(
            BLVM_NET_REGTEST, blocks[h], lens[h], h == 0 ? NULL : prev, NULL, lookup_missing,
            (uint64_t)h, mtp, timestamps[h] + 1, h == 0 ? NULL : anc, anc_count, NULL, 0, NULL,
            flag, &undos[h], &delta
        );
        if (rc != BLVM_OK) {
            uint8_t msg[256];
            blvm_last_error_copy(msg, sizeof(msg));
            fprintf(stderr, "connect height %zu rc=%d %s\n", h, rc, msg);
            return 1;
        }
        blvm_buffer_free(delta);
    }

    uint8_t tip[32];
    assert(blvm_block_header_hash(headers[101], 80, tip) == BLVM_OK);
    static const uint8_t INTERNAL_TIP[32] = {
        0x9c, 0xfd, 0xfe, 0x77, 0x6e, 0x62, 0x8b, 0x2f, 0x44, 0xec, 0xd8, 0x3d, 0xa4, 0x30, 0x13,
        0xc4, 0x13, 0x86, 0x2a, 0xfd, 0x1c, 0x7e, 0xfd, 0x36, 0x8e, 0x02, 0xb0, 0x92, 0x53, 0x67,
        0x4c, 0x77,
    };
    assert(memcmp(tip, INTERNAL_TIP, 32) == 0);

    for (size_t h = nblocks; h-- > 0;) {
        struct BlvmBuffer delta = { NULL, 0, 0 };
        assert(blvm_disconnect_block(blocks[h], lens[h], undos[h].ptr, undos[h].len, h, &delta) ==
               BLVM_OK);
        blvm_buffer_free(delta);
        blvm_buffer_free(undos[h]);
    }

    free(blk);
    free(key);
    printf("foreign-node IBD soak passed 102 blocks\n");
    return 0;
}
