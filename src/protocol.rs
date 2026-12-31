//! C-ABI wrappers around `BTCDecoded/blvm-protocol` (`protocol.rs`).

use blvm_consensus::types::Network;
use blvm_protocol::ProtocolVersion;
use blvm_protocol::network_params::NetworkConstants;
use blvm_protocol::p2p_frame::{bitcoin_p2p_payload_checksum, build_p2p_frame, parse_p2p_frame};
use blvm_protocol::p2p_framing::{MAX_PROTOCOL_MESSAGE_LENGTH, MAX_PROTOCOL_PAYLOAD};

use crate::abi_core::{BlvmBuffer, BlvmStatus, borrowed_slice, ffi_guard, write_out};

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlvmNetworkId {
    BlvmNetMainnet = 0,
    BlvmNetTestnet3 = 1,
    BlvmNetRegtest = 2,
    BlvmNetSignet = 3,
    BlvmNetTestnet4 = 4,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct BlvmNetworkParams {
    pub magic: [u8; 4],
    pub default_port: u16,
    pub _pad0: u16,
    pub genesis_hash: [u8; 32],
    pub max_target: u32,
    pub _pad1: u32,
    pub halving_interval: u64,
}

pub fn network_id_to_consensus(network_id: u32) -> Result<Network, (BlvmStatus, String)> {
    match network_id {
        0 => Ok(Network::Mainnet),
        1 => Ok(Network::Testnet),
        2 => Ok(Network::Regtest),
        3 => Ok(Network::Signet),
        4 => Ok(Network::Testnet4),
        other => Err((
            BlvmStatus::BlvmInvalidArg,
            format!("unknown network_id {other} (expected 0..=4)"),
        )),
    }
}

pub fn network_id_to_protocol(network_id: u32) -> Result<ProtocolVersion, (BlvmStatus, String)> {
    match network_id {
        0 => Ok(ProtocolVersion::BitcoinV1),
        1 => Ok(ProtocolVersion::Testnet3),
        2 => Ok(ProtocolVersion::Regtest),
        3 => Ok(ProtocolVersion::Signet),
        4 => Ok(ProtocolVersion::Testnet4),
        other => Err((
            BlvmStatus::BlvmInvalidArg,
            format!("unknown network_id {other} (expected 0..=4)"),
        )),
    }
}

pub fn is_known_p2p_command(cmd: &str) -> bool {
    matches!(
        cmd,
        "version"
            | "verack"
            | "addr"
            | "addrv2"
            | "inv"
            | "getdata"
            | "notfound"
            | "getblocks"
            | "getheaders"
            | "headers"
            | "block"
            | "tx"
            | "ping"
            | "pong"
            | "mempool"
            | "feefilter"
            | "getaddr"
            | "reject"
            | "sendheaders"
            | "sendaddrv2"
            | "wtxidrelay"
            | "sendcmpct"
            | "cmpctblock"
            | "getblocktxn"
            | "blocktxn"
            | "getcfilters"
            | "cfilter"
            | "getcfheaders"
            | "cfheaders"
            | "getcfcheckpt"
            | "cfcheckpt"
    )
}

/// # Safety
/// `out_params` must be non-null, properly aligned, and valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_network_params(
    network_id: u32,
    out_params: *mut BlvmNetworkParams,
) -> i32 {
    ffi_guard(|| {
        let pv = network_id_to_protocol(network_id)?;
        let nc = NetworkConstants::for_version(pv).map_err(|e| {
            (
                BlvmStatus::BlvmProtocolInvalid,
                format!("NetworkConstants lookup failed: {e}"),
            )
        })?;
        let params = BlvmNetworkParams {
            magic: nc.magic_bytes,
            default_port: nc.default_port,
            _pad0: 0,
            genesis_hash: nc.genesis_hash,
            max_target: nc.max_target,
            _pad1: 0,
            halving_interval: nc.halving_interval,
        };
        unsafe { write_out(out_params, params, "out_params")? };
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// # Safety
/// `command_ptr` must be valid for reads of `command_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_validate_message_limits(
    command_ptr: *const u8,
    command_len: usize,
    payload_len: usize,
) -> i32 {
    ffi_guard(|| {
        let cmd_bytes = unsafe { borrowed_slice(command_ptr, command_len, "command")? };
        if cmd_bytes.is_empty() || cmd_bytes.len() > 12 {
            return Err((
                BlvmStatus::BlvmProtocolInvalid,
                format!(
                    "command length {} out of valid range 1..=12",
                    cmd_bytes.len()
                ),
            ));
        }
        let cmd = std::str::from_utf8(cmd_bytes).map_err(|_| {
            (
                BlvmStatus::BlvmProtocolInvalid,
                "command is not valid UTF-8".to_string(),
            )
        })?;
        if !is_known_p2p_command(cmd) {
            return Err((
                BlvmStatus::BlvmProtocolInvalid,
                format!("unknown P2P command: {cmd}"),
            ));
        }
        if payload_len > MAX_PROTOCOL_PAYLOAD {
            return Err((
                BlvmStatus::BlvmProtocolInvalid,
                format!("payload_len {payload_len} exceeds max {MAX_PROTOCOL_PAYLOAD}"),
            ));
        }
        if payload_len.saturating_add(24) > MAX_PROTOCOL_MESSAGE_LENGTH {
            return Err((
                BlvmStatus::BlvmProtocolInvalid,
                "framed message length exceeds MAX_PROTOCOL_MESSAGE_LENGTH".to_string(),
            ));
        }
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// # Safety
/// `payload_ptr` must be valid for `payload_len` bytes; `out_checksum4` for 4 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_p2p_checksum(
    payload_ptr: *const u8,
    payload_len: usize,
    out_checksum4: *mut u8,
) -> i32 {
    ffi_guard(|| {
        if out_checksum4.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_checksum4 is null".to_string(),
            ));
        }
        let payload = unsafe { borrowed_slice(payload_ptr, payload_len, "payload")? };
        let sum = bitcoin_p2p_payload_checksum(payload);
        unsafe {
            std::ptr::copy_nonoverlapping(sum.as_ptr(), out_checksum4, 4);
        }
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// # Safety
/// `command_ptr`/`payload_ptr` must be valid for reads; `out_frame_buf` for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_encode_p2p_frame(
    network_id: u32,
    command_ptr: *const u8,
    command_len: usize,
    payload_ptr: *const u8,
    payload_len: usize,
    out_frame_buf: *mut BlvmBuffer,
) -> i32 {
    ffi_guard(|| {
        if out_frame_buf.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output pointer out_frame_buf is null".to_string(),
            ));
        }
        let pv = network_id_to_protocol(network_id)?;
        let nc = NetworkConstants::for_version(pv).map_err(|e| {
            (
                BlvmStatus::BlvmProtocolInvalid,
                format!("NetworkConstants lookup failed: {e}"),
            )
        })?;
        let cmd_bytes = unsafe { borrowed_slice(command_ptr, command_len, "command")? };
        if cmd_bytes.is_empty() || cmd_bytes.len() > 12 {
            return Err((
                BlvmStatus::BlvmProtocolInvalid,
                format!("command length {} out of range 1..=12", cmd_bytes.len()),
            ));
        }
        let cmd = std::str::from_utf8(cmd_bytes).map_err(|_| {
            (
                BlvmStatus::BlvmProtocolInvalid,
                "command is not valid UTF-8".to_string(),
            )
        })?;
        if !cmd.is_ascii() || cmd.contains('\0') {
            return Err((
                BlvmStatus::BlvmProtocolInvalid,
                "command must be printable ASCII without NUL bytes".to_string(),
            ));
        }
        if !is_known_p2p_command(cmd) {
            return Err((
                BlvmStatus::BlvmProtocolInvalid,
                format!("unknown P2P command: {cmd}"),
            ));
        }
        if payload_len > MAX_PROTOCOL_PAYLOAD {
            return Err((
                BlvmStatus::BlvmProtocolInvalid,
                format!("payload_len {payload_len} exceeds max {MAX_PROTOCOL_PAYLOAD}"),
            ));
        }
        let payload = unsafe { borrowed_slice(payload_ptr, payload_len, "payload")? };
        let frame = build_p2p_frame(nc.magic_bytes, cmd, payload).map_err(|e| {
            (
                BlvmStatus::BlvmProtocolInvalid,
                format!("build_p2p_frame failed: {e}"),
            )
        })?;
        unsafe { write_out(out_frame_buf, BlvmBuffer::from_vec(frame), "out_frame_buf")? };
        Ok(BlvmStatus::BlvmOk as i32)
    })
}

