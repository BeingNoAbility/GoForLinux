//! Bazzite / Fedora Atomic (`fedora-atomic-v1`) adapter (`bootc` / `ostreecontainer` Anaconda).
//!
//! Supports both official Bazzite Anaconda `inst.stage2` OCI ISOs (`/bazzite-stable/oci-layout`)
//! and Titanoboa Live ISOs (`/run/rootfsbase/usr/share/anaconda/interactive-defaults.ks`):
//! - Preserves upstream `%pre` (BitLocker check), `%pre-install` (`bazzite_xboot`), `%onerror`,
//!   `ostreecontainer`, and `%include /usr/share/anaconda/post-scripts/*.ks` (`bootc switch` &
//!   Secure Boot key setup) while overriding only locale/keyboard/timezone/user/storage headers.
//! - Auto-discovers `/run/install/repo/*/oci-layout` when `updates.img` overlays `stage2` rootfs.
//! - Mounts `LABEL=GFLCACHE` (or `/gfl/cache` on the install medium) into `/mnt/sysroot/run/gfl-offline-cache`
//!   via `%post --nochroot` so Flatpaks sideload 100% offline during installation without `dnf`.

use std::collections::BTreeMap;

use gfl_schema::{
    BootEntry, BootEntryKind, BootMenu, DistroSpec, GeneratedPayload, OverlayFile, RemoteCatalog,
    SafetyMode, UserIntent, VOLUME_LABEL,
};
use serde_json::json;

use crate::context::{LIB_DIR, ProvisionContext};
use crate::fedora::{
    KS_SAFE, KS_WIPE, UPDATES_SAFE, UPDATES_WIPE, build_anaconda_updates_img,
    build_ventoy_live_bridge_targz, render_offline_cache_nochroot_mount,
    render_offline_cache_nochroot_umount, render_single_disk_wipe_guard_ks,
};
use crate::ubuntu::base64_lite::encode_wrapped;
use crate::{AdapterError, DistroAdapter};

pub struct FedoraAtomicAdapter;

fn xlayout(layout: &str, variant: Option<&str>) -> String {
    match variant {
        Some(v) if !v.is_empty() => format!("{layout} ({v})"),
        _ => layout.to_string(),
    }
}

fn escape_ks_dquote(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(c),
        }
    }
    out
}

/// Render `%pre` for `fedora-atomic-v1`:
/// 1. Preserves ALL upstream `%pre`, `%pre-install`, `%post`, `%onerror`, `ostreecontainer`, and
///    `%include` directives from Bazzite's `interactive-defaults.ks` (tracking `%...%end` blocks
///    without breaking early on section headers).
/// 2. If `updates.img` overlaid `interactive-defaults.ks` on an `inst.stage2` ISO where
///    `/run/rootfsbase` is absent, synthesizes the offline `ostreecontainer` deployment directive
///    from `/run/install/repo/*/oci-layout` and includes `/usr/share/anaconda/post-scripts/*.ks`.
/// 3. Applies the Fail-Closed Single-Internal-Disk Wipe Guard when `wipe == true`.
fn render_atomic_pre_script(wipe: bool) -> String {
    let mut pre = String::from(
        r##"set -eu
ks_tmp="${GFL_KS_TMP_DIR:-/tmp}"
rootfsbase="${GFL_ROOTFSBASE:-/run/rootfsbase}"
repo_root="${GFL_INSTALL_REPO:-/run/install/repo}"
post_scripts_dir="${GFL_ANACONDA_POST_SCRIPTS:-/usr/share/anaconda/post-scripts}"
out_upstream="$ks_tmp/gfl-upstream-defaults.ks"
out_storage="$ks_tmp/gfl-storage.ks"
pct=$(printf '\045')
mkdir -p "$ks_tmp"
: >"$out_upstream"

upstream_ks=""
for cand in \
  "$rootfsbase/usr/share/anaconda/interactive-defaults.ks" \
  "/run/install/source/interactive-defaults.ks"; do
  if [ -r "$cand" ]; then
    upstream_ks="$cand"
    break
  fi
done

has_ostree=0
if [ -n "$upstream_ks" ] && [ -r "$upstream_ks" ]; then
  in_section=0
  skip_cont=0
  while IFS= read -r line || [ -n "$line" ]; do
    trimmed="${line#"${line%%[![:space:]]*}"}"
    if [ "$in_section" = 1 ]; then
      printf "${pct}s\n" "$line" >>"$out_upstream"
      case "$trimmed" in
        "${pct}end"|"${pct}end "[[:space:]]*|'${pct}end'*)
          in_section=0
          ;;
      esac
      continue
    fi
    if [ "$skip_cont" = 1 ]; then
      case "$line" in
        *\\) skip_cont=1 ;;
        *) skip_cont=0 ;;
      esac
      continue
    fi
    if [ -z "$trimmed" ]; then
      printf '\n' >>"$out_upstream"
      continue
    fi
    case "$trimmed" in
      '#'*|'ostreecontainer'*|'ostreesetup'*|"${pct}include"*|"${pct}ksappend"*)
        case "$trimmed" in
          ostreecontainer*|ostreesetup*) has_ostree=1 ;;
        esac
        printf "${pct}s\n" "$line" >>"$out_upstream"
        continue
        ;;
      "${pct}pre"*|"${pct}post"*|"${pct}onerror"*|"${pct}traceback"*|"${pct}packages"*|"${pct}anaconda"*|"${pct}addon"*)
        in_section=1
        printf "${pct}s\n" "$line" >>"$out_upstream"
        continue
        ;;
    esac
    cmd="${trimmed%%[[:space:]]*}"
    cmd="${cmd%\\}"
    case "$cmd" in
      graphical|text|cmdline|lang|keyboard|timezone|rootpw|user|network|firstboot|reboot|poweroff|halt|shutdown|zerombr|clearpart|autopart|ignoredisk|part|reqpart|bootloader|volgroup|logvol|btrfs|raid|mount|nvdimm)
        case "$line" in
          *\\) skip_cont=1 ;;
        esac
        continue
        ;;
    esac
    printf "${pct}s\n" "$line" >>"$out_upstream"
  done <"$upstream_ks"
