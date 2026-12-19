//! `gfl-agent` — static pure-Rust `x86_64-unknown-linux-musl` target-side provisioning agent.
//!
//! Supports both explicit subcommands (`gfl-agent <subcommand>`) AND BusyBox-style multicall
//! `argv[0]` dispatch (`gfl-doctor`, `gfl-ntfs-steam-helper`, `gfl-setup-nvidia-mok`).

mod apply;
mod desktop;
mod installer;
mod ntfs_steam;
mod storage_guard;
mod sys;
mod togo;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};

use crate::apply::ApplyStage;
use crate::installer::{
    KsPreMode, KsPreOptions, KsPrePathOverrides, LiveBootOptions, StagePayloadOptions,
};
use crate::storage_guard::StorageGuardConfig;
use crate::sys::AgentPaths;
use crate::togo::ToGoAction;

#[derive(Debug, Parser)]
#[command(
    name = "gfl-agent",
    version,
    about = "GoForLinux static Linux target-side provisioning & diagnostics agent"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum StageArg {
    Install,
    RegisterFirstboot,
    Firstboot,
    FinalizeFirstboot,
    Retry,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum GuardModeArg {
    UbuntuAutoinstall,
    FedoraKickstart,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ToGoActionArg {
    GrowAndSeed,
    WearProtect,
    RoamingHarden,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum KsPreModeArg {
    Live,
    Atomic,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Fail-closed single-internal-disk guard for unattended wipe installs.
    StorageGuard {
        #[arg(long, value_enum)]
        mode: GuardModeArg,
        #[arg(long, default_value = "/autoinstall.yaml")]
        autoinstall_path: PathBuf,
        #[arg(long, default_value = "/tmp/gfl-storage.ks")]
        out_ks: PathBuf,
        #[arg(long, default_value = "/sys/block")]
        sys_block: PathBuf,
        #[arg(long, default_value = "/sys/class/block")]
        sys_class_block: PathBuf,
        #[arg(long, default_value = "/proc/mounts")]
        proc_mounts: PathBuf,
        #[arg(long, default_value = "/proc/swaps")]
        proc_swaps: PathBuf,
        #[arg(long, default_value = "/dev/disk/by-label")]
        by_label: PathBuf,
        #[arg(long, default_value = "/var/log/goforlinux-storage-guard.log")]
        log_file: PathBuf,
    },
    /// Execute a provisioning stage (`install`, `register-firstboot`, `firstboot`, `finalize-firstboot`, `retry`).
    Apply {
        #[arg(long, value_enum)]
        stage: StageArg,
        #[arg(long)]
        root_prefix: Option<PathBuf>,
        #[arg(long)]
        plan_dir: Option<PathBuf>,
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    /// Unprivileged XDG autostart notification & localized Desktop shortcut sync.
    DesktopCheck {
        #[arg(long)]
        root_prefix: Option<PathBuf>,
        #[arg(long)]
        plan_dir: Option<PathBuf>,
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    /// Read-only post-install health & diagnostics scorecard (`gfl-doctor`).
    Doctor {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        root_prefix: Option<PathBuf>,
        #[arg(long)]
        plan_dir: Option<PathBuf>,
        #[arg(long)]
        state_dir: Option<PathBuf>,
        #[arg(long)]
        sys_efi_dir: Option<PathBuf>,
        #[arg(long)]
        sys_pci_dir: Option<PathBuf>,
    },
    /// Linux To Go portable SSD first-boot expansion, wear tuning & GFLSEED wipe.
    TogoInit {
        #[arg(long, value_enum, default_value = "grow-and-seed")]
        action: ToGoActionArg,
        #[arg(long)]
        root_prefix: Option<PathBuf>,
        #[arg(long)]
        seed_dir: Option<PathBuf>,
        #[arg(long)]
        plan_dir: Option<PathBuf>,
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    /// Windows NTFS Steam library Proton prefix & fstab helper (`gfl-ntfs-steam-helper`).
    NtfsSteam {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Interactive Fedora NVIDIA + Secure Boot MOK enrollment wizard (`gfl-setup-nvidia-mok`).
    SetupNvidiaMok {
        #[arg(long)]
        root_prefix: Option<PathBuf>,
        #[arg(long)]
        plan_dir: Option<PathBuf>,
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    /// Fedora Live boot orchestrator (`gfl-live-boot.service`) & unattended Anaconda runner.
    LiveBoot {
        #[arg(long)]
        run_anaconda: bool,
        #[arg(long)]
        root_prefix: Option<PathBuf>,
        #[arg(long, default_value = "/sys/block")]
        sys_block: PathBuf,
        #[arg(long, default_value = "/sys/class/block")]
        sys_class_block: PathBuf,
        #[arg(long, default_value = "/proc/mounts")]
        proc_mounts: PathBuf,
        #[arg(long, default_value = "/proc/swaps")]
        proc_swaps: PathBuf,
        #[arg(long, default_value = "/dev/disk/by-label")]
        by_label: PathBuf,
        #[arg(long, default_value = "/var/log/goforlinux-storage-guard.log")]
        log_file: PathBuf,
    },
    /// Unified Kickstart `%pre` parser & storage-guard runner for Fedora Live and Bazzite Atomic.
    KsPre {
        #[arg(long, value_enum)]
        mode: KsPreModeArg,
        #[arg(long)]
        wipe: bool,
        #[arg(long)]
        ks_tmp_dir: Option<PathBuf>,
        #[arg(long)]
        rootfsbase: Option<PathBuf>,
        #[arg(long)]
        orig_ks: Option<PathBuf>,
        #[arg(long)]
        install_repo: Option<PathBuf>,
        #[arg(long)]
        post_scripts_dir: Option<PathBuf>,
        #[arg(long, default_value = "/sys/block")]
        sys_block: PathBuf,
        #[arg(long, default_value = "/sys/class/block")]
        sys_class_block: PathBuf,
        #[arg(long, default_value = "/proc/mounts")]
        proc_mounts: PathBuf,
        #[arg(long, default_value = "/proc/swaps")]
        proc_swaps: PathBuf,
        #[arg(long, default_value = "/dev/disk/by-label")]
        by_label: PathBuf,
        #[arg(long, default_value = "/var/log/goforlinux-storage-guard.log")]
        log_file: PathBuf,
    },
    /// Mount `GFLCACHE` (or medium `gfl/cache`) read-only into target install sysroot.
    CacheMount {
        #[arg(long)]
        sysroot: Option<PathBuf>,
        #[arg(long)]
        target: Option<PathBuf>,
        #[arg(long)]
        copy_agent: bool,
        #[arg(long, default_value = "/dev/disk/by-label")]
        by_label: PathBuf,
    },
    /// Unmount offline cache mountpoint created by `cache-mount`.
    CacheUmount {
        #[arg(long)]
        sysroot: Option<PathBuf>,
        #[arg(long)]
        target: Option<PathBuf>,
    },
    /// Install staged Ubuntu payload files (`manifest.json`) into `/target` with explicit POSIX modes.
    StagePayload {
        #[arg(long)]
        from_dir: Option<PathBuf>,
        #[arg(long)]
        ventoy_subdir: Option<String>,
        #[arg(long, default_value = "/target")]
        target: PathBuf,
        #[arg(long, default_value = "/cdrom")]
        cdrom_dir: PathBuf,
        #[arg(long, default_value = "/dev/disk/by-label")]
        by_label: PathBuf,
        #[arg(long, default_value = "/run/gfl-cidata")]
        mount_dir: PathBuf,
        #[arg(long)]
        skip_host_probes: bool,
    },
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = std::env::args().collect();
    let argv0_name = raw_args
        .first()
        .and_then(|s| Path::new(s).file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    // BusyBox-style multicall dispatch when invoked via symlinks or thin wrappers.
    let rewritten_args: Vec<String> = match argv0_name.as_str() {
        "gfl-doctor" => std::iter::once("gfl-agent".to_string())
            .chain(std::iter::once("doctor".to_string()))
            .chain(raw_args.into_iter().skip(1))
            .collect(),
        "gfl-ntfs-steam-helper" => std::iter::once("gfl-agent".to_string())
            .chain(std::iter::once("ntfs-steam".to_string()))
            .chain(raw_args.into_iter().skip(1))
            .collect(),
        "gfl-setup-nvidia-mok" => std::iter::once("gfl-agent".to_string())
            .chain(std::iter::once("setup-nvidia-mok".to_string()))
            .chain(raw_args.into_iter().skip(1))
            .collect(),
        _ => raw_args,
    };

    let cli = Cli::parse_from(rewritten_args);
    let res: Result<(), String> = match cli.command {
        Commands::StorageGuard {
            mode,
            autoinstall_path,
            out_ks,
            sys_block,
            sys_class_block,
            proc_mounts,
            proc_swaps,
            by_label,
            log_file,
        } => {
            let cfg = StorageGuardConfig {
                sys_block_dir: sys_block,
                sys_class_block_dir: sys_class_block,
                proc_mounts,
                proc_swaps,
                by_label_dir: by_label,
                log_file,
            };
            match mode {
                GuardModeArg::UbuntuAutoinstall => {
                    storage_guard::apply_ubuntu_autoinstall(&cfg, &autoinstall_path)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                }
                GuardModeArg::FedoraKickstart => {
                    storage_guard::apply_fedora_kickstart(&cfg, &out_ks)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                }
            }
        }
        Commands::Apply {
            stage,
            root_prefix,
            plan_dir,
            state_dir,
        } => {
            let paths = AgentPaths::resolve(root_prefix, plan_dir, state_dir);
            let s = match stage {
                StageArg::Install => ApplyStage::Install,
                StageArg::RegisterFirstboot => ApplyStage::RegisterFirstboot,
                StageArg::Firstboot => ApplyStage::Firstboot,
                StageArg::FinalizeFirstboot => ApplyStage::FinalizeFirstboot,
                StageArg::Retry => ApplyStage::Retry,
            };
            apply::run_apply(&paths, s)
        }
        Commands::DesktopCheck {
            root_prefix,
            plan_dir,
            state_dir,
        } => {
            let paths = AgentPaths::resolve(root_prefix, plan_dir, state_dir);
            desktop::run_desktop_check(&paths);
            Ok(())
        }
        Commands::Doctor {
            json,
            root_prefix,
            plan_dir,
            state_dir,
            sys_efi_dir,
            sys_pci_dir,
        } => {
            let paths = AgentPaths::resolve(root_prefix, plan_dir, state_dir);
            let efi = sys_efi_dir.unwrap_or_else(|| paths.root_path("/sys/firmware/efi"));
            let pci = sys_pci_dir.unwrap_or_else(|| paths.root_path("/sys/bus/pci/devices"));
            desktop::run_doctor(&paths, json, &efi, &pci);
            Ok(())
        }
        Commands::TogoInit {
            action,
            root_prefix,
            seed_dir,
            plan_dir,
            state_dir,
        } => {
            let paths = AgentPaths::resolve(root_prefix, plan_dir, state_dir);
            let act = match action {
                ToGoActionArg::GrowAndSeed => ToGoAction::GrowAndSeed,
                ToGoActionArg::WearProtect => ToGoAction::WearProtect,
                ToGoActionArg::RoamingHarden => ToGoAction::RoamingHarden,
            };
            togo::run_togo_init(&paths, act, seed_dir.as_deref())
        }
        Commands::NtfsSteam { args } => ntfs_steam::run_ntfs_steam(&args),
        Commands::SetupNvidiaMok {
            root_prefix,
            plan_dir,
            state_dir,
        } => {
            let paths = AgentPaths::resolve(root_prefix, plan_dir, state_dir);
            apply::run_setup_nvidia_mok(&paths)
        }
        Commands::LiveBoot {
            run_anaconda,
            root_prefix,
            sys_block,
            sys_class_block,
            proc_mounts,
            proc_swaps,
            by_label,
            log_file,
        } => {
            let opts = LiveBootOptions {
                root_prefix: root_prefix.unwrap_or_default(),
                run_anaconda,
                guard_cfg: StorageGuardConfig {
                    sys_block_dir: sys_block,
                    sys_class_block_dir: sys_class_block,
                    proc_mounts,
                    proc_swaps,
                    by_label_dir: by_label,
                    log_file,
                },
            };
            installer::run_live_boot(&opts)
        }
        Commands::KsPre {
            mode,
            wipe,
            ks_tmp_dir,
            rootfsbase,
            orig_ks,
            install_repo,
            post_scripts_dir,
            sys_block,
            sys_class_block,
            proc_mounts,
            proc_swaps,
            by_label,
            log_file,
        } => {
            let guard_cfg = StorageGuardConfig {
                sys_block_dir: sys_block,
                sys_class_block_dir: sys_class_block,
                proc_mounts,
                proc_swaps,
                by_label_dir: by_label,
                log_file,
            };
            let m = match mode {
                KsPreModeArg::Live => KsPreMode::Live,
                KsPreModeArg::Atomic => KsPreMode::Atomic,
            };
            let opts = KsPreOptions::from_args(
                m,
                wipe,
                KsPrePathOverrides {
                    ks_tmp_dir,
                    rootfsbase,
                    orig_ks,
                    install_repo,
                    post_scripts_dir,
                },
                guard_cfg,
            );
            installer::run_ks_pre(&opts)
        }
        Commands::CacheMount {
            sysroot,
            target,
            copy_agent,
            by_label,
        } => {
            installer::run_cache_mount(sysroot.as_deref(), target.as_deref(), copy_agent, &by_label)
        }
        Commands::CacheUmount { sysroot, target } => {
            installer::run_cache_umount(sysroot.as_deref(), target.as_deref())
        }
        Commands::StagePayload {
            from_dir,
            ventoy_subdir,
            target,
            cdrom_dir,
            by_label,
            mount_dir,
            skip_host_probes,
        } => {
            let opts = StagePayloadOptions {
                from_dir,
                ventoy_subdir,
                target_root: target,
                cdrom_dir,
                by_label_dir: by_label,
                mount_dir,
                skip_host_probes,
            };
            installer::run_stage_payload(&opts)
        }
    };

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("gfl-agent error: {e}");
            ExitCode::FAILURE
        }
    }
}
