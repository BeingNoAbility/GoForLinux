//! Minimal pure-Rust D-Bus System Bus wire-protocol client for `org.freedesktop.UDisks2`.
//!
//! Enables unprivileged Linux desktop sessions to unmount USB child partitions and request an
//! exclusive raw block device file descriptor (`OwnedFd` via `SCM_RIGHTS`) with interactive
//! Polkit desktop authorization (`ALLOW_INTERACTIVE_AUTHORIZATION` = `0x04`) — zero external
//! C libraries (`libdbus-1`) or helper daemons required when `udisks2.service` is active.

#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

const DBUS_ENDIAN_LE: u8 = b'l';
const DBUS_PROTO_VERSION: u8 = 1;

const MSG_TYPE_METHOD_CALL: u8 = 1;
const MSG_TYPE_METHOD_RETURN: u8 = 2;
const MSG_TYPE_ERROR: u8 = 3;

/// Mandatory D-Bus header flag allowing `dbus-daemon`/`dbus-broker` and `udisks2` to raise an
/// interactive Polkit authorization prompt in the user's desktop session.
pub const FLAG_ALLOW_INTERACTIVE_AUTH: u8 = 0x04;

const HDR_PATH: u8 = 1;
const HDR_INTERFACE: u8 = 2;
const HDR_MEMBER: u8 = 3;
const HDR_ERROR_NAME: u8 = 4;
const HDR_REPLY_SERIAL: u8 = 5;
const HDR_DESTINATION: u8 = 6;
const HDR_SIGNATURE: u8 = 8;

/// Encode a Linux block device kernel name (`sdb`, `sdb1`, `nvme0n1`) into its canonical
/// UDisks2 D-Bus object path (`/org/freedesktop/UDisks2/block_devices/<encoded>`).
pub fn udisks2_block_object_path(kname: &str) -> String {
    let mut out = String::from("/org/freedesktop/UDisks2/block_devices/");
    for &b in kname.as_bytes() {
        if b.is_ascii_alphanumeric() {
            out.push(b as char);
        } else {
            out.push('_');
            out.push_str(&format!("{b:02x}"));
        }
    }
    out
}

fn pad_to(buf: &mut Vec<u8>, align: usize) {
    let rem = buf.len() % align;
    if rem != 0 {
        buf.resize(buf.len() + (align - rem), 0);
    }
}

fn push_dbus_string(buf: &mut Vec<u8>, s: &str) {
    pad_to(buf, 4);
    buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
}

fn push_dbus_signature(buf: &mut Vec<u8>, sig: &str) {
    buf.push(sig.len() as u8);
    buf.extend_from_slice(sig.as_bytes());
    buf.push(0);
}

fn push_header_string_field(fields: &mut Vec<u8>, code: u8, type_char: u8, val: &str) {
    pad_to(fields, 8);
    fields.push(code);
    fields.extend_from_slice(&[1, type_char, 0]);
    push_dbus_string(fields, val);
}

fn push_header_sig_field(fields: &mut Vec<u8>, code: u8, sig: &str) {
    pad_to(fields, 8);
    fields.push(code);
    fields.extend_from_slice(b"\x01g\0");
    push_dbus_signature(fields, sig);
}

/// Build a little-endian D-Bus `METHOD_CALL` wire frame.
#[allow(clippy::too_many_arguments)]
pub fn build_method_call(
    serial: u32,
    flags: u8,
    destination: &str,
    path: &str,
    interface: &str,
    member: &str,
    body_signature: Option<&str>,
    body: &[u8],
) -> Vec<u8> {
    let mut fields = Vec::with_capacity(160);
    push_header_string_field(&mut fields, HDR_PATH, b'o', path);
    push_header_string_field(&mut fields, HDR_DESTINATION, b's', destination);
    push_header_string_field(&mut fields, HDR_INTERFACE, b's', interface);
    push_header_string_field(&mut fields, HDR_MEMBER, b's', member);
    if let Some(sig) = body_signature.filter(|s| !s.is_empty()) {
        push_header_sig_field(&mut fields, HDR_SIGNATURE, sig);
    }

    let mut msg = Vec::with_capacity(16 + fields.len() + 8 + body.len());
    msg.push(DBUS_ENDIAN_LE);
    msg.push(MSG_TYPE_METHOD_CALL);
    msg.push(flags);
    msg.push(DBUS_PROTO_VERSION);
    msg.extend_from_slice(&(body.len() as u32).to_le_bytes());
    msg.extend_from_slice(&serial.to_le_bytes());
    msg.extend_from_slice(&(fields.len() as u32).to_le_bytes());
    msg.extend_from_slice(&fields);
    pad_to(&mut msg, 8);
    msg.extend_from_slice(body);
    msg
}

