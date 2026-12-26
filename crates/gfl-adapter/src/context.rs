//! Distro-independent provisioning context: resolved mirrors and software, typed JSON plans
//! (`0644 plan-meta.json` + `0600 plan-secrets.json`), and the static pure-Rust `gfl-agent` binary.

use std::collections::BTreeMap;

use gfl_schema::{
    AppInstaller, DirectPackagePlan, DistroFamily, DistroSpec, OutputMode, ProxyMode,
    RegionProfile, RemoteCatalog, ResolvedSoftware, SafetyMode, TargetPlanMeta, TargetPlanSecrets,
    UserIntent, region_tags,
};

use crate::AdapterError;
use crate::nm::{NM_CONNECTION_PATH, render_wifi_keyfile};

pub const LIB_DIR: &str = "/usr/local/lib/goforlinux";
pub const GFL_AGENT_PATH: &str = "/usr/local/bin/gfl-agent";
pub const PLAN_META_PATH: &str = "/usr/local/lib/goforlinux/plan-meta.json";
pub const PLAN_SECRETS_PATH: &str = "/usr/local/lib/goforlinux/plan-secrets.json";

/// `true` when a verified static musl `gfl-agent` ELF64 binary was embedded at compile time.
pub const GFL_AGENT_EMBEDDED: bool = matches!(env!("GFL_AGENT_EMBEDDED").as_bytes(), b"1");

/// Embedded static pure-Rust `x86_64-unknown-linux-musl` `gfl-agent` ELF binary built by `build.rs`.
pub const GFL_AGENT_BIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/gfl-agent.bin"));
pub const FIRSTBOOT_UNIT: &str = include_str!("../assets/gfl-firstboot.service");
pub const FLATHUB_REPO: &str = include_str!("../assets/flathub.flatpakrepo");
pub const TOGO_EARLY_UNIT: &str = include_str!("../assets/gfl-togo-early.service");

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

    pub fn dir(&self) -> &str {
        self.path
            .rsplit_once('/')
            .map(|(d, _)| d)
            .filter(|d| !d.is_empty())
            .unwrap_or("/")
    }
}

/// Everything an adapter needs, resolved once.
#[derive(Debug, Clone)]
pub struct ProvisionContext {
    pub intent: UserIntent,
    pub distro: DistroSpec,
    pub family: DistroFamily,
    pub region_tags: Vec<String>,
    pub pkg_mirrors: Vec<String>,
    pub rpmfusion_mirrors: Vec<String>,
    pub flathub_mirrors: Vec<String>,
    pub software: ResolvedSoftware,
    /// Host-side SHA-256 hashes computed when pre-downloading direct `.deb`/`.rpm` packages
    /// into `GFLCACHE/direct/`, pinned into `plan-meta.json` (`direct_packages[].sha256`).
    pub pinned_direct_shas: BTreeMap<String, String>,
}

