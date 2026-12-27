//! Provisioning context: resolved mirrors & software, typed JSON plans (`0644 plan-meta.json` +
//! AEAD-encrypted `secrets.age`), and the static pure-Rust `gfl-agent` binary.

use std::collections::BTreeMap;

use gfl_schema::{
    DistroFamily, DistroSpec, L2G_NVIDIA_OPEN_PACKAGES, L2G_ZRAM_PACKAGE, L2gGptIds, OutputMode,
    ProxyMode, RemoteCatalog, ResolvedSoftware, SafetyMode, TargetPlanMeta, TargetPlanSecrets,
    UserIntent, region_tags,
};
use zeroize::Zeroize;

use crate::AdapterError;

pub const LIB_DIR: &str = "/usr/local/lib/goforlinux";
pub const GFL_AGENT_PATH: &str = "/usr/local/bin/gfl-agent";
pub const PLAN_META_PATH: &str = "/usr/local/lib/goforlinux/plan-meta.json";
pub const PLAN_SECRETS_PATH: &str = "/usr/local/lib/goforlinux/plan-secrets.json";
pub const SECRETS_AGE_PATH: &str = "/var/lib/gfl/staging/secrets.age";
pub const PAM_UNLOCK_CONFIG_PATH: &str = "/usr/share/pam-configs/goforlinux-unlock";
pub const FWUPD_CONF_PATH: &str = "/etc/fwupd/fwupd.conf";

pub const PAM_UNLOCK_CONFIG: &str = "\
Name: GoForLinux first-login encrypted secrets unlock
Default: yes
Priority: 0
Auth-Type: Additional
Auth:
\toptional\tpam_exec.so expose_authtok quiet /usr/local/bin/gfl-agent pam-unlock
";

/// `true` when a verified static musl `gfl-agent` ELF64 binary was embedded at compile time.
pub const GFL_AGENT_EMBEDDED: bool = matches!(env!("GFL_AGENT_EMBEDDED").as_bytes(), b"1");

/// Embedded static pure-Rust `x86_64-unknown-linux-musl` `gfl-agent` ELF binary built by `build.rs`.
pub const GFL_AGENT_BIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/gfl-agent.bin"));
pub const FIRSTBOOT_UNIT: &str = include_str!("../assets/gfl-firstboot.service");
pub const ONLINE_FINISH_UNIT: &str = include_str!("../assets/gfl-online-finish.service");
pub const L2G_ISOLATE_HOST_UNIT: &str = include_str!("../assets/gfl-l2g-isolate-host.service");
pub const FLATHUB_REPO: &str = include_str!("../assets/flathub.flatpakrepo");

pub const DOCTOR_WRAPPER: &str = "#!/bin/sh\nexec /usr/local/bin/gfl-agent doctor \"$@\"\n";
pub const NTFS_STEAM_WRAPPER: &str = "#!/bin/sh\nexec /usr/local/bin/gfl-agent ntfs-steam \"$@\"\n";
pub const NVIDIA_MOK_WRAPPER: &str =
    "#!/bin/sh\nexec /usr/local/bin/gfl-agent setup-nvidia-mok \"$@\"\n";

/// A file written into the installed system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledFile {
    /// Absolute path inside the target root.
    pub path: String,
    pub contents: Vec<u8>,
    pub mode: u32,
}

impl InstalledFile {
    pub(crate) fn new(path: impl Into<String>, contents: impl Into<Vec<u8>>, mode: u32) -> Self {
        Self {
            path: path.into(),
            contents: contents.into(),
            mode,
        }
    }
}

/// Deterministic per-drive identity & nonce attached to [`ProvisionContext`] for Linux To Go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct L2gContext {
    pub gpt_seed: String,
    pub ids: L2gGptIds,
    pub nonce: String,
}

/// Everything the Ubuntu adapter needs, resolved once.
#[derive(Clone)]
pub struct ProvisionContext {
    pub intent: UserIntent,
    pub distro: DistroSpec,
    pub family: DistroFamily,
    pub region_tags: Vec<String>,
    pub pkg_mirrors: Vec<String>,
    pub flathub_mirrors: Vec<String>,
    pub software: ResolvedSoftware,
    /// Optional login passphrase used to encrypt Wi-Fi/proxy secrets into `secrets.age`
    /// (`GFLSEC01`: Argon2id 64 MiB + ChaCha20-Poly1305) so zero plaintext credentials touch USB.
    pub secrets_passphrase: Option<String>,
    /// Verified SHA-256 hex digests of `P3 (GFL_VAULT)` SquashFS images pinned into `plan-meta.json`.
    pub vault_sha256: BTreeMap<String, String>,
    /// Present when targeting [`OutputMode::LinuxToGo`].
    pub l2g: Option<L2gContext>,
}

