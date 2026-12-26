//! Pure-Rust `org.freedesktop.UDisks2` System Bus client powered by `zbus`.
//!
//! Enables unprivileged Linux desktop sessions to unmount USB child partitions and request an
//! exclusive raw block device file descriptor (`OwnedFd` via `SCM_RIGHTS`) with interactive
//! Polkit desktop authorization (`AllowInteractiveAuth`).

#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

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

#[cfg(target_os = "linux")]
mod client {
    use std::collections::HashMap;
    use std::os::fd::{AsRawFd, OwnedFd};

    use zbus::blocking::{Connection, Proxy};
    use zbus::proxy::MethodFlags;
    use zbus::zvariant::Value;

    use super::udisks2_block_object_path;
    use crate::PlatformError;

    const UDISKS2_DEST: &str = "org.freedesktop.UDisks2";
    const UDISKS2_BLOCK_IFACE: &str = "org.freedesktop.UDisks2.Block";
    const UDISKS2_FS_IFACE: &str = "org.freedesktop.UDisks2.Filesystem";

    pub struct SystemDbusClient {
        conn: Connection,
    }

    impl SystemDbusClient {
        pub fn connect() -> Result<Self, PlatformError> {
            let conn = Connection::system().map_err(|e| PlatformError::Command {
                cmd: "udisks2(dbus-connect)",
                detail: e.to_string(),
            })?;
            Ok(Self { conn })
        }

        /// Fast non-destructive check (<5 ms) verifying the system D-Bus daemon is reachable and
        /// `org.freedesktop.UDisks2` is activatable or running, so callers can jump straight to
        /// `pkexec` on headless/minimal Linux setups without wasting a multi-GiB pre-hash pass.
        pub fn is_service_available() -> bool {
            let Ok(conn) = Connection::system() else {
                return false;
            };
            let Ok(dbus_proxy) = Proxy::new(
                &conn,
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
            ) else {
                return false;
            };
            if dbus_proxy
                .call::<_, _, bool>("NameHasOwner", &(UDISKS2_DEST,))
                .unwrap_or(false)
            {
                return true;
            }
            dbus_proxy
                .call::<_, _, Vec<String>>("ListActivatableNames", &())
                .map(|names| names.iter().any(|n| n == UDISKS2_DEST))
                .unwrap_or(false)
        }

        /// Request `org.freedesktop.UDisks2.Filesystem.Unmount` on `/org/freedesktop/UDisks2/block_devices/<part_kname>`.
        /// Succeeds as a no-op if the partition is already unmounted or lacks a filesystem interface.
        pub fn unmount_block_partition(&self, part_kname: &str) -> Result<(), PlatformError> {
            let obj_path = udisks2_block_object_path(part_kname);
            let proxy = Proxy::new(
                &self.conn,
                UDISKS2_DEST,
                obj_path.as_str(),
                UDISKS2_FS_IFACE,
            )
            .map_err(|e| PlatformError::Command {
                cmd: "udisks2(proxy)",
                detail: e.to_string(),
            })?;

            let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
            opts.insert("force", Value::Bool(false));
            opts.insert("auth.no_user_interaction", Value::Bool(false));

            let res: zbus::Result<Option<()>> = proxy.call_with_flags(
                "Unmount",
                MethodFlags::AllowInteractiveAuth.into(),
                &(opts,),
            );
            match res {
                Ok(_) => Ok(()),
                Err(zbus::Error::MethodError(name, detail, _))
                    if name.as_str().contains("NotMounted")
                        || name.as_str().contains("UnknownMethod")
                        || name.as_str().contains("UnknownInterface")
                        || name.as_str().contains("UnknownObject") =>
                {
                    let _ = detail;
                    Ok(())
                }
                Err(e) => Err(PlatformError::Command {
                    cmd: "udisks2(Unmount)",
                    detail: e.to_string(),
                }),
            }
        }

        /// Internal helper for `org.freedesktop.UDisks2.Block.OpenDevice`.
        ///
        /// UDisks2 rejects `O_CLOEXEC` in `OpenDevice` options, so we set `FD_CLOEXEC`
        /// immediately after receiving the `OwnedFd` via `SCM_RIGHTS`.
        fn open_block_device(
            &self,
            kname: &str,
            mode: &str,
            flags: i32,
        ) -> Result<OwnedFd, PlatformError> {
            let obj_path = udisks2_block_object_path(kname);
            let proxy = Proxy::new(
                &self.conn,
                UDISKS2_DEST,
                obj_path.as_str(),
                UDISKS2_BLOCK_IFACE,
            )
            .map_err(|e| PlatformError::Command {
                cmd: "udisks2(proxy)",
                detail: e.to_string(),
            })?;

            let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
            if flags != 0 {
                opts.insert("flags", Value::I32(flags));
            }
            opts.insert("auth.no_user_interaction", Value::Bool(false));

            let reply: zbus::zvariant::OwnedFd = proxy
                .call_with_flags::<_, _, zbus::zvariant::OwnedFd>(
                    "OpenDevice",
                    MethodFlags::AllowInteractiveAuth.into(),
                    &(mode, opts),
                )
                .map_err(|e| PlatformError::Command {
                    cmd: "udisks2(OpenDevice)",
                    detail: e.to_string(),
                })?
                .ok_or_else(|| PlatformError::Command {
                    cmd: "udisks2(OpenDevice)",
                    detail: "UDisks2 returned empty reply without file descriptor".into(),
                })?;

            let owned: OwnedFd = reply.into();
            unsafe {
                let cur = libc::fcntl(owned.as_raw_fd(), libc::F_GETFD);
                if cur >= 0 {
                    let _ = libc::fcntl(owned.as_raw_fd(), libc::F_SETFD, cur | libc::FD_CLOEXEC);
                }
            }
            Ok(owned)
        }

        /// Request an exclusive read-write block device FD via `org.freedesktop.UDisks2.Block.OpenDevice`.
        pub fn open_block_device_rw_excl(&self, kname: &str) -> Result<OwnedFd, PlatformError> {
            self.open_block_device(kname, "rw", libc::O_EXCL)
        }

        /// Request a read-only block device FD via `org.freedesktop.UDisks2.Block.OpenDevice("r")`,
        /// allowing unprivileged Linux desktop users to run post-flash read-back verification.
        pub fn open_block_device_ro(&self, kname: &str) -> Result<OwnedFd, PlatformError> {
            self.open_block_device(kname, "r", 0)
        }
    }
}

#[cfg(target_os = "linux")]
pub use client::SystemDbusClient;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_udisks2_block_object_paths() {
        assert_eq!(
            udisks2_block_object_path("sdb"),
            "/org/freedesktop/UDisks2/block_devices/sdb"
        );
        assert_eq!(
            udisks2_block_object_path("nvme0n1"),
            "/org/freedesktop/UDisks2/block_devices/nvme0n1"
        );
        assert_eq!(
            udisks2_block_object_path("dm-0"),
            "/org/freedesktop/UDisks2/block_devices/dm_2d0"
        );
    }
}
