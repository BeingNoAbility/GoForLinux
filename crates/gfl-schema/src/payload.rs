//! Distro-agnostic adapter output consumed by the GPT 3-partition USB writer and VM exporter.

use serde::{Deserialize, Serialize};

mod base64_bytes {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let encoded = String::deserialize(d)?;
        STANDARD.decode(encoded).map_err(D::Error::custom)
    }
}

/// A file placed onto `P1 (CIDATA)` or the VM seed ISO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayFile {
    /// Path relative to the partition root, forward slashes, no leading slash.
    pub path: String,
    #[serde(with = "base64_bytes")]
    pub contents: Vec<u8>,
    pub executable: bool,
}

impl OverlayFile {
    pub fn text(path: impl Into<String>, contents: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            contents: contents.into().into_bytes(),
            executable: false,
        }
    }

    pub fn binary(path: impl Into<String>, contents: impl Into<Vec<u8>>) -> Self {
        Self {
            path: path.into(),
            contents: contents.into(),
            executable: false,
        }
    }

    pub fn script(path: impl Into<String>, contents: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            contents: contents.into().into_bytes(),
            executable: true,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.contents).ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BootEntryKind {
    /// Pre-configured install that stops at interactive disk selection.
    SafeInstall,
    /// Plain live session, no changes to the machine.
    TryLive,
    /// Zero-touch install that erases the serial-matched target disk.
    FullWipe,
    /// Stage-0 unattended Linux To Go self-materialization into pinned `P4` on the same USB SSD.
    LinuxToGoBootstrap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootEntry {
    pub kind: BootEntryKind,
    /// Pure ASCII English title (UEFI firmware rarely carries CJK glyph fonts).
    pub title: String,
    pub extra_args: Vec<String>,
}

impl BootEntry {
    pub fn standard(
        kind: BootEntryKind,
        title: impl Into<String>,
        extra_args: Vec<String>,
    ) -> Self {
        Self {
            kind,
            title: title.into(),
            extra_args,
        }
    }
}

/// Pure ASCII GRUB menu rendered onto `P1 (/EFI/ubuntu/grub.cfg)` for paired disk-signed
/// Canonical `grubx64.efi.signed` booting the untouched raw ISO on `P2`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootMenu {
    pub grub_cfg_paths: Vec<String>,
    pub timeout_secs: u32,
    pub default_kernel: String,
    pub default_initrd: String,
    pub default_base_args: Vec<String>,
    pub default_post_args: Vec<String>,
    pub uses_triple_dash: bool,
    pub entries: Vec<BootEntry>,
}

/// Everything the Ubuntu adapter produces for one `UserIntent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedPayload {
    pub adapter_id: String,
    pub distro_id: String,
    /// `P1` FAT32 seed volume label (`CIDATA`).
    pub volume_label: String,
    /// Files placed on `P1 (CIDATA)` (`user-data`, `meta-data`, `gfl/*`).
    pub overlay_files: Vec<OverlayFile>,
    pub boot_menu: BootMenu,
    /// Volume label for the standalone VM seed ISO (`CIDATA`).
    pub vm_seed_label: String,
    /// Files placed at the root of the standalone VM seed ISO.
    pub vm_seed_files: Vec<OverlayFile>,
    /// Kernel args when booting the official ISO with the VM seed attached.
    pub vm_seed_kernel_args: Vec<String>,
    /// Present when targeting [`crate::OutputMode::LinuxToGo`]; instructs `gfl-usb` to format
    /// the pre-partitioned 4-partition GPT layout with the exact deterministic `gpt_seed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub l2g: Option<crate::l2g::LinuxToGoPayloadSpec>,
}

impl GeneratedPayload {
    pub fn overlay(&self, path: &str) -> Option<&OverlayFile> {
        self.overlay_files.iter().find(|f| f.path == path)
    }

    /// Return a slim payload omitting `vm_seed_files` so duplicate multi-MiB embedded
    /// `gfl-agent` binaries are never sent twice across elevation IPC.
    pub fn for_usb_flash(&self) -> Self {
        Self {
            adapter_id: self.adapter_id.clone(),
            distro_id: self.distro_id.clone(),
            volume_label: self.volume_label.clone(),
            overlay_files: self.overlay_files.clone(),
            boot_menu: self.boot_menu.clone(),
            vm_seed_label: self.vm_seed_label.clone(),
            vm_seed_files: Vec::new(),
            vm_seed_kernel_args: Vec::new(),
            l2g: self.l2g.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_file_serializes_as_compact_base64_and_roundtrips() {
        let bin: Vec<u8> = (0u8..=255).cycle().take(3 * 1024 * 1024).collect();
        let file = OverlayFile::binary("gfl/gfl-agent", bin.clone());
        let json = serde_json::to_vec(&file).expect("serialize OverlayFile");
        assert!(json.len() < 4_300_000, "got {} bytes", json.len());
        let decoded: OverlayFile = serde_json::from_slice(&json).expect("deserialize OverlayFile");
        assert_eq!(decoded.path, "gfl/gfl-agent");
        assert_eq!(decoded.contents, bin);
        assert!(!decoded.executable);
    }

    #[test]
    fn generated_payload_for_usb_flash_strips_vm_seed_duplicates() {
        let full = GeneratedPayload {
            adapter_id: "ubuntu-subiquity-v1".into(),
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            volume_label: "CIDATA".into(),
            overlay_files: vec![OverlayFile::binary("gfl/gfl-agent", vec![1, 2, 3])],
            boot_menu: BootMenu {
                grub_cfg_paths: vec!["EFI/ubuntu/grub.cfg".into()],
                timeout_secs: 5,
                default_kernel: "/casper/vmlinuz".into(),
                default_initrd: "/casper/initrd".into(),
                default_base_args: vec![],
                default_post_args: vec![],
                uses_triple_dash: true,
                entries: vec![],
            },
            vm_seed_label: "CIDATA".into(),
            vm_seed_files: vec![OverlayFile::binary("gfl-agent", vec![9; 1024])],
            vm_seed_kernel_args: vec!["autoinstall".into()],
            l2g: None,
        };
        let slim = full.for_usb_flash();
        assert_eq!(slim.overlay_files, full.overlay_files);
        assert!(slim.vm_seed_files.is_empty());
        assert!(slim.vm_seed_kernel_args.is_empty());
    }
}