/// Use the speed-tested chain if present, else the catalog's regional order; always make
/// sure the pool's official endpoint is the final fallback. When `use_mirrors == false`,
/// strictly return ONLY the official upstream endpoint (zero third-party mirrors).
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
        let rpmfusion_mirrors = match &distro.pools.rpmfusion {
            Some(p) => chain(catalog, distro, p, &m.rpmfusion, &tags, use_mirrors)?,
            None => Vec::new(),
        };
        let software = catalog.resolve_software_for_distro(intent, distro)?;
        Ok(Self {
            intent: intent.clone(),
            distro: distro.clone(),
            family: distro.family,
            region_tags: tags,
            pkg_mirrors,
            rpmfusion_mirrors,
            flathub_mirrors,
            software,
            pinned_direct_shas: BTreeMap::new(),
        })
    }

    pub fn with_pinned_direct_shas(mut self, pinned_direct_shas: BTreeMap<String, String>) -> Self {
        self.pinned_direct_shas = pinned_direct_shas;
        self
    }

    pub fn is_atomic(&self) -> bool {
        self.distro.adapter == "fedora-atomic-v1"
    }

    pub fn gaming(&self) -> bool {
        self.software.gaming_ready || self.intent.experience.gaming_ready
    }

    pub fn ventoy_profile_slug(&self) -> String {
        compute_ventoy_profile_slug(
            &self.intent.identity.username,
            &self.intent.identity.hostname,
        )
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
        let is_togo = i.output.mode == OutputMode::LinuxToGo;

        let mut apt_packages = Vec::new();
        let mut dnf_packages = Vec::new();
        let mut needs_rpmfusion = false;
        let mut direct_packages = Vec::new();
        for app in &self.software.native {
            match &app.installer {
                AppInstaller::Apt { packages } => apt_packages.extend(packages.iter().cloned()),
                AppInstaller::Dnf {
                    packages,
                    needs_rpmfusion: rf,
                } => {
                    dnf_packages.extend(packages.iter().cloned());
                    needs_rpmfusion |= *rf;
                }
                AppInstaller::DirectDeb { url, sha256 } => {
                    let resolved = sha256
                        .clone()
                        .filter(|s| !s.is_empty())
                        .or_else(|| self.pinned_direct_shas.get(&app.id).cloned())
                        .filter(|s| !s.is_empty());
                    direct_packages.push(DirectPackagePlan {
                        id: app.id.clone(),
                        ext: "deb".into(),
                        url: url.clone(),
                        sha256: resolved,
                    });
                }
                AppInstaller::DirectRpm { url, sha256 } => {
                    let resolved = sha256
                        .clone()
                        .filter(|s| !s.is_empty())
                        .or_else(|| self.pinned_direct_shas.get(&app.id).cloned())
                        .filter(|s| !s.is_empty());
                    direct_packages.push(DirectPackagePlan {
                        id: app.id.clone(),
                        ext: "rpm".into(),
                        url: url.clone(),
                        sha256: resolved,
                    });
                }
                AppInstaller::Flatpak { .. } => {}
            }
        }

        TargetPlanMeta {
            schema_version: 1,
            gfl_version: env!("CARGO_PKG_VERSION").to_string(),
            distro_id: self.distro.id.clone(),
            family: self.family,
            is_atomic: self.is_atomic(),
            is_togo,
            dualboot_safe: !is_togo && i.target.safety_mode == SafetyMode::InteractiveStorage,
            ubuntu_codename: self.distro.codename.clone(),
            fedora_version: self.distro.version.clone(),
            region: i.localization.region_profile,
            username: i.identity.username.clone(),
            display_name: i.identity.display_name.clone(),
            hostname: i.identity.hostname.clone(),
            locale: i.localization.locale.clone(),
            timezone: i.localization.timezone.clone(),
            keyboard_layout: i.localization.keyboard_layout.clone(),
            keyboard_variant: i.localization.keyboard_variant.clone(),
            ime_preset: x.ime_preset,
            cjk_font_tuning: x.cjk_font_tuning,
            multimedia_codecs: x.multimedia_codecs,
            auto_gpu_driver: x.auto_gpu_driver,
            gaming_ready: self.gaming(),
            windows_like_desktop: x.windows_like_desktop,
            dev_toolchain: x.dev_toolchain,
            container_runtime: x.container_runtime,
            dotfiles_repo: x.dotfiles_repo.clone(),
            recipe_share_url: self.recipe_share_url(),
            auto_login: i.identity.auto_login,
            enable_ssh_server: i.identity.enable_ssh_server,
            ssh_authorized_keys: i.identity.ssh_authorized_keys.clone(),
            use_mirrors: i.mirrors.use_mirrors,
            dnf_override: i.mirrors.use_mirrors
                && !matches!(i.localization.region_profile, RegionProfile::Global),
            pkg_mirrors: self.pkg_mirrors.clone(),
            rpmfusion_mirrors: self.rpmfusion_mirrors.clone(),
            flathub_mirrors: self.flathub_mirrors.clone(),
            apt_packages,
            dnf_packages,
            needs_rpmfusion,
            direct_packages,
            flatpak_ids: self.software.flatpak_ids.clone(),
        }
    }

    /// Build the root-only `0600` `TargetPlanSecrets` JSON contract.
    ///
    /// Target proxies are emitted ONLY when `mode == Manual && apply_to_target == true` AND the
    /// URL passes `gfl_schema::is_routable_target_proxy_url` (fail-closed against loopback /
    /// link-local host proxies).
    pub fn build_plan_secrets(&self, include_togo_password: bool) -> TargetPlanSecrets {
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
            proxy_http,
            proxy_https,
            no_proxy,
            password_sha512: if include_togo_password {
                Some(self.intent.identity.password_sha512.clone())
            } else {
                None
            },
        }
    }

    pub fn render_plan_meta_json(&self) -> String {
        serde_json::to_string_pretty(&self.build_plan_meta()).unwrap_or_else(|_| "{}".into()) + "\n"
    }

    pub fn render_plan_secrets_json(&self, include_togo_password: bool) -> String {
        serde_json::to_string_pretty(&self.build_plan_secrets(include_togo_password))
            .unwrap_or_else(|_| "{}".into())
            + "\n"
    }

    /// Small text/JSON config files written into the target system (excluding the static
    /// `gfl-agent` binary, which is delivered directly via staged payload / `updates.img` /
    /// Ventoy `injection` archive to keep YAML/Kickstart templates small).
    pub fn installed_config_files(&self) -> Vec<InstalledFile> {
        let (receipt_html_path, receipt_desktop_path, receipt_desktop_body) = if self.is_atomic() {
            let html = "/usr/local/share/goforlinux/setup-receipt.html";
            (
                html,
                "/usr/local/share/applications/goforlinux-receipt.desktop",
                crate::receipt::render_setup_receipt_desktop_for_path(html),
            )
        } else {
            (
                "/usr/share/goforlinux/setup-receipt.html",
                "/usr/share/applications/goforlinux-receipt.desktop",
                crate::receipt::render_setup_receipt_desktop().to_string(),
            )
        };
        let mut files = vec![
            InstalledFile::new(PLAN_META_PATH, self.render_plan_meta_json(), 0o644),
            InstalledFile::new(
                PLAN_SECRETS_PATH,
                self.render_plan_secrets_json(false),
                0o600,
            ),
            InstalledFile::new(
                format!("{LIB_DIR}/gfl-firstboot.service"),
                FIRSTBOOT_UNIT,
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
                receipt_html_path,
                crate::receipt::render_setup_receipt_html(self),
                0o644,
            ),
            InstalledFile::new(receipt_desktop_path, receipt_desktop_body, 0o644),
        ];
        if let Some(w) = &self.intent.network.wifi {
            files.push(InstalledFile::new(
                NM_CONNECTION_PATH,
                render_wifi_keyfile(w),
                0o600,
            ));
        }
        files
    }

    /// Full set of files installed into the target system, including the static `gfl-agent` binary.
    pub fn installed_files(&self) -> Vec<InstalledFile> {
        let mut files = self.installed_config_files();
        files.push(InstalledFile::new(GFL_AGENT_PATH, GFL_AGENT_BIN, 0o755));
        files
    }

    pub fn config_digest(&self) -> String {
        use sha2::{Digest, Sha256};
        let json = serde_json::to_vec(&self.intent).unwrap_or_default();
        hex::encode(&Sha256::digest(&json)[..6])
    }

    pub fn medium_readme(&self) -> String {
        let wifi_note = if self.intent.network.wifi.is_some() {
            "\nSECURITY NOTE: this USB stick contains your Wi-Fi password (inside the install\n\
             configuration) so the new system can connect automatically. Re-format the stick\n\
             or delete the gfl/ folder after installation if you lend it to someone.\n"
        } else {
            ""
        };
        format!(
            "GoForLinux boot medium\n======================\n\n\
             Distribution : {name} ({id})\n\
             Created by   : GoForLinux {ver}\n\n\
             Boot this USB stick in UEFI mode (F12 / F11 / F8 / Esc / F2 at power-on, depending\n\
             on your PC brand) and pick one of the GoForLinux entries:\n\n\
             * Safe Preconfigured Install - everything is automatic except choosing the disk.\n\
             * Try Live Desktop           - test Linux without changing anything on this PC.\n\
             * Full Unattended Wipe       - only present if you enabled it; ERASES THE DISK.\n\
             {wifi_note}\n\
             Post-install utilities on your new Linux system:\n\
             - gfl-doctor                 : one-command health check for drivers, dual-boot & apps\n\
             - gfl-ntfs-steam-helper      : link Steam Proton prefixes safely for Windows NTFS drives\n\n\
             Files in this folder:\n\
             - seed/, seed-wipe/ or ks-*.cfg + updates-*.img : unattended installer configuration\n\
             - intent.redacted.json                          : your choices, secrets removed\n",
            name = self.distro.name,
            id = self.distro.id,
            ver = env!("CARGO_PKG_VERSION"),
        )
    }
}