/// # Safety
/// `raw_ptr` must be valid for reads; both output buffer pointers must be non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn blvm_decode_p2p_frame(
    network_id: u32,
    raw_ptr: *const u8,
    raw_len: usize,
    out_command_buf: *mut BlvmBuffer,
    out_payload_buf: *mut BlvmBuffer,
) -> i32 {
    ffi_guard(|| {
        if out_command_buf.is_null() || out_payload_buf.is_null() {
            return Err((
                BlvmStatus::BlvmInvalidArg,
                "output buffer pointers must be non-null".to_string(),
            ));
        }
        let pv = network_id_to_protocol(network_id)?;
        let nc = NetworkConstants::for_version(pv).map_err(|e| {
            (
                BlvmStatus::BlvmProtocolInvalid,
                format!("NetworkConstants lookup failed: {e}"),
            )
        })?;
        let raw = unsafe { borrowed_slice(raw_ptr, raw_len, "raw_frame")? };
        let expected_magic_le = u32::from_le_bytes(nc.magic_bytes);
        let (cmd, payload) = parse_p2p_frame(raw, expected_magic_le, is_known_p2p_command)
            .map_err(|e| {
                (
                    BlvmStatus::BlvmProtocolInvalid,
                    format!("parse_p2p_frame failed: {e}"),
                )
            })?;
        let cmd_buf = BlvmBuffer::from_vec(cmd.as_bytes().to_vec());
        let payload_buf = BlvmBuffer::from_vec(payload.to_vec());
        unsafe {
            write_out(out_command_buf, cmd_buf, "out_command_buf")?;
            write_out(out_payload_buf, payload_buf, "out_payload_buf")?;
        }
        Ok(BlvmStatus::BlvmOk as i32)
    })
}
