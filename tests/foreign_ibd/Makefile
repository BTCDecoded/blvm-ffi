ROOT := $(abspath ../..)
INCLUDE := $(abspath ../../include)
PROFILE ?= debug
LIB_DIR := $(ROOT)/target/$(PROFILE)
LIB_STATIC := $(LIB_DIR)/libblvm_ffi.a

CC := clang
CFLAGS := -std=c11 -Wall -Wextra -Werror -Wpedantic -O2 -g -I$(INCLUDE)
LDFLAGS := $(LIB_STATIC) -lpthread -ldl -lm

.PHONY: soak clean

soak: $(LIB_STATIC)
	mkdir -p build
	$(CC) $(CFLAGS) sync_regtest.c -o build/sync_regtest $(LDFLAGS)
	./build/sync_regtest
	$(CC) $(CFLAGS) sync_mainnet.c -o build/sync_mainnet $(LDFLAGS)
	./build/sync_mainnet

$(LIB_STATIC):
	cargo build --locked -p blvm-ffi $(if $(filter release,$(PROFILE)),--release) --manifest-path $(ROOT)/Cargo.toml

clean:
	rm -rf build