/// Pure helper computing the deterministic Ventoy `[a-z0-9-]` profile slug for `(username, hostname)`.
pub fn compute_ventoy_profile_slug(username: &str, hostname: &str) -> String {
    fn clean_token(raw: &str) -> String {
        let mut out = String::new();
        let mut prev_dash = false;
        for c in raw.chars() {
            let lc = c.to_ascii_lowercase();
            if lc.is_ascii_alphanumeric() {
                out.push(lc);
                prev_dash = false;
            } else if !prev_dash && !out.is_empty() {
                out.push('-');
                prev_dash = true;
            }
        }
        out.trim_matches('-').to_string()
    }

    let u = clean_token(username);
    let h = clean_token(hostname);
    let base_u = if u.is_empty() {
        "profile".to_string()
    } else {
        u
    };
    let default_hosts = [
        format!("{base_u}-pc"),
        format!("{base_u}-linux"),
        format!("{base_u}-linux-pc"),
        base_u.clone(),
    ];
    let combined = if h.is_empty() || default_hosts.contains(&h) {
        base_u
    } else if let Some(rest) = h.strip_prefix(&format!("{base_u}-")) {
        format!("{base_u}-{rest}")
    } else {
        format!("{base_u}-{h}")
    };
    let clipped = if combined.len() <= 36 {
        combined
    } else {
        combined[..36].trim_end_matches('-').to_string()
    };
    if clipped.is_empty() {
        "profile".to_string()
    } else {
        clipped
    }
}