impl Drop for ProvisionContext {
    fn drop(&mut self) {
        if let Some(ref mut p) = self.secrets_passphrase {
            p.zeroize();
        }
    }
}

impl std::fmt::Debug for ProvisionContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProvisionContext")
            .field("intent", &self.intent.redacted())
            .field("distro_id", &self.distro.id)
            .field("family", &self.family)
            .field("region_tags", &self.region_tags)
            .field("pkg_mirrors", &self.pkg_mirrors)
            .field("flathub_mirrors", &self.flathub_mirrors)
            .field("software", &self.software)
            .field(
                "secrets_passphrase",
                &self.secrets_passphrase.as_ref().map(|_| "<redacted>"),
            )
            .field("vault_sha256", &self.vault_sha256)
            .finish()
    }
}

fn chain(
    catalog: &RemoteCatalog,
    distro: &DistroSpec,
    pool_id: &str,
    tested: &[String],
    tags: &[String],
    use_mirrors: bool,
) -> Result<Vec<String>, AdapterError> {
    let pool = catalog.pool(distro, pool_id)?;
    if !use_mirrors {
        if let Some(official) = pool.official() {
            return Ok(vec![official.base_url.clone()]);
        }
        if let Some(first) = pool.mirrors.first() {
            return Ok(vec![first.base_url.clone()]);
        }
        return Ok(Vec::new());
    }
    let mut out: Vec<String> = if tested.is_empty() {
        pool.default_order(tags)
    } else {
        tested
            .iter()
            .map(|u| u.trim_end_matches('/').to_string())
            .collect()
    };
    if let Some(official) = pool.official()
        && !out.contains(&official.base_url)
    {
        out.push(official.base_url.clone());
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|u| seen.insert(u.clone()));
    Ok(out)
}

impl ProvisionContext {
    pub fn build(
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
    ) -> Result<Self, AdapterError> {
        Self::build_with_passphrase(intent, distro, catalog, None)
    }

    pub fn build_with_passphrase(
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
        secrets_passphrase: Option<&str>,
    ) -> Result<Self, AdapterError> {
        Self::build_with_options(intent, distro, catalog, secrets_passphrase, BTreeMap::new())
    }

    pub fn build_with_options(
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
        secrets_passphrase: Option<&str>,
        vault_sha256: BTreeMap<String, String>,
    ) -> Result<Self, AdapterError> {
        let tags = region_tags(
            intent.localization.region_profile,
            &intent.localization.timezone,
        );
        let m = &intent.mirrors;
        let use_mirrors = m.use_mirrors;
        let pkg_mirrors = chain(
            catalog,
            distro,
            &distro.pools.pkg,
            &m.pkg,
            &tags,
            use_mirrors,
        )?;
        let flathub_mirrors = chain(
            catalog,
            distro,
            &distro.pools.flathub,
            &m.flathub,
            &tags,
            use_mirrors,
        )?;
        let software = catalog.resolve_software_for_distro(intent, distro)?;
        Ok(Self {
            intent: intent.clone(),
            distro: distro.clone(),
            family: distro.family,
            region_tags: tags,
            pkg_mirrors,
            flathub_mirrors,
            software,
            secrets_passphrase: secrets_passphrase
                .filter(|p| !p.is_empty())
                .map(ToOwned::to_owned),
            vault_sha256,
            l2g: None,
        })
    }

    pub fn with_l2g_context(mut self, l2g: L2gContext) -> Self {
        self.l2g = Some(l2g);
        self
    }

    /// Returns `true` when secrets will be sealed into `secrets.age` (zero plaintext credentials on USB).
    pub fn uses_sealed_secrets(&self) -> bool {
        self.secrets_passphrase.is_some() && !self.build_plan_secrets().is_empty()
    }

    pub fn gaming(&self) -> bool {
        self.software.gaming_ready || self.intent.experience.gaming_ready
    }

