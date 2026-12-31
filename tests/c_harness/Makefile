# C test harness for blvm-ffi (strict C11, ASan+UBSan, TSan, Valgrind)

ROOT := $(abspath ../..)
INCLUDE := $(abspath ../../include)
PROFILE ?= debug
LIB_DIR := $(ROOT)/target/$(PROFILE)
LIB_STATIC := $(LIB_DIR)/libblvm_ffi.a

CC := clang
SAN_CC ?= gcc
CFLAGS := -std=c11 -Wall -Wextra -Werror -Wpedantic -O2 -g -I$(INCLUDE)
LDFLAGS := $(LIB_STATIC) -lpthread -ldl -lm
BUILD := build

.PHONY: all strict asan tsan valgrind test-all clean

all: strict

$(LIB_STATIC):
	cargo build --locked -p blvm-ffi $(if $(filter release,$(PROFILE)),--release) --manifest-path $(ROOT)/Cargo.toml

$(BUILD):
	mkdir -p $(BUILD)

strict: $(BUILD) $(LIB_STATIC)
	$(CC) $(CFLAGS) test_blvm_ffi.c -o $(BUILD)/test_blvm_ffi $(LDFLAGS)
	./$(BUILD)/test_blvm_ffi

asan: $(BUILD) $(LIB_STATIC)
	$(SAN_CC) $(CFLAGS) -fsanitize=address,undefined -fno-omit-frame-pointer test_blvm_ffi.c -o $(BUILD)/test_blvm_ffi_asan $(LDFLAGS)
	ASAN_OPTIONS=detect_leaks=1:halt_on_error=1 UBSAN_OPTIONS=print_stacktrace=1:halt_on_error=1 ./$(BUILD)/test_blvm_ffi_asan

tsan: $(BUILD) $(LIB_STATIC)
	$(SAN_CC) $(CFLAGS) -fsanitize=thread -fno-omit-frame-pointer test_blvm_ffi.c -o $(BUILD)/test_blvm_ffi_tsan $(LDFLAGS)
	TSAN_OPTIONS=halt_on_error=1 ./$(BUILD)/test_blvm_ffi_tsan

valgrind: strict
	valgrind --leak-check=full --show-leak-kinds=all --errors-for-leak-kinds=definite,indirect --error-exitcode=1 ./$(BUILD)/test_blvm_ffi

test-all: strict asan tsan valgrind

clean:
	rm -rf $(BUILD)
