//! Distro-agnostic adapter output consumed by the USB writer and the exporters.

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

/// A file that GoForLinux adds on top of the extracted official ISO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayFile {
    /// Path relative to the medium root, forward slashes, no leading slash (e.g. `gfl/seed/user-data`).
    pub path: String,
    #[serde(with = "base64_bytes")]
    pub contents: Vec<u8>,
    /// Hint for the Linux side (FAT32 has no permission bits; scripts are `chmod`ed on install).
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
    /// Pre-configured install that stops only at disk selection.
    SafeInstall,
    /// Plain live session, no changes to the machine.
    TryLive,
    /// Zero-touch install that erases the selected/largest disk.
    FullWipe,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootEntry {
    pub kind: BootEntryKind,
    /// English-only title (UEFI firmware fonts rarely render CJK glyphs).
    pub title: String,
    /// Kernel arguments appended to the distro's base arguments.
    pub extra_args: Vec<String>,
    /// Optional per-entry kernel path override when an installer entry uses a distinct kernel binary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel_override: Option<String>,
    /// Optional per-entry initrd path override when an installer entry uses a distinct initramfs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initrd_override: Option<String>,
    /// Additional initrd archive paths appended after the distro's initrd (GRUB multi-initrd).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_initrds: Vec<String>,
    /// Optional per-entry base kernel arguments override replacing the ISO's entry-0 base args.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_args_override: Option<Vec<String>>,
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
            kernel_override: None,
            initrd_override: None,
            extra_initrds: Vec::new(),
            base_args_override: None,
        }
    }

    pub fn with_extra_initrds(
        kind: BootEntryKind,
        title: impl Into<String>,
        extra_args: Vec<String>,
        extra_initrds: Vec<String>,
    ) -> Self {
        Self {
            kind,
            title: title.into(),
            extra_args,
            kernel_override: None,
            initrd_override: None,
            extra_initrds,
            base_args_override: None,
        }
    }
}

/// A GRUB menu description, rendered against the ISO's original `grub.cfg` at write time
/// (so kernel/initrd paths and base arguments always match the actual ISO).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootMenu {
    /// Which config files the signed GRUB reads (Ubuntu: `boot/grub/grub.cfg`;
    /// Fedora: `EFI/BOOT/grub.cfg` and `boot/grub2/grub.cfg`).
    pub grub_cfg_paths: Vec<String>,
    pub timeout_secs: u32,
    /// Fallback kernel path if it cannot be parsed from the original config.
    pub default_kernel: String,
    /// Fallback initrd path.
    pub default_initrd: String,
    /// Fallback kernel args before `---` (Ubuntu) / all args (Fedora).
    pub default_base_args: Vec<String>,
    /// Fallback args after the `---` separator (Ubuntu only; empty for Fedora).
    pub default_post_args: Vec<String>,
    /// Whether this distro uses the `---` separator convention.
    pub uses_triple_dash: bool,
    pub entries: Vec<BootEntry>,
}

/// Everything an adapter produces for one `UserIntent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedPayload {
    pub adapter_id: String,
    pub distro_id: String,
    /// USB volume label (always [`crate::VOLUME_LABEL`] today).
    pub volume_label: String,
    /// Files placed on the USB medium (under `gfl/`).
    pub overlay_files: Vec<OverlayFile>,
    pub boot_menu: BootMenu,
    /// Volume label for the tiny VM seed ISO (`CIDATA` for cloud-init, `OEMDRV` for Anaconda).
    pub vm_seed_label: String,
    /// Files placed at the root of the VM seed ISO.
    pub vm_seed_files: Vec<OverlayFile>,
    /// Kernel args a user must add when booting the official ISO with the VM seed attached.
    pub vm_seed_kernel_args: Vec<String>,
    /// `ventoy/ventoy.json` content for the Ventoy bundle export.
    pub ventoy_json: String,
    /// Files for the Ventoy bundle (relative to the Ventoy data partition root).
    pub ventoy_files: Vec<OverlayFile>,
}

impl GeneratedPayload {
    pub fn overlay(&self, path: &str) -> Option<&OverlayFile> {
        self.overlay_files.iter().find(|f| f.path == path)
    }

    /// Return a slim payload containing only the fields consumed by UEFI USB flashing
    /// (`overlay_files`, `boot_menu`, and metadata), omitting `vm_seed_files` and `ventoy_files`
    /// so duplicate multi-MiB embedded binaries are never sent across elevation IPC.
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
            ventoy_json: String::new(),
            ventoy_files: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_file_serializes_as_compact_base64_and_roundtrips() {
        let bin: Vec<u8> = (0u8..=255).cycle().take(3 * 1024 * 1024).collect();
        let file = OverlayFile::binary("gfl-togo/gfl-agent", bin.clone());
        let json = serde_json::to_vec(&file).expect("serialize OverlayFile");
        // Base64 expands 3 MiB to ~4.0 MiB (vs ~10.6 MiB for JSON integer arrays).
        assert!(
            json.len() < 4_300_000,
            "expected compact base64 JSON (<4.3 MB), got {} bytes",
            json.len()
        );
        let decoded: OverlayFile = serde_json::from_slice(&json).expect("deserialize OverlayFile");
        assert_eq!(decoded.path, "gfl-togo/gfl-agent");
        assert_eq!(decoded.contents, bin);
        assert!(!decoded.executable);
    }

    #[test]
    fn generated_payload_for_usb_flash_strips_ventoy_and_vm_seed_duplicates() {
        let full = GeneratedPayload {
            adapter_id: "ubuntu-autoinstall".into(),
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            volume_label: "GFLBOOT".into(),
            overlay_files: vec![OverlayFile::binary(
                "gfl/staged/00-gfl-agent",
                vec![1, 2, 3],
            )],
            boot_menu: BootMenu {
                grub_cfg_paths: vec!["boot/grub/grub.cfg".into()],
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
            ventoy_json: "{\"auto_install\":[]}".into(),
            ventoy_files: vec![OverlayFile::binary("bridge.tar.gz", vec![8; 1024])],
        };
        let slim = full.for_usb_flash();
        assert_eq!(slim.overlay_files, full.overlay_files);
        assert_eq!(slim.boot_menu, full.boot_menu);
        assert!(slim.vm_seed_files.is_empty());
        assert!(slim.vm_seed_kernel_args.is_empty());
        assert!(slim.ventoy_json.is_empty());
        assert!(slim.ventoy_files.is_empty());
    }
}