fi

if [ "$has_ostree" = 0 ] && [ -d "$repo_root" ]; then
  for oci_marker in "$repo_root"/*/oci-layout; do
    [ -f "$oci_marker" ] || continue
    oci_dir=${oci_marker%/oci-layout}
    printf 'ostreecontainer --url="%s" --transport=oci --no-signature-verification\n' "$oci_dir" >>"$out_upstream"
    has_ostree=1
    break
  done
  if [ -d "$post_scripts_dir" ]; then
    for ks_frag in "$post_scripts_dir"/*.ks; do
      [ -r "$ks_frag" ] || continue
      printf "${pct}include %s\n" "$ks_frag" >>"$out_upstream"
    done
  fi
fi
"##,
    );

    if wipe {
        pre.push_str(render_single_disk_wipe_guard_ks());
    } else {
        pre.push_str(": >\"$out_storage\"\n");
    }
    pre
}

/// Render the Kickstart file for **Bazzite (`fedora-atomic-v1`)**.
pub fn render_atomic_kickstart(ctx: &ProvisionContext, wipe: bool) -> String {
    let i = &ctx.intent;
    let mut ks = String::new();
    ks.push_str("# Generated by GoForLinux (Bazzite / Fedora Atomic `fedora-atomic-v1`)\n");
    ks.push_str("%include /tmp/gfl-upstream-defaults.ks\n");
    ks.push_str("graphical\n");
    ks.push_str(&format!("lang {}\n", i.localization.locale));
    ks.push_str(&format!(
        "keyboard --xlayouts='{}'\n",
        xlayout(
            &i.localization.keyboard_layout,
            i.localization.keyboard_variant.as_deref()
        )
    ));
    let tz_flag = if i.target.safety_mode == SafetyMode::InteractiveStorage {
        ""
    } else {
        " --utc"
    };
    ks.push_str(&format!("timezone {}{tz_flag}\n", i.localization.timezone));
    ks.push_str("network --bootproto=dhcp --activate\n");
    ks.push_str("rootpw --lock\n");
    ks.push_str(&format!(
        "user --name={user} --gecos=\"{gecos}\" --groups=wheel --iscrypted --password={hash}\n",
        user = i.identity.username,
        gecos = escape_ks_dquote(&i.identity.display_name),
        hash = i.identity.password_sha512,
    ));
    ks.push_str(&format!(
        "network --hostname={host}\n",
        host = i.identity.hostname
    ));
    ks.push_str("firstboot --disable\n");

    if wipe {
        ks.push_str(
            "# FULL WIPE MODE: /tmp/gfl-storage.ks erases ONLY when a single internal disk is present.\n",
        );
    } else {
        ks.push_str(
            "# SAFE MODE: stops ONLY at \"Installation Destination\" so you confirm the target disk.\n",
        );
    }
    ks.push_str("%include /tmp/gfl-storage.ks\n");
    ks.push_str("reboot\n\n");

    ks.push_str("%pre --log=/tmp/goforlinux-ks-pre.log\n");
    ks.push_str(&render_atomic_pre_script(wipe));
    ks.push_str("%end\n\n");

    // Mount `LABEL=GFLCACHE` (or `/gfl/cache` on the install medium) into the target sysroot
    // BEFORE entering the chrooted `%post` so Flatpaks install 100% offline during OS installation.
    ks.push_str("%post --nochroot --log=/tmp/goforlinux-ks-cache-mount.log\n");
    ks.push_str(render_offline_cache_nochroot_mount());
    ks.push_str("%end\n\n");

    ks.push_str("%post --log=/var/log/goforlinux-ks-post.log\n");
    ks.push_str(&format!("mkdir -p {LIB_DIR} /var/lib/goforlinux\n"));
    for f in ctx.installed_files() {
        ks.push_str(&format!("mkdir -p {}\n", f.dir()));
        ks.push_str(&format!("base64 -d > {} <<'GFL_B64_EOF'\n", f.path));
        ks.push_str(&encode_wrapped(&f.contents));
        ks.push_str("\nGFL_B64_EOF\n");
        ks.push_str(&format!("chmod {:o} {}\n", f.mode, f.path));
    }
    ks.push_str(&format!(
        "/usr/bin/bash {LIB_DIR}/provision.sh install || true\n"
    ));
    ks.push_str(&format!(
        "/usr/bin/bash {LIB_DIR}/provision.sh register-firstboot || true\n"
    ));
    ks.push_str("%end\n\n");

    ks.push_str("%post --nochroot --log=/tmp/goforlinux-ks-cache-umount.log\n");
    ks.push_str(render_offline_cache_nochroot_umount());
    ks.push_str("%end\n");
    ks
}

impl DistroAdapter for FedoraAtomicAdapter {
    fn adapter_id(&self) -> &'static str {
        "fedora-atomic-v1"
    }

    fn generate_with_pinned_hashes(
        &self,
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
        pinned_direct_shas: &BTreeMap<String, String>,
    ) -> Result<GeneratedPayload, AdapterError> {
        let ctx = ProvisionContext::build(intent, distro, catalog)?
            .with_pinned_direct_shas(pinned_direct_shas.clone());
        let wipe_enabled = intent.target.safety_mode == SafetyMode::FullWipeUnattended;
        let safe_ks = render_atomic_kickstart(&ctx, false);
        let safe_updates = build_anaconda_updates_img(&safe_ks);

        let mut overlay = vec![
            OverlayFile::text(KS_SAFE, safe_ks.clone()),
            OverlayFile::binary(UPDATES_SAFE, safe_updates.clone()),
            OverlayFile::text("gfl/README.txt", ctx.medium_readme()),
            OverlayFile::text(
                "gfl/intent.redacted.json",
                serde_json::to_string_pretty(&intent.redacted())
                    .map_err(|e| AdapterError::Render(e.to_string()))?,
            ),
        ];

        let wipe_ks = wipe_enabled.then(|| render_atomic_kickstart(&ctx, true));
        let wipe_updates = wipe_ks.as_deref().map(build_anaconda_updates_img);
        if let (Some(w), Some(wu)) = (&wipe_ks, &wipe_updates) {
            overlay.push(OverlayFile::text(KS_WIPE, w.clone()));
            overlay.push(OverlayFile::binary(UPDATES_WIPE, wu.clone()));
        }

        // Use dracut-native `hd:LABEL=GOFORLINUX:/gfl/updates-*.img` so both `inst.stage2`
        // Bazzite ISOs and `rd.live.image` Titanoboa Live ISOs unpack `interactive-defaults.ks`
        // inside initramfs before Anaconda starts.
        let mut entries = vec![BootEntry::standard(
            BootEntryKind::SafeInstall,
            format!(
                "GoForLinux: Safe Preconfigured Install of {} (Confirm Disk Only)",
                distro.name
            ),
            vec![format!(
                "inst.updates=hd:LABEL={VOLUME_LABEL}:/{UPDATES_SAFE}"
            )],
        )];

        if intent.target.include_live_entry {
            entries.push(BootEntry::standard(
                BootEntryKind::TryLive,
                format!("Original {} Installer / Rescue Menu", distro.name),
                vec![],
            ));
        }

        if wipe_enabled {
            entries.push(BootEntry::standard(
                BootEntryKind::FullWipe,
                format!(
                    "GoForLinux: Full Unattended Install of {} (ERASES ENTIRE DISK)",
                    distro.name
                ),
                vec![format!(
                    "inst.updates=hd:LABEL={VOLUME_LABEL}:/{UPDATES_WIPE}"
                )],
            ));
        }

        let vt_slug = ctx.ventoy_profile_slug();
        let safe_vt = format!("gfl/ventoy/{}--{vt_slug}-safe.ks", distro.id);
        let bridge_vt = format!("gfl/ventoy/{}-live-bridge.tar.gz", distro.id);
        let mut ventoy_files = vec![
            OverlayFile::text(safe_vt.clone(), safe_ks.clone()),
            OverlayFile::binary(bridge_vt.clone(), build_ventoy_live_bridge_targz()),
        ];
        let mut templates = vec![json!(format!("/{safe_vt}"))];
        if let Some(ref w) = wipe_ks {
            let wipe_vt = format!("gfl/ventoy/{}--{vt_slug}-full-wipe.ks", distro.id);
            ventoy_files.push(OverlayFile::text(wipe_vt.clone(), w.clone()));
            templates.push(json!(format!("/{wipe_vt}")));
        }

        let default_iso_path = format!("/{}", distro.iso.filename);
        let ventoy_json = serde_json::to_string_pretty(&json!({
            "auto_install": [{ "image": default_iso_path, "template": templates }],
            "injection": [{ "image": format!("/{}", distro.iso.filename), "archive": format!("/{bridge_vt}") }]
        }))
        .map_err(|e| AdapterError::Render(e.to_string()))?;

        let vm_ks = wipe_ks.unwrap_or(safe_ks);
        let vm_updates = wipe_updates.unwrap_or(safe_updates);

        Ok(GeneratedPayload {
            adapter_id: self.adapter_id().into(),
            distro_id: distro.id.clone(),
            volume_label: VOLUME_LABEL.into(),
            overlay_files: overlay,
            boot_menu: BootMenu {
                grub_cfg_paths: vec![
                    "EFI/BOOT/grub.cfg".into(),
                    "boot/grub2/grub.cfg".into(),
                    "EFI/fedora/grub.cfg".into(),
                ],
                timeout_secs: 10,
                default_kernel: "/images/pxeboot/vmlinuz".into(),
                default_initrd: "/images/pxeboot/initrd.img".into(),
                default_base_args: vec![
                    format!("inst.stage2=hd:LABEL={VOLUME_LABEL}"),
                    "quiet".into(),
                ],
                default_post_args: vec![],
                uses_triple_dash: false,
                entries,
            },
            vm_seed_label: "OEMDRV".into(),
            vm_seed_files: vec![
                OverlayFile::text("ks.cfg", vm_ks),
                OverlayFile::binary("updates.img", vm_updates),
            ],
            vm_seed_kernel_args: vec!["inst.updates=hd:LABEL=OEMDRV:/updates.img".into()],
            ventoy_json,
            ventoy_files,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grub::render_grub_cfg;
    use gfl_schema::{
        ExperienceConfig, IdentityConfig, ImePreset, LocalizationConfig, RegionProfile,
        SoftwareSelection, TargetConfig, hash_password_sha512,
    };

    #[test]
    fn bazzite_atomic_payload_rewrites_stage2_label_preserves_ostreecontainer_and_uses_usr_local() {
        let mut cat: RemoteCatalog =
            serde_json::from_str(include_str!("../../../catalog/catalog.v1.json")).unwrap();
        // Inject minimal bazzite-kde spec matching builtins
        cat.mirror_pools.insert(
            "bazzite-releases".into(),
            gfl_schema::MirrorPool {
                kind: gfl_schema::PoolKind::Iso,
                probe_path: "bazzite-stable-amd64.iso-CHECKSUM".into(),
                mirrors: vec![gfl_schema::MirrorEntry {
                    id: "official".into(),
                    name: "Bazzite".into(),
                    regions: vec!["global".into()],
                    base_url: "https://download.bazzite.gg".into(),
                    official: true,
                }],
            },
        );
        cat.distros.push(DistroSpec {
            id: "bazzite-kde".into(),
            family: gfl_schema::DistroFamily::Fedora,
            adapter: "fedora-atomic-v1".into(),
            name: "Bazzite Desktop".into(),
            version: "45".into(),
            codename: None,
            arch: "x86_64".into(),
            scene_badge_i18n: Default::default(),
            summary_i18n: Default::default(),
            iso: gfl_schema::IsoSpec {
                filename: "bazzite-stable-amd64.iso".into(),
                size_bytes: 7_900_000_000,
                sha256: None,
                checksum_url: "https://download.bazzite.gg/bazzite-stable-amd64.iso-CHECKSUM"
                    .into(),
                relative_path: "bazzite-stable-amd64.iso".into(),
            },
            togo: None,
            pools: gfl_schema::DistroPools {
                iso: "bazzite-releases".into(),
                pkg: "fedora".into(),
                rpmfusion: None,
                flathub: "flathub".into(),
            },
        });

        let intent = UserIntent {
            schema_version: gfl_schema::SCHEMA_VERSION,
            target: TargetConfig {
                distro_id: "bazzite-kde".into(),
                safety_mode: SafetyMode::InteractiveStorage,
                include_live_entry: true,
            },
            identity: IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: hash_password_sha512("correct-horse").unwrap(),
                hostname: "alex-bazzite".into(),
                auto_login: true,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
            },
            localization: LocalizationConfig {
                locale: "zh_CN.UTF-8".into(),
                timezone: "Asia/Shanghai".into(),
                keyboard_layout: "us".into(),
                keyboard_variant: None,
                region_profile: RegionProfile::Cn,
            },
            network: Default::default(),
            mirrors: Default::default(),
            experience: ExperienceConfig {
                ime_preset: ImePreset::Pinyin,
                cjk_font_tuning: true,
                gaming_ready: true,
                dotfiles_repo: Some("https://github.com/alex/dotfiles.git".into()),
                ..Default::default()
            },
            software: SoftwareSelection {
                preset_ids: vec!["gaming".into(), "everyday".into()],
                curated_ids: vec!["vscode".into()],
                flatpak_ids: Vec::new(),
            },
            output: Default::default(),
        };

        let payload = crate::generate_payload(&intent, &cat).unwrap();
        assert_eq!(payload.adapter_id, "fedora-atomic-v1");

        // Verify real Bazzite EFI/BOOT/grub.cfg `inst.stage2=hd:LABEL=bazzite-x86_64-stable` is preserved and rewritten!
        let bazzite_orig_grub = "menuentry 'Install bazzite 41' {\n\tlinuxefi /images/pxeboot/vmlinuz inst.stage2=hd:LABEL=bazzite-x86_64-stable quiet\n\tinitrdefi /images/pxeboot/initrd.img\n}\n";
        let rendered_grub = render_grub_cfg(
            &payload.boot_menu,
            Some(bazzite_orig_grub),
            Some("bazzite-x86_64-stable"),
        );
        assert!(
            rendered_grub.contains("inst.stage2=hd:LABEL=GOFORLINUX"),
            "missing inst.stage2=hd:LABEL=GOFORLINUX in:\n{rendered_grub}"
        );
        assert!(
            rendered_grub.contains("inst.updates=hd:LABEL=GOFORLINUX:/gfl/updates-safe.img"),
            "missing inst.updates in:\n{rendered_grub}"
        );

        let ks = payload
            .overlay_files
            .iter()
            .find(|f| f.path == KS_SAFE)
            .map(|f| std::str::from_utf8(&f.contents).unwrap())
            .unwrap();
        assert!(ks.contains("distro-fedora-atomic.sh"));
        assert!(ks.contains("/usr/local/share/goforlinux/setup-receipt.html"));
        assert!(!ks.contains("base64 -d > /usr/share/goforlinux/setup-receipt.html"));
        assert!(ks.contains("ostreecontainer --url="));
        assert!(ks.contains("mount -o ro,nosuid,nodev,noexec /dev/disk/by-label/GFLCACHE"));
    }
}