    pub fn recipe_share_url(&self) -> String {
        let recipe = gfl_schema::GflRecipe::from_intent(&self.intent, None, None);
        match recipe.to_share_code() {
            Ok(code) => format!("https://beingnoability.github.io/GoForLinux/#r={code}"),
            Err(_) => "https://beingnoability.github.io/GoForLinux/".to_string(),
        }
    }

    /// Build the strictly secret-free `0644` `TargetPlanMeta` JSON contract.
    pub fn build_plan_meta(&self) -> TargetPlanMeta {
        let i = &self.intent;
        let x = &i.experience;

        let mut apt_packages = self.software.apt_packages.clone();
        let is_l2g = self.l2g.is_some() || i.output.mode == OutputMode::LinuxToGo;
        if is_l2g {
            if !apt_packages.iter().any(|p| p == L2G_ZRAM_PACKAGE) {
                apt_packages.push(L2G_ZRAM_PACKAGE.to_string());
            }
            if x.togo_nvidia_open {
                for &pkg in L2G_NVIDIA_OPEN_PACKAGES {
                    if !apt_packages.iter().any(|p| p == pkg) {
                        apt_packages.push(pkg.to_string());
                    }
                }
            }
        }
        let vendor_apt_repos = self.software.vendor_apt_repos.clone();
        let online_guided = self.software.online_guided.clone();

        let default_browser_desktop = x
            .default_browser
            .desktop_file()
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                if vendor_apt_repos.iter().any(|r| r.id == "chrome") {
                    "google-chrome.desktop".to_string()
                } else if vendor_apt_repos.iter().any(|r| r.id == "edge") {
                    "microsoft-edge.desktop".to_string()
                } else if x.zero_snap_experience
                    || self
                        .software
                        .flatpak_ids
                        .iter()
                        .any(|id| id == "org.mozilla.firefox")
                {
                    "org.mozilla.firefox.desktop".to_string()
                } else {
                    String::new()
                }
            });

        TargetPlanMeta {
            schema_version: 2,
            gfl_version: env!("CARGO_PKG_VERSION").to_string(),
            distro_id: self.distro.id.clone(),
            family: self.family,
            dualboot_safe: !is_l2g && i.target.safety_mode == SafetyMode::InteractiveStorage,
            ubuntu_codename: self.distro.codename.clone(),
            region: i.localization.region_profile,
            username: i.identity.username.clone(),
            display_name: i.identity.display_name.clone(),
            hostname: i.identity.hostname.clone(),
            locale: i.localization.locale.clone(),
            timezone: i.localization.timezone.clone(),
            keyboard_layout: i.localization.keyboard_layout.clone(),
            keyboard_variant: i.localization.keyboard_variant.clone(),
            ime_preset: x.ime_preset,
            shuangpin_schema: x.shuangpin_schema,
            cjk_font_tuning: x.cjk_font_tuning,
            multimedia_codecs: x.multimedia_codecs,
            auto_gpu_driver: !is_l2g && x.auto_gpu_driver,
            gaming_ready: self.gaming(),
            desktop_layout: x.desktop_layout,
            color_scheme: x.color_scheme,
            accent_color: x.accent_color,
            wallpaper_preset: x.wallpaper_preset,
            night_light: x.night_light,
            show_battery_percentage: x.show_battery_percentage,
            clock_format: x.clock_format,
            touchpad_tap_to_click: x.touchpad_tap_to_click,
            touchpad_natural_scroll: x.touchpad_natural_scroll,
            caps_lock_remap: x.caps_lock_remap,
            text_scale: x.text_scale,
            user_shell: x.user_shell,
            terminal_font: x.terminal_font,
            terminal_palette: x.terminal_palette,
            dualboot_default_os: x.dualboot_default_os,
            git_name: i
                .identity
                .git_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned),
            git_email: i
                .identity
                .git_email
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned),
            zero_snap_experience: x.zero_snap_experience,
            default_browser_desktop,
            dev_toolchain: x.dev_toolchain,
            container_runtime: x.container_runtime,
            recipe_share_url: self.recipe_share_url(),
            auto_login: i.identity.auto_login,
            enable_ssh_server: i.identity.enable_ssh_server,
            ssh_authorized_keys: i.identity.ssh_authorized_keys.clone(),
            use_mirrors: i.mirrors.use_mirrors,
            pkg_mirrors: self.pkg_mirrors.clone(),
            flathub_mirrors: self.flathub_mirrors.clone(),
            apt_packages,
            online_apt_packages: self.software.online_apt_packages.clone(),
            vendor_apt_repos,
            flatpak_ids: self.software.flatpak_ids.clone(),
            needs_ffmpeg_full: self.software.needs_ffmpeg_full,
            online_guided,
            target_disk_serial: if is_l2g {
                None
            } else {
                i.target.target_disk_serial.clone()
            },
            vault_sha256: self.vault_sha256.clone(),
            linux_to_go: is_l2g,
            togo_disk_guid: self.l2g.as_ref().map(|c| c.ids.disk_guid.clone()),
            togo_p1_partuuid: self.l2g.as_ref().map(|c| c.ids.p1_partuuid.clone()),
            togo_p2_partuuid: self.l2g.as_ref().map(|c| c.ids.p2_partuuid.clone()),
            togo_p3_partuuid: self.l2g.as_ref().map(|c| c.ids.p3_partuuid.clone()),
            togo_p4_partuuid: self.l2g.as_ref().map(|c| c.ids.p4_partuuid.clone()),
            togo_root_fs_uuid: self.l2g.as_ref().map(|c| c.ids.root_fs_uuid.clone()),
            togo_nonce: self.l2g.as_ref().map(|c| c.nonce.clone()),
            togo_nvidia_open: is_l2g && x.togo_nvidia_open,
        }
    }

    /// Build the root-only `0600` `TargetPlanSecrets` JSON contract.
    pub fn build_plan_secrets(&self) -> TargetPlanSecrets {
        let p = &self.intent.network.proxy;
        let propagate = p.mode == ProxyMode::Manual && p.apply_to_target;
        let proxy_http = if propagate {
            p.http_url
                .as_deref()
                .map(str::trim)
                .filter(|s| gfl_schema::is_routable_target_proxy_url(s))
                .map(ToOwned::to_owned)
        } else {
            None
        };
        let proxy_https = if propagate {
            p.https_url
                .as_deref()
                .map(str::trim)
                .filter(|s| gfl_schema::is_routable_target_proxy_url(s))
                .map(ToOwned::to_owned)
                .or_else(|| proxy_http.clone())
        } else {
            None
        };
        let no_proxy = if proxy_http.is_some() || proxy_https.is_some() {
            p.no_proxy.clone()
        } else {
            String::new()
        };
        TargetPlanSecrets {
            wifi: self.intent.network.wifi.clone(),
            proxy_http,
            proxy_https,
            no_proxy,
        }
    }

    pub fn render_plan_meta_json(&self) -> String {
        serde_json::to_string_pretty(&self.build_plan_meta()).unwrap_or_else(|_| "{}".into()) + "\n"
    }

    pub fn render_plan_secrets_json(&self) -> String {
        serde_json::to_string_pretty(&self.build_plan_secrets()).unwrap_or_else(|_| "{}".into())
            + "\n"
    }

    pub fn installed_config_files(&self) -> Result<Vec<InstalledFile>, AdapterError> {
        let mut files = vec![
            InstalledFile::new(PLAN_META_PATH, self.render_plan_meta_json(), 0o644),
            InstalledFile::new(
                format!("{LIB_DIR}/gfl-firstboot.service"),
                FIRSTBOOT_UNIT,
                0o644,
            ),
            InstalledFile::new(
                format!("{LIB_DIR}/gfl-online-finish.service"),
                ONLINE_FINISH_UNIT,
                0o644,
            ),
            InstalledFile::new(
                format!("{LIB_DIR}/flathub.flatpakrepo"),
                FLATHUB_REPO,
                0o644,
            ),
            InstalledFile::new("/usr/local/bin/gfl-doctor", DOCTOR_WRAPPER, 0o755),
            InstalledFile::new(
                "/usr/local/bin/gfl-ntfs-steam-helper",
                NTFS_STEAM_WRAPPER,
                0o755,
            ),
            InstalledFile::new(
                "/usr/local/bin/gfl-setup-nvidia-mok",
                NVIDIA_MOK_WRAPPER,
                0o755,
            ),
            InstalledFile::new(
                "/usr/share/goforlinux/setup-receipt.html",
                crate::receipt::render_setup_receipt_html(self),
                0o644,
            ),
            InstalledFile::new(
                "/usr/share/applications/goforlinux-receipt.desktop",
                crate::receipt::render_setup_receipt_desktop(),
                0o644,
            ),
        ];

        if self.l2g.is_some() || self.intent.output.mode == OutputMode::LinuxToGo {
            files.push(InstalledFile::new(
                "/etc/systemd/system/gfl-l2g-isolate-host.service",
                L2G_ISOLATE_HOST_UNIT,
                0o644,
            ));
        }

        let secrets = self.build_plan_secrets();
        if !secrets.is_empty() {
            // Fail-closed Article II invariant: NEVER fall back to writing plaintext Wi-Fi PSKs
            // or proxy credentials onto world-readable FAT32 `P1 (CIDATA)`!
            let passphrase = self.secrets_passphrase.as_deref().ok_or_else(|| {
                AdapterError::Render(
                    "Wi-Fi or proxy credentials require a login passphrase to seal `secrets.age` (plaintext credentials on FAT32 USB are forbidden)".into(),
                )
            })?;
            let sealed = gfl_schema::seal_secrets(&secrets, passphrase)
                .map_err(|e| AdapterError::Render(format!("failed to seal secrets.age: {e}")))?;
            files.push(InstalledFile::new(SECRETS_AGE_PATH, sealed, 0o600));
            files.push(InstalledFile::new(
                PAM_UNLOCK_CONFIG_PATH,
                PAM_UNLOCK_CONFIG,
                0o644,
            ));
        }
        Ok(files)
    }

    pub fn installed_files(&self) -> Result<Vec<InstalledFile>, AdapterError> {
        let mut files = self.installed_config_files()?;
        files.push(InstalledFile::new(GFL_AGENT_PATH, GFL_AGENT_BIN, 0o755));
        Ok(files)
    }

    pub fn config_digest(&self) -> String {
        use sha2::{Digest, Sha256};
        let json = serde_json::to_vec(&self.intent).unwrap_or_default();
        hex::encode(&Sha256::digest(&json)[..6])
    }

    pub fn medium_readme(&self) -> String {
        if self.l2g.is_some() || self.intent.output.mode == OutputMode::LinuxToGo {
            return format!(
                "GoForLinux Portable Linux To Go Drive\n=====================================\n\n\
                 Distribution : {name} ({id})\n\
                 Created by   : GoForLinux {ver}\n\n\
                 How to boot safely on any UEFI x86_64 PC (zero changes to host disks or BIOS NVRAM):\n\
                 1. Plug this portable SSD into any UEFI PC and open the one-time boot menu\n\
                    (F12 / F11 / F8 / Esc / F2) to pick this USB drive — Windows BitLocker stays untouched.\n\
                 2. On first boot, GoForLinux automatically initializes your persistent Ubuntu root\n\
                    on Partition 4 (~2-4 min), then reboots straight into your portable GNOME 50 desktop.\n\
                 3. Partition 3 (GFL_VAULT) becomes a Windows / macOS / Linux cross-OS shared drive.\n\
                 4. Partition 2 keeps the untouched Ubuntu ISO permanently for offline Rescue / Factory Reset.\n",
                name = self.distro.name,
                id = self.distro.id,
                ver = env!("CARGO_PKG_VERSION"),
            );
        }
        format!(
            "GoForLinux boot medium\n======================\n\n\
             Distribution : {name} ({id})\n\
             Created by   : GoForLinux {ver}\n\n\
             Boot this USB stick in UEFI mode (F12 / F11 / F8 / Esc / F2 at power-on, depending\n\
             on your PC brand) and pick one of the GoForLinux entries:\n\n\
             * Safe Preconfigured Install - everything is automatic except choosing the disk.\n\
             * Try Live Desktop           - test Linux without changing anything on this PC.\n\
             * Full Unattended Wipe       - only present if you enabled it; ERASES THE DISK.\n\n\
             Post-install utilities on your new Linux system:\n\
             - gfl-doctor                 : one-command health check for drivers, dual-boot & apps\n\
             - gfl-ntfs-steam-helper      : link Steam Proton prefixes safely for Windows NTFS drives\n",
            name = self.distro.name,
            id = self.distro.id,
            ver = env!("CARGO_PKG_VERSION"),
        )
    }
}
