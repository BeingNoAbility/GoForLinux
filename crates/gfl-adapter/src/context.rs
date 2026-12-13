//! Distro-independent provisioning context: resolved mirrors and software, plus the
//! files installed into the target system (`/usr/local/lib/goforlinux/...` and `/usr/local/bin/...`).

use std::collections::BTreeMap;

use gfl_schema::{
    AppInstaller, DistroFamily, DistroSpec, OutputMode, ProxyMode, RegionProfile, RemoteCatalog,
    ResolvedSoftware, UserIntent, region_tags,
};

use crate::AdapterError;
use crate::nm::{NM_CONNECTION_PATH, render_wifi_keyfile};
use crate::shell::EnvFile;

pub const LIB_DIR: &str = "/usr/local/lib/goforlinux";

pub const LIB_SH: &str = include_str!("../assets/lib.sh");
pub const PROVISION_SH: &str = include_str!("../assets/provision.sh");
pub const DISTRO_UBUNTU_SH: &str = include_str!("../assets/distro-ubuntu.sh");
pub const DISTRO_FEDORA_SH: &str = include_str!("../assets/distro-fedora.sh");
pub const DISTRO_FEDORA_ATOMIC_SH: &str = include_str!("../assets/distro-fedora-atomic.sh");
pub const DOCTOR_SH: &str = include_str!("../assets/gfl-doctor.sh");
pub const NTFS_STEAM_SH: &str = include_str!("../assets/gfl-ntfs-steam-helper.sh");
pub const FIRSTBOOT_UNIT: &str = include_str!("../assets/gfl-firstboot.service");
pub const FLATHUB_REPO: &str = include_str!("../assets/flathub.flatpakrepo");
pub const TOGO_INIT_SH: &str = include_str!("../assets/gfl-togo-init.sh");
pub const TOGO_EARLY_UNIT: &str = include_str!("../assets/gfl-togo-early.service");

/// A file written into the installed system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledFile {
    /// Absolute path inside the target root.
    pub path: String,
    pub contents: Vec<u8>,
    pub mode: u32,
}