#[derive(Clone, Copy)]
pub enum VariantVal {
    Bool(bool),
    Int32(i32),
}

fn push_asv_dict(body: &mut Vec<u8>, entries: &[(&str, VariantVal)]) {
    pad_to(body, 4);
    let len_pos = body.len();
    body.extend_from_slice(&0u32.to_le_bytes());
    // Array element `{sv}` is a D-Bus dict-entry struct, which requires 8-byte alignment
    // EVEN when empty!
    pad_to(body, 8);
    let array_start = body.len();
    for &(key, val) in entries {
        pad_to(body, 8);
        push_dbus_string(body, key);
        match val {
            VariantVal::Bool(b) => {
                push_dbus_signature(body, "b");
                pad_to(body, 4);
                body.extend_from_slice(&u32::from(b).to_le_bytes());
            }
            VariantVal::Int32(v) => {
                push_dbus_signature(body, "i");
                pad_to(body, 4);
                body.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    let array_byte_len = (body.len() - array_start) as u32;
    body[len_pos..len_pos + 4].copy_from_slice(&array_byte_len.to_le_bytes());
}

/// Build the `a{sv}` body for `org.freedesktop.UDisks2.Filesystem.Unmount`.
pub fn build_unmount_body(force: bool) -> Vec<u8> {
    let mut body = Vec::with_capacity(96);
    push_asv_dict(
        &mut body,
        &[
            ("force", VariantVal::Bool(force)),
            ("auth.no_user_interaction", VariantVal::Bool(false)),
        ],
    );
    body
}

/// Build the `sa{sv}` body for `org.freedesktop.UDisks2.Block.OpenDevice("rw", options)`.
pub fn build_open_device_body(open_flags: i32) -> Vec<u8> {
    let mut body = Vec::with_capacity(128);
    push_dbus_string(&mut body, "rw");
    push_asv_dict(
        &mut body,
        &[
            ("flags", VariantVal::Int32(open_flags)),
            ("auth.no_user_interaction", VariantVal::Bool(false)),
        ],
    );
    body
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDbusFrame {
    pub msg_type: u8,
    pub reply_serial: Option<u32>,
    pub error_name: Option<String>,
    pub body_signature: String,
    pub body: Vec<u8>,
    pub total_frame_len: usize,
}

fn align_up(offset: usize, align: usize) -> usize {
    let rem = offset % align;
    if rem == 0 {
        offset
    } else {
        offset + (align - rem)
    }
}

fn read_u32_endian(buf: &[u8], pos: usize, le: bool) -> Result<u32, String> {
    let bytes: [u8; 4] = buf
        .get(pos..pos + 4)
        .ok_or_else(|| "truncated D-Bus u32".to_string())?
        .try_into()
        .unwrap();
    Ok(if le {
        u32::from_le_bytes(bytes)
    } else {
        u32::from_be_bytes(bytes)
    })
}

fn read_dbus_str(buf: &[u8], pos: &mut usize, le: bool) -> Result<String, String> {
    *pos = align_up(*pos, 4);
    let len = read_u32_endian(buf, *pos, le)? as usize;
    *pos += 4;
    let end = pos
        .checked_add(len)
        .ok_or_else(|| "D-Bus string length overflow".to_string())?;
    let raw = buf
        .get(*pos..end)
        .ok_or_else(|| "truncated D-Bus string".to_string())?;
    if buf.get(end) != Some(&0) {
        return Err("missing NUL terminator on D-Bus string".into());
    }
    *pos = end + 1;
    Ok(String::from_utf8_lossy(raw).into_owned())
}

fn read_dbus_sig(buf: &[u8], pos: &mut usize) -> Result<String, String> {
    let len = *buf
        .get(*pos)
        .ok_or_else(|| "truncated D-Bus signature".to_string())? as usize;
    *pos += 1;
    let end = *pos + len;
    let raw = buf
        .get(*pos..end)
        .ok_or_else(|| "truncated D-Bus signature bytes".to_string())?;
    if buf.get(end) != Some(&0) {
        return Err("missing NUL terminator on D-Bus signature".into());
    }
    *pos = end + 1;
    Ok(String::from_utf8_lossy(raw).into_owned())
}

/// Inspect `buf` and return `Ok(Some(total_frame_len))` once a complete D-Bus message is buffered,
/// or `Ok(None)` if more bytes need to be read from the socket.
pub fn peek_frame_len(buf: &[u8]) -> Result<Option<usize>, String> {
    if buf.len() < 16 {
        return Ok(None);
    }
    let le = match buf[0] {
        b'l' => true,
        b'B' => false,
        other => return Err(format!("invalid D-Bus endian marker `0x{other:02x}`")),
    };
    if buf[3] != DBUS_PROTO_VERSION {
        return Err(format!("unsupported D-Bus protocol version {}", buf[3]));
    }
    let body_len = read_u32_endian(buf, 4, le)? as usize;
    let fields_len = read_u32_endian(buf, 12, le)? as usize;
    if body_len > 16 * 1024 * 1024 || fields_len > 1024 * 1024 {
        return Err("oversized D-Bus frame rejected".into());
    }
    let header_end = align_up(16 + fields_len, 8);
    let total = header_end
        .checked_add(body_len)
        .ok_or_else(|| "D-Bus frame size overflow".to_string())?;
    if buf.len() < total {
        Ok(None)
    } else {
        Ok(Some(total))
    }
}

/// Parse one complete D-Bus message frame from the front of `buf`.
pub fn parse_dbus_frame(buf: &[u8]) -> Result<ParsedDbusFrame, String> {
    let Some(total_len) = peek_frame_len(buf)? else {
        return Err("incomplete D-Bus frame".into());
    };
    let le = buf[0] == b'l';
    let msg_type = buf[1];
    let body_len = read_u32_endian(buf, 4, le)? as usize;
    let fields_len = read_u32_endian(buf, 12, le)? as usize;
    let fields_end = 16 + fields_len;

    let mut reply_serial = None;
    let mut error_name = None;
    let mut body_signature = String::new();

    let mut pos = 16usize;
    while pos < fields_end {
        pos = align_up(pos, 8);
        if pos >= fields_end {
            break;
        }
        let code = *buf
            .get(pos)
            .ok_or_else(|| "truncated D-Bus header field code".to_string())?;
        pos += 1;
        let vsig = read_dbus_sig(buf, &mut pos)?;
        match (code, vsig.as_str()) {
            (HDR_REPLY_SERIAL, "u") => {
                pos = align_up(pos, 4);
                reply_serial = Some(read_u32_endian(buf, pos, le)?);
                pos += 4;
            }
            (HDR_ERROR_NAME, "s") => {
                error_name = Some(read_dbus_str(buf, &mut pos, le)?);
            }
            (HDR_SIGNATURE, "g") => {
                body_signature = read_dbus_sig(buf, &mut pos)?;
            }
            (_, "s" | "o") => {
                let _ = read_dbus_str(buf, &mut pos, le)?;
            }
            (_, "g") => {
                let _ = read_dbus_sig(buf, &mut pos)?;
            }
            (_, "u" | "i" | "b" | "h") => {
                pos = align_up(pos, 4) + 4;
            }
            (_, "y") => {
                pos += 1;
            }
            (_, "t" | "x" | "d") => {
                pos = align_up(pos, 8) + 8;
            }
            (_, other) => {
                return Err(format!("unsupported D-Bus header variant `{other}`"));
            }
        }
    }

    let header_end = align_up(fields_end, 8);
    let body = buf[header_end..header_end + body_len].to_vec();
    Ok(ParsedDbusFrame {
        msg_type,
        reply_serial,
        error_name,
        body_signature,
        body,
        total_frame_len: total_len,
    })
}

pub fn extract_first_body_string(frame: &ParsedDbusFrame, le: bool) -> Option<String> {
    if !frame.body_signature.starts_with('s') {
        return None;
    }
    let mut pos = 0usize;
    read_dbus_str(&frame.body, &mut pos, le).ok()
}

pub fn extract_fd_index(frame: &ParsedDbusFrame, le: bool) -> Result<usize, String> {
    if !frame.body_signature.starts_with('h') || frame.body.len() < 4 {
        return Err(format!(
            "unexpected OpenDevice return signature `{}`",
            frame.body_signature
        ));
    }
    Ok(read_u32_endian(&frame.body, 0, le)? as usize)
}

/// Parse `DBUS_SYSTEM_BUS_ADDRESS` (`unix:path=/run/dbus/system_bus_socket`) or fall back to
/// `/run/dbus/system_bus_socket`.
pub fn resolve_system_bus_socket_path(env_val: Option<&str>) -> std::path::PathBuf {
    if let Some(raw) = env_val.map(str::trim).filter(|s| !s.is_empty()) {
        for transport in raw.split(';') {
            if let Some(kv_list) = transport.strip_prefix("unix:") {
                for kv in kv_list.split(',') {
                    if let Some(p) = kv.strip_prefix("path=")
                        && !p.is_empty()
                    {
                        return std::path::PathBuf::from(p);
                    }
                }
            }
        }
    }
    std::path::PathBuf::from("/run/dbus/system_bus_socket")
}

#[cfg(target_os = "linux")]
mod linux_conn {
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use super::*;
    use crate::PlatformError;

    pub struct SystemDbusClient {
        stream: UnixStream,
        rx_buf: Vec<u8>,
        rx_fds: Vec<OwnedFd>,
        next_serial: u32,
    }

    impl SystemDbusClient {
        pub fn connect() -> Result<Self, PlatformError> {
            let sock_path = resolve_system_bus_socket_path(
                std::env::var("DBUS_SYSTEM_BUS_ADDRESS").ok().as_deref(),
            );
            let mut stream =
                UnixStream::connect(&sock_path).map_err(|e| PlatformError::Command {
                    cmd: "udisks2-dbus",
                    detail: format!(
                        "cannot connect to system D-Bus socket `{}`: {e}",
                        sock_path.display()
                    ),
                })?;
            // Allow 90 seconds for interactive desktop Polkit password entry.
            let _ = stream.set_read_timeout(Some(Duration::from_secs(90)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));

            // 1. D-Bus SASL `AUTH EXTERNAL <hex-encoded-decimal-euid>` + `NEGOTIATE_UNIX_FD`.
            let euid = unsafe { libc::geteuid() };
            let uid_ascii = euid.to_string();
            let mut uid_hex = String::with_capacity(uid_ascii.len() * 2);
            for &b in uid_ascii.as_bytes() {
                uid_hex.push_str(&format!("{b:02x}"));
            }

            stream.write_all(&[0u8])?;
            stream.write_all(format!("AUTH EXTERNAL {uid_hex}\r\n").as_bytes())?;
            stream.flush()?;

            let ok_line = read_sasl_line(&mut stream)?;
            if !ok_line.starts_with("OK ") {
                return Err(PlatformError::Command {
                    cmd: "udisks2-dbus",
                    detail: format!("D-Bus SASL EXTERNAL authentication rejected: `{ok_line}`"),
                });
            }

            stream.write_all(b"NEGOTIATE_UNIX_FD\r\n")?;
            stream.flush()?;
            let fd_line = read_sasl_line(&mut stream)?;
            if !fd_line.starts_with("AGREE_UNIX_FD") {
                return Err(PlatformError::Command {
                    cmd: "udisks2-dbus",
                    detail: format!("system D-Bus broker refused UNIX FD passing: `{fd_line}`"),
                });
            }

            stream.write_all(b"BEGIN\r\n")?;
            stream.flush()?;

            let mut client = Self {
                stream,
                rx_buf: Vec::with_capacity(4096),
                rx_fds: Vec::new(),
                next_serial: 1,
            };

            // 2. Mandatory `org.freedesktop.DBus.Hello()` registration on the bus.
            let hello_serial = client.alloc_serial();
            let hello = build_method_call(
                hello_serial,
                0,
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "Hello",
                None,
                &[],
            );
            client.stream.write_all(&hello)?;
            client.stream.flush()?;
            let _ = client
                .wait_for_reply(hello_serial, false)
                .map_err(|(ename, msg)| PlatformError::Command {
                    cmd: "org.freedesktop.DBus.Hello",
                    detail: format!("{ename}: {msg}"),
                })?;

            Ok(client)
        }

        fn alloc_serial(&mut self) -> u32 {
            let s = self.next_serial;
            self.next_serial = self.next_serial.wrapping_add(1).max(1);
            s
        }

        /// Unmount a mounted partition block device (`sdb1`) via UDisks2, tolerating
        /// `NotMounted` / `NoSuchInterface` / `InvalidObjectPath` when already unmounted.
        pub fn unmount_block_partition(&mut self, part_kname: &str) -> Result<(), PlatformError> {
            let serial = self.alloc_serial();
            let obj_path = udisks2_block_object_path(part_kname);
            let body = build_unmount_body(false);
            let call = build_method_call(
                serial,
                FLAG_ALLOW_INTERACTIVE_AUTH,
                "org.freedesktop.UDisks2",
                &obj_path,
                "org.freedesktop.UDisks2.Filesystem",
                "Unmount",
                Some("a{sv}"),
                &body,
            );
            self.stream.write_all(&call)?;
            self.stream.flush()?;
            match self.wait_for_reply(serial, false) {
                Ok(_) => Ok(()),
                Err((err_name, detail)) => {
                    let benign = err_name.contains("NotMounted")
                        || err_name.contains("InvalidArgs")
                        || err_name.contains("UnknownInterface")
                        || err_name.contains("UnknownMethod")
                        || err_name.contains("UnknownObject")
                        || detail.to_ascii_lowercase().contains("not mounted");
                    if benign {
                        Ok(())
                    } else {
                        Err(PlatformError::Command {
                            cmd: "UDisks2.Filesystem.Unmount",
                            detail: format!("{part_kname}: {err_name}: {detail}"),
                        })
                    }
                }
            }
        }

        /// Request an exclusive read-write raw block device file descriptor (`O_EXCL | O_CLOEXEC`)
        /// from `org.freedesktop.UDisks2.Block.OpenDevice`, triggering interactive Polkit desktop
        /// authentication if needed.
        pub fn open_block_device_rw_excl(
            &mut self,
            disk_kname: &str,
        ) -> Result<OwnedFd, PlatformError> {
            let serial = self.alloc_serial();
            let obj_path = udisks2_block_object_path(disk_kname);
            let body = build_open_device_body(libc::O_EXCL | libc::O_CLOEXEC);
            let call = build_method_call(
                serial,
                FLAG_ALLOW_INTERACTIVE_AUTH,
                "org.freedesktop.UDisks2",
                &obj_path,
                "org.freedesktop.UDisks2.Block",
                "OpenDevice",
                Some("sa{sv}"),
                &body,
            );
            self.stream.write_all(&call)?;
            self.stream.flush()?;

            let (frame, mut fds) = self.wait_for_reply(serial, true).map_err(|(ename, msg)| {
                PlatformError::Command {
                    cmd: "UDisks2.Block.OpenDevice",
                    detail: format!("{disk_kname}: {ename}: {msg}"),
                }
            })?;
            let le = true; // little-endian check handled in parser; extract u32 index
            let fd_idx = extract_fd_index(&frame, le).map_err(|detail| PlatformError::Command {
                cmd: "UDisks2.Block.OpenDevice",
                detail,
            })?;
            if fd_idx >= fds.len() {
                return Err(PlatformError::Command {
                    cmd: "UDisks2.Block.OpenDevice",
                    detail: format!(
                        "UDisks2 returned FD index {fd_idx}, but SCM_RIGHTS carried {} FDs",
                        fds.len()
                    ),
                });
            }
            let owned = fds.swap_remove(fd_idx);
            // Ensure `FD_CLOEXEC` is enforced on our side regardless of `MSG_CMSG_CLOEXEC` support.
            unsafe {
                let flags = libc::fcntl(owned.as_raw_fd(), libc::F_GETFD);
                if flags >= 0 {
                    let _ = libc::fcntl(owned.as_raw_fd(), libc::F_SETFD, flags | libc::FD_CLOEXEC);
                }
            }
            Ok(owned)
        }

        fn wait_for_reply(
            &mut self,
            expected_serial: u32,
            keep_fds: bool,
        ) -> Result<(ParsedDbusFrame, Vec<OwnedFd>), (String, String)> {
            loop {
                if let Some(frame_len) =
                    peek_frame_len(&self.rx_buf).map_err(|e| ("ProtocolError".to_string(), e))?
                {
                    let le = self.rx_buf[0] == b'l';
                    let frame = parse_dbus_frame(&self.rx_buf[..frame_len])
                        .map_err(|e| ("ProtocolError".to_string(), e))?;
                    self.rx_buf.drain(..frame_len);

                    let attached_fds: Vec<OwnedFd> = std::mem::take(&mut self.rx_fds);
                    if frame.reply_serial == Some(expected_serial) {
                        match frame.msg_type {
                            MSG_TYPE_METHOD_RETURN => {
                                let out_fds = if keep_fds {
                                    attached_fds
                                } else {
                                    drop(attached_fds);
                                    Vec::new()
                                };
                                return Ok((frame, out_fds));
                            }
                            MSG_TYPE_ERROR => {
                                drop(attached_fds);
                                let ename = frame
                                    .error_name
                                    .clone()
                                    .unwrap_or_else(|| "org.freedesktop.DBus.Error.Failed".into());
                                let detail = extract_first_body_string(&frame, le)
                                    .unwrap_or_else(|| "D-Bus method call failed".into());
                                return Err((ename, detail));
                            }
                            _ => {
                                drop(attached_fds);
                            }
                        }
                    } else {
                        // Signal (e.g. `NameAcquired`) or unrelated message: drop any stray FDs.
                        drop(attached_fds);
                    }
                    continue;
                }

                self.recv_chunk_with_fds()
                    .map_err(|e| ("IoError".to_string(), e.to_string()))?;
            }
        }

        fn recv_chunk_with_fds(&mut self) -> std::io::Result<()> {
            let mut data = [0u8; 4096];
            let mut iov = libc::iovec {
                iov_base: data.as_mut_ptr().cast(),
                iov_len: data.len(),
            };

            // Space for up to 8 file descriptors in a single `SCM_RIGHTS` control message.
            let cmsg_cap =
                unsafe { libc::CMSG_SPACE((std::mem::size_of::<RawFd>() * 8) as u32) } as usize;
            let mut cmsg_buf = vec![0u8; cmsg_cap];

            let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = cmsg_buf.as_mut_ptr().cast();
            msg.msg_controllen = cmsg_buf.len() as _;

            let n = loop {
                let rc = unsafe {
                    libc::recvmsg(self.stream.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC)
                };
                if rc < 0 {
                    let err = std::io::Error::last_os_error();
                    if err.kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    return Err(err);
                }
                break rc as usize;
            };

            if n == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "system D-Bus socket closed unexpectedly",
                ));
            }
            self.rx_buf.extend_from_slice(&data[..n]);

            unsafe {
                let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
                while !cmsg.is_null() {
                    if (*cmsg).cmsg_level == libc::SOL_SOCKET
                        && (*cmsg).cmsg_type == libc::SCM_RIGHTS
                    {
                        let data_ptr = libc::CMSG_DATA(cmsg);
                        let hdr_len = libc::CMSG_LEN(0) as usize;
                        let payload_bytes = ((*cmsg).cmsg_len as usize).saturating_sub(hdr_len);
                        let fd_count = payload_bytes / std::mem::size_of::<RawFd>();
                        for idx in 0..fd_count {
                            let mut raw_fd: RawFd = -1;
                            std::ptr::copy_nonoverlapping(
                                data_ptr.add(idx * std::mem::size_of::<RawFd>()),
                                (&mut raw_fd as *mut RawFd).cast::<u8>(),
                                std::mem::size_of::<RawFd>(),
                            );
                            if raw_fd >= 0 {
                                self.rx_fds.push(OwnedFd::from_raw_fd(raw_fd));
                            }
                        }
                    }
                    cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
                }
            }

            Ok(())
        }
    }

    fn read_sasl_line(stream: &mut UnixStream) -> std::io::Result<String> {
        let mut line = Vec::with_capacity(128);
        let mut byte = [0u8; 1];
        while line.len() < 1024 {
            let n = stream.read(&mut byte)?;
            if n == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "EOF during D-Bus SASL handshake",
                ));
            }
            line.push(byte[0]);
            if line.ends_with(b"\r\n") {
                line.truncate(line.len() - 2);
                return Ok(String::from_utf8_lossy(&line).into_owned());
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "oversized D-Bus SASL handshake line",
        ))
    }
}

