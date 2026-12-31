PREFIX ?= /usr/local
DESTDIR ?=
PROFILE ?= release

LIB_DIR := target/$(PROFILE)
HEADER := include/blvm_ffi.h

.PHONY: all install uninstall test

all:
	cargo build --locked $(if $(filter release,$(PROFILE)),--release)

install: all
	install -d $(DESTDIR)$(PREFIX)/include $(DESTDIR)$(PREFIX)/lib
	install -m 644 $(HEADER) $(DESTDIR)$(PREFIX)/include/blvm_ffi.h
	install -m 644 $(LIB_DIR)/libblvm_ffi.a $(DESTDIR)$(PREFIX)/lib/libblvm_ffi.a
	install -m 755 $(LIB_DIR)/libblvm_ffi.so $(DESTDIR)$(PREFIX)/lib/libblvm_ffi.so

uninstall:
	rm -f $(DESTDIR)$(PREFIX)/include/blvm_ffi.h
	rm -f $(DESTDIR)$(PREFIX)/lib/libblvm_ffi.a
	rm -f $(DESTDIR)$(PREFIX)/lib/libblvm_ffi.so

test:
	cargo test --locked
	$(MAKE) -C tests/c_harness test-all
	python3 tests/python_smoke.py
