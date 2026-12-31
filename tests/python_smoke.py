#!/usr/bin/env python3
"""Minimal Python ctypes smoke test proving blvm-ffi works from any C-ABI language."""

import ctypes
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LIB_RELEASE = ROOT / "target" / "release" / "libblvm_ffi.so"
LIB_DEBUG = ROOT / "target" / "debug" / "libblvm_ffi.so"
LIB = LIB_RELEASE if LIB_RELEASE.exists() else LIB_DEBUG


class BlvmBuffer(ctypes.Structure):
    _fields_ = [
        ("ptr", ctypes.c_void_p),
        ("len", ctypes.c_size_t),
        ("cap", ctypes.c_size_t),
    ]


class BlvmNetworkParams(ctypes.Structure):
    _fields_ = [
        ("magic", ctypes.c_ubyte * 4),
        ("default_port", ctypes.c_uint16),
        ("_pad0", ctypes.c_uint16),
        ("genesis_hash", ctypes.c_ubyte * 32),
        ("max_target", ctypes.c_uint32),
        ("_pad1", ctypes.c_uint32),
        ("halving_interval", ctypes.c_uint64),
    ]


def main() -> None:
    lib = ctypes.CDLL(str(LIB))
    lib.blvm_abi_version.restype = ctypes.c_uint32
    lib.blvm_get_block_subsidy.argtypes = [ctypes.c_uint64]
    lib.blvm_get_block_subsidy.restype = ctypes.c_uint64
    lib.blvm_network_params.argtypes = [ctypes.c_uint32, ctypes.POINTER(BlvmNetworkParams)]
    lib.blvm_network_params.restype = ctypes.c_int32
    lib.blvm_encode_p2p_frame.argtypes = [
        ctypes.c_uint32,
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.POINTER(BlvmBuffer),
    ]
    lib.blvm_encode_p2p_frame.restype = ctypes.c_int32
    lib.blvm_decode_p2p_frame.argtypes = [
        ctypes.c_uint32,
        ctypes.c_void_p,
        ctypes.c_size_t,
        ctypes.POINTER(BlvmBuffer),
        ctypes.POINTER(BlvmBuffer),
    ]
    lib.blvm_decode_p2p_frame.restype = ctypes.c_int32
    lib.blvm_buffer_free.argtypes = [BlvmBuffer]

    assert lib.blvm_abi_version() == 0x0000_0200
    assert lib.blvm_get_block_subsidy(0) == 5_000_000_000
    assert lib.blvm_get_block_subsidy(210_000) == 2_500_000_000

    params = BlvmNetworkParams()
    assert lib.blvm_network_params(0, ctypes.byref(params)) == 0
    assert bytes(params.magic) == b"\xf9\xbe\xb4\xd9"
    assert params.default_port == 8333
    assert params.halving_interval == 210_000

    frame = BlvmBuffer()
    cmd_out = BlvmBuffer()
    pay_out = BlvmBuffer()
    payload = b"\x01\x02\x03\x04\x05\x06\x07\x08"
    assert lib.blvm_encode_p2p_frame(0, b"ping", 4, payload, len(payload), ctypes.byref(frame)) == 0
    assert frame.len == 24 + len(payload)
    assert lib.blvm_decode_p2p_frame(0, frame.ptr, frame.len, ctypes.byref(cmd_out), ctypes.byref(pay_out)) == 0
    assert ctypes.string_at(cmd_out.ptr, cmd_out.len) == b"ping"
    assert ctypes.string_at(pay_out.ptr, pay_out.len) == payload

    lib.blvm_buffer_free(frame)
    lib.blvm_buffer_free(cmd_out)
    lib.blvm_buffer_free(pay_out)

    print("ALL blvm-ffi PYTHON CTYPES SMOKE TESTS PASSED")


if __name__ == "__main__":
    main()