#[cfg(target_os = "linux")]
pub use linux_conn::SystemDbusClient;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_udisks2_object_paths_accurately() {
        assert_eq!(
            udisks2_block_object_path("sdb"),
            "/org/freedesktop/UDisks2/block_devices/sdb"
        );
        assert_eq!(
            udisks2_block_object_path("nvme0n1p2"),
            "/org/freedesktop/UDisks2/block_devices/nvme0n1p2"
        );
        assert_eq!(
            udisks2_block_object_path("dm-0"),
            "/org/freedesktop/UDisks2/block_devices/dm_2d0"
        );
    }

    #[test]
    fn builds_and_parses_dbus_method_calls_and_replies() {
        let body = build_open_device_body(0x80 | 0x80000);
        let wire = build_method_call(
            7,
            FLAG_ALLOW_INTERACTIVE_AUTH,
            "org.freedesktop.UDisks2",
            "/org/freedesktop/UDisks2/block_devices/sdb",
            "org.freedesktop.UDisks2.Block",
            "OpenDevice",
            Some("sa{sv}"),
            &body,
        );
        assert_eq!(wire[2], FLAG_ALLOW_INTERACTIVE_AUTH);
        assert_eq!(peek_frame_len(&wire[..10]).unwrap(), None);
        assert_eq!(peek_frame_len(&wire).unwrap(), Some(wire.len()));

        let parsed = parse_dbus_frame(&wire).unwrap();
        assert_eq!(parsed.msg_type, MSG_TYPE_METHOD_CALL);
        assert_eq!(parsed.body_signature, "sa{sv}");
        assert_eq!(parsed.body, body);

        // Synthesize a `METHOD_RETURN` frame carrying FD index `0` (`signature = "h"`).
        let mut fields = Vec::new();
        pad_to(&mut fields, 8);
        fields.push(HDR_REPLY_SERIAL);
        fields.extend_from_slice(b"\x01u\0");
        pad_to(&mut fields, 4);
        fields.extend_from_slice(&7u32.to_le_bytes());
        push_header_sig_field(&mut fields, HDR_SIGNATURE, "h");

        let ret_body = 0u32.to_le_bytes();
        let mut reply = vec![
            DBUS_ENDIAN_LE,
            MSG_TYPE_METHOD_RETURN,
            0,
            DBUS_PROTO_VERSION,
        ];
        reply.extend_from_slice(&(ret_body.len() as u32).to_le_bytes());
        reply.extend_from_slice(&42u32.to_le_bytes());
        reply.extend_from_slice(&(fields.len() as u32).to_le_bytes());
        reply.extend_from_slice(&fields);
        pad_to(&mut reply, 8);
        reply.extend_from_slice(&ret_body);

        let parsed_ret = parse_dbus_frame(&reply).unwrap();
        assert_eq!(parsed_ret.msg_type, MSG_TYPE_METHOD_RETURN);
        assert_eq!(parsed_ret.reply_serial, Some(7));
        assert_eq!(extract_fd_index(&parsed_ret, true).unwrap(), 0);
    }

    #[test]
    fn parses_dbus_system_bus_socket_address() {
        assert_eq!(
            resolve_system_bus_socket_path(None),
            std::path::PathBuf::from("/run/dbus/system_bus_socket")
        );
        assert_eq!(
            resolve_system_bus_socket_path(Some(
                "unix:path=/var/run/dbus/system_bus_socket,guid=1234"
            )),
            std::path::PathBuf::from("/var/run/dbus/system_bus_socket")
        );
    }
}