impl InstalledFile {
    fn new(path: impl Into<String>, contents: impl Into<Vec<u8>>, mode: u32) -> Self {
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
    /// into `GFLCACHE/direct/`, pinned into `0600 gfl.env` (`GFL_DIRECT_SHA256`) so the target
    /// Linux installer verifies exact package integrity even when the catalog omits static hashes.
    pub pinned_direct_shas: BTreeMap<String, String>,
}

/// Use the speed-tested chain if present, else the catalog's regional order; always make
/// sure the pool's official endpoint is the final fallback.
fn chain(
    catalog: &RemoteCatalog,
    distro: &DistroSpec,
    pool_id: &str,
    tested: &[String],
    tags: &[String],
) -> Result<Vec<String>, AdapterError> {
    let pool = catalog.pool(distro, pool_id)?;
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
        let pkg_mirrors = chain(catalog, distro, &distro.pools.pkg, &m.pkg, &tags)?;
        let flathub_mirrors = chain(catalog, distro, &distro.pools.flathub, &m.flathub, &tags)?;
        let rpmfusion_mirrors = match &distro.pools.rpmfusion {
            Some(p) => chain(catalog, distro, p, &m.rpmfusion, &tags)?,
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

    /// Attach host-pinned SHA-256 digests (`app_id -> hex_sha256`) for `DirectDeb` / `DirectRpm`
    /// packages staged into `GFLCACHE`.
    pub fn with_pinned_direct_shas(mut self, pinned_direct_shas: BTreeMap<String, String>) -> Self {
        self.pinned_direct_shas = pinned_direct_shas;
        self
    }

    /// `true` when targeting an immutable OSTree / `bootc` distro (`fedora-atomic-v1`, e.g. Bazzite).
    pub fn is_atomic(&self) -> bool {
        self.distro.adapter == "fedora-atomic-v1"
    }

    pub fn gaming(&self) -> bool {
        self.software.gaming_ready || self.intent.experience.gaming_ready
    }

    /// Deterministic, path-safe `[a-z0-9-]` slug identifying this setup profile on a multi-recipe
    /// Ventoy stick (for example `"alex"` or `"alex-devrig"`).
    pub fn ventoy_profile_slug(&self) -> String {
        compute_ventoy_profile_slug(
            &self.intent.identity.username,
            &self.intent.identity.hostname,
        )
    }

    /// Zero-secret `#r=<base64url>` Online Recipe Workshop URL representing this exact distro,
    /// region, experience, and software stack.
    pub fn recipe_share_url(&self) -> String {
        let recipe = gfl_schema::GflRecipe::from_intent(&self.intent, None, None);
        match recipe.to_share_code() {
            Ok(code) => format!("https://beingnoability.github.io/GoForLinux/#r={code}"),
            Err(_) => "https://beingnoability.github.io/GoForLinux/".to_string(),
        }
    }

    /// Distro provisioning backend script `(filename, contents)`.
    pub fn distro_script(&self) -> (&'static str, &'static str) {
        if self.is_atomic() {
            ("distro-fedora-atomic.sh", DISTRO_FEDORA_ATOMIC_SH)
        } else {
            match self.family {
                DistroFamily::Ubuntu => ("distro-ubuntu.sh", DISTRO_UBUNTU_SH),
                DistroFamily::Fedora => ("distro-fedora.sh", DISTRO_FEDORA_SH),
            }
        }
    }

    /// `gfl.env`: the only file carrying user-specific values into the scripts.
    pub fn render_env(&self) -> String {
        let i = &self.intent;
        let x = &i.experience;
        let is_togo = i.output.mode == OutputMode::LinuxToGo;
        let mut e = EnvFile::new(&format!(
            "GoForLinux provisioning values (generated; sourced by provision.sh).\n\
             distro: {} | region: {}",
            self.distro.id,
            i.localization.region_profile.as_str()
        ));
        e.var("GFL_VERSION", env!("CARGO_PKG_VERSION"))
            .var(
                "GFL_FAMILY",
                if self.is_atomic() {
                    "fedora-atomic"
                } else {
                    match self.family {
                        DistroFamily::Ubuntu => "ubuntu",
                        DistroFamily::Fedora => "fedora",
                    }
                },
            )
            .var("GFL_DISTRO_ID", &self.distro.id)
            .var(
                "GFL_UBUNTU_CODENAME",
                self.distro.codename.as_deref().unwrap_or(""),
            )
            .var("GFL_FEDORA_VERSION", &self.distro.version)
            .var("GFL_REGION", i.localization.region_profile.as_str())
            .var("GFL_USERNAME", &i.identity.username)
            .var("GFL_DISPLAY_NAME", &i.identity.display_name)
            .var("GFL_HOSTNAME", &i.identity.hostname)
            .var("GFL_LOCALE", &i.localization.locale)
            .var("GFL_TIMEZONE", &i.localization.timezone)
            .var("GFL_KEYBOARD_LAYOUT", &i.localization.keyboard_layout)
            .var(
                "GFL_KEYBOARD_VARIANT",
                i.localization.keyboard_variant.as_deref().unwrap_or(""),
            )
            .var("GFL_IME", x.ime_preset.as_str())
            .flag("GFL_CJK_FONTS", x.cjk_font_tuning)
            .flag("GFL_CODECS", x.multimedia_codecs)
            .flag("GFL_AUTO_GPU", x.auto_gpu_driver)
            .flag("GFL_GAMING", self.gaming())
            .flag("GFL_WINDOWS_LIKE", x.windows_like_desktop)
            .flag("GFL_DEV_TOOLCHAIN", x.dev_toolchain)
            .var("GFL_CONTAINER_RUNTIME", x.container_runtime.as_str())
            .flag("GFL_ATOMIC", self.is_atomic())
            .flag("GFL_TOGO", is_togo)
            .var(
                "GFL_DOTFILES_REPO",
                x.dotfiles_repo.as_deref().unwrap_or(""),
            )
            .var("GFL_RECIPE_SHARE_URL", &self.recipe_share_url())
            .flag("GFL_AUTOLOGIN", i.identity.auto_login)
            .flag("GFL_SSH_SERVER", i.identity.enable_ssh_server)
            .flag(
                "GFL_DUALBOOT_SAFE",
                !is_togo && i.target.safety_mode == gfl_schema::SafetyMode::InteractiveStorage,
            )
            // Fedora: keep MirrorManager metalinks for global users (excellent geo-routing +
            // metalink integrity); pin the tested chain where MirrorManager is unreliable.
            .flag(
                "GFL_DNF_OVERRIDE",
                !matches!(i.localization.region_profile, RegionProfile::Global),
            )
            .array("GFL_SSH_KEYS", &i.identity.ssh_authorized_keys)
            .array("GFL_PKG_MIRRORS", &self.pkg_mirrors)
            .array("GFL_RPMFUSION_MIRRORS", &self.rpmfusion_mirrors)
            .array("GFL_FLATHUB_MIRRORS", &self.flathub_mirrors);

        let mut apt = Vec::new();
        let mut dnf = Vec::new();
        let mut dnf_rpmfusion = false;
        let (mut ids, mut urls, mut shas) = (Vec::new(), Vec::new(), Vec::new());
        for app in &self.software.native {
            match &app.installer {
                AppInstaller::Apt { packages } => apt.extend(packages.iter().cloned()),
                AppInstaller::Dnf {
                    packages,
                    needs_rpmfusion,
                } => {
                    dnf.extend(packages.iter().cloned());
                    dnf_rpmfusion |= *needs_rpmfusion;
                }
                AppInstaller::DirectDeb { url, sha256 }
                | AppInstaller::DirectRpm { url, sha256 } => {
                    ids.push(app.id.clone());
                    urls.push(url.clone());
                    let resolved_sha = sha256
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            self.pinned_direct_shas
                                .get(&app.id)
                                .map(String::as_str)
                                .filter(|s| !s.is_empty())
                        })
                        .unwrap_or_default()
                        .to_string();
                    shas.push(resolved_sha);
                }
                AppInstaller::Flatpak { .. } => {}
            }
        }
        e.array("GFL_APT_PACKAGES", &apt)
            .array("GFL_DNF_PACKAGES", &dnf)
            .flag("GFL_DNF_NEEDS_RPMFUSION", dnf_rpmfusion)
            .array("GFL_DIRECT_IDS", &ids)
            .array("GFL_DIRECT_URLS", &urls)
            .array("GFL_DIRECT_SHA256", &shas)
            .array("GFL_FLATPAKS", &self.software.flatpak_ids);

        let p = &i.network.proxy;
        let manual = p.mode == ProxyMode::Manual;
        let http_proxy = if manual {
            p.http_url.as_deref().unwrap_or("")
        } else {
            ""
        };
        // Most local/LAN proxies (Clash, v2rayN, corporate proxies) expose a single HTTP
        // CONNECT port; fall back to `http_url` so `https://` mirrors route through it too.
        let https_proxy = if manual {
            p.https_url
                .as_deref()
                .filter(|s| !s.is_empty())
                .or(p.http_url.as_deref())
                .unwrap_or("")
        } else {
            ""
        };
        e.var("GFL_PROXY_HTTP", http_proxy)
            .var("GFL_PROXY_HTTPS", https_proxy)
            .var("GFL_NO_PROXY", &p.no_proxy)
            .var("GFL_FIRSTBOOT_BUDGET", "900");
        e.render()
    }

    /// Files written into the target system by every adapter.
    pub fn installed_files(&self) -> Vec<InstalledFile> {
        let distro_sh = self.distro_script();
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
            InstalledFile::new(format!("{LIB_DIR}/gfl.env"), self.render_env(), 0o600),
            InstalledFile::new(format!("{LIB_DIR}/lib.sh"), LIB_SH, 0o755),
            InstalledFile::new(format!("{LIB_DIR}/provision.sh"), PROVISION_SH, 0o755),
            InstalledFile::new(format!("{LIB_DIR}/{}", distro_sh.0), distro_sh.1, 0o755),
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
            InstalledFile::new("/usr/local/bin/gfl-doctor", DOCTOR_SH, 0o755),
            InstalledFile::new("/usr/local/bin/gfl-ntfs-steam-helper", NTFS_STEAM_SH, 0o755),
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

    /// Short, stable identifier for this configuration (used for cloud-init instance-id).
    pub fn config_digest(&self) -> String {
        use sha2::{Digest, Sha256};
        let json = serde_json::to_vec(&self.intent).unwrap_or_default();
        hex::encode(&Sha256::digest(&json)[..6])
    }

    /// README placed on the medium next to the generated configs.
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
