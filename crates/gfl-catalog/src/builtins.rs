//! Built-in v0.3 & v0.4 catalog enrichments applied idempotently after cryptographic verification
//! of `catalog/catalog.v1.json` + `catalog/catalog.v1.json.minisig`.
//!
//! Keeping these enrichments post-verification preserves byte-for-byte signature validity of the
//! cold-key-signed `catalog.v1.json` against [`crate::TRUSTED_CATALOG_PUBKEYS`] while making
//! **Bazzite (Fedora Atomic)** (`fedora-atomic-v1`), **Linux To Go** (`.raw.zst` Golden Portable SSD
//! Workstation specs), redundant CN Flathub mirrors, expanded curated apps, and 4-language
//! (`en`/`zh-CN`/`ja-JP`/`ko-KR`) catalog localizations available offline at frame 0.

use std::collections::BTreeMap;

use gfl_schema::{
    AppInstaller, CuratedApp, DistroFamily, DistroPools, DistroSpec, IsoSpec, MirrorEntry,
    MirrorPool, PoolKind, RemoteCatalog, ToGoImageSpec,
};

fn i18n_map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn fill_missing_i18n(target: &mut BTreeMap<String, String>, pairs: &[(&str, &str)]) {
    for (k, v) in pairs {
        target
            .entry((*k).to_string())
            .or_insert_with(|| (*v).to_string());
    }
}

fn regions_vec(tags: &[&str]) -> Vec<String> {
    tags.iter().map(|s| (*s).to_string()).collect()
}

fn default_togo_spec(
    filename: &str,
    compressed_bytes: u64,
    uncompressed_bytes: u64,
) -> ToGoImageSpec {
    ToGoImageSpec {
        filename: filename.to_string(),
        compressed_bytes,
        uncompressed_bytes,
        sha256: None,
        checksum_url:
            "https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS"
                .to_string(),
        relative_path: filename.to_string(),
        pool: "gfl-togo-images".to_string(),
        root_fs: "btrfs (compress=zstd:1, noatime, ssd) + zram".to_string(),
    }
}

/// Idempotently enrich a parsed [`RemoteCatalog`] with built-in v0.3 + v0.4 entries.
pub fn augment_v03_builtins(cat: &mut RemoteCatalog) {
    augment_v04_builtins(cat);
}

/// Idempotently enrich a parsed [`RemoteCatalog`] with all built-in v0.3 & v0.4 entries:
/// Bazzite (`fedora-atomic-v1`), `gfl-togo-images` `.raw.zst` portable SSD golden image specs,
/// SJTUG CN Flathub mirror redundancy, new curated apps, and `ja-JP` / `ko-KR` copy.
pub fn augment_v04_builtins(cat: &mut RemoteCatalog) {
    cat.mirror_pools
        .entry("bazzite-releases".to_string())
        .or_insert_with(|| MirrorPool {
            kind: PoolKind::Iso,
            probe_path: "bazzite-stable-amd64.iso-CHECKSUM".to_string(),
            mirrors: vec![MirrorEntry {
                id: "official".to_string(),
                name: "Bazzite Official (Cloudflare Global CDN)".to_string(),
                regions: regions_vec(&[
                    "global", "na", "sa", "eu", "apac", "cn", "jp", "kr", "oc", "af",
                ]),
                base_url: "https://download.bazzite.gg".to_string(),
                official: true,
            }],
        });

    cat.mirror_pools
        .entry("gfl-togo-images".to_string())
        .or_insert_with(|| MirrorPool {
            kind: PoolKind::Iso,
            probe_path: "SHA256SUMS".to_string(),
            mirrors: vec![MirrorEntry {
                id: "official".to_string(),
                name: "GoForLinux Reproducible To-Go Images (GitHub Releases CDN)".to_string(),
                regions: regions_vec(&[
                    "global", "na", "sa", "eu", "apac", "cn", "jp", "kr", "oc", "af",
                ]),
                base_url:
                    "https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1"
                        .to_string(),
                official: true,
            }],
        });

    // Redundant CN academic Flathub mirror alongside USTC so CN failover doesn't drop straight to Fastly.
    if let Some(fh_pool) = cat.mirror_pools.get_mut("flathub")
        && !fh_pool.mirrors.iter().any(|m| m.id == "sjtu")
    {
        fh_pool.mirrors.push(MirrorEntry {
            id: "sjtu".to_string(),
            name: "SJTUG (Shanghai Jiao Tong Univ., China)".to_string(),
            regions: regions_vec(&["cn"]),
            base_url: "https://mirror.sjtu.edu.cn/flathub".to_string(),
            official: false,
        });
    }

    if !cat.distros.iter().any(|d| d.id == "bazzite-kde") {
        cat.distros.push(DistroSpec {
            id: "bazzite-kde".to_string(),
            family: DistroFamily::Fedora,
            adapter: "fedora-atomic-v1".to_string(),
            name: "Bazzite Desktop (KDE · AMD / Intel)".to_string(),
            version: "45".to_string(),
            codename: None,
            arch: "x86_64".to_string(),
            scene_badge_i18n: i18n_map(&[
                ("en", "Instant Gaming · Steam & Drivers Pre-Baked"),
                ("zh-CN", "开箱即玩 · 预烘焙 Steam 与核显/A卡驱动"),
                ("ja-JP", "即戦力ゲーミング · Steamとドライバ内蔵"),
                ("ko-KR", "즉시 플레이 게이밍 · Steam 및 드라이버 내장"),
            ]),
            summary_i18n: i18n_map(&[
                (
                    "en",
                    "Immutable Fedora Atomic gaming desktop with Steam, Proton, Lutris, MangoHud, GameMode, codecs, and AMD/Intel Mesa drivers pre-baked on the ISO — zero post-boot compilation wait.",
                ),
                (
                    "zh-CN",
                    "基于 Fedora Atomic 原子镜像的游戏与日常桌面：出厂已预装 Steam、Proton、MangoHud、GameMode、解码器与 AMD/Intel 驱动，配合离线包缓存开机零等待。",
                ),
                (
                    "ja-JP",
                    "Fedora Atomicベースの不変ゲーミングOS。Steam、Proton、MangoHud、GameMode、コーデック、AMD/IntelドライバがISOに統合済みで初回起動の待ち時間を解消します。",
                ),
                (
                    "ko-KR",
                    "Fedora Atomic 기반 불변 게이밍 데스크톱으로 Steam, Proton, MangoHud, GameMode, 코덱, AMD/Intel 드라이버가 ISO에 사전 내장되어 첫 부팅 대기 없이 바로 사용할 수 있습니다.",
                ),
            ]),
            iso: IsoSpec {
                filename: "bazzite-stable-amd64.iso".to_string(),
                size_bytes: 7_907_770_368,
                sha256: None,
                checksum_url: "https://download.bazzite.gg/bazzite-stable-amd64.iso-CHECKSUM"
                    .to_string(),
                relative_path: "bazzite-stable-amd64.iso".to_string(),
            },
            togo: Some(default_togo_spec(
                "gfl-togo-bazzite-kde-45-x86_64.raw.zst",
                6_442_450_944,
                19_327_352_832,
            )),
            pools: DistroPools {
                iso: "bazzite-releases".to_string(),
                pkg: "fedora".to_string(),
                rpmfusion: None,
                flathub: "flathub".to_string(),
            },
        });
    }

    if !cat.distros.iter().any(|d| d.id == "bazzite-nvidia") {
        cat.distros.push(DistroSpec {
            id: "bazzite-nvidia".to_string(),
            family: DistroFamily::Fedora,
            adapter: "fedora-atomic-v1".to_string(),
            name: "Bazzite Desktop (KDE · NVIDIA RTX)".to_string(),
            version: "45".to_string(),
            codename: None,
            arch: "x86_64".to_string(),
            scene_badge_i18n: i18n_map(&[
                ("en", "Instant Gaming · Pre-Baked NVIDIA RTX Drivers"),
                ("zh-CN", "N卡游戏直装 · 出厂自带 NVIDIA 独显驱动与 Steam"),
                ("ja-JP", "NVIDIA RTX特化 · ドライバとSteamを事前統合"),
                ("ko-KR", "NVIDIA RTX 최적화 · 드라이버 및 Steam 사전 내장"),
            ]),
            summary_i18n: i18n_map(&[
                (
                    "en",
                    "Bazzite KDE edition for RTX 20/30/40/50 & GTX 16xx GPUs with pre-built NVIDIA Open kernel drivers, Steam, Proton, and Wayland VRR ready on first login.",
                ),
                (
                    "zh-CN",
                    "专为 NVIDIA RTX 20/30/40/50 与 GTX 16 系独显打造：镜像内已预编译好 NVIDIA 驱动、Steam、Proton 与 Wayland 高刷支持，无需开机后再等编译驱动。",
                ),
                (
                    "ja-JP",
                    "RTX 20/30/40/50およびGTX 16シリーズ向けにNVIDIA Openカーネルドライバ、Steam、Proton、Wayland VRRを事前ビルド済み。",
                ),
                (
                    "ko-KR",
                    "RTX 20/30/40/50 및 GTX 16 시리즈 전용 에디션으로 NVIDIA 오픈 커널 드라이버, Steam, Proton, Wayland VRR이 사전 빌드되어 있습니다.",
                ),
            ]),
            iso: IsoSpec {
                filename: "bazzite-nvidia-open-stable-amd64.iso".to_string(),
                size_bytes: 8_079_671_296,
                sha256: None,
                checksum_url:
                    "https://download.bazzite.gg/bazzite-nvidia-open-stable-amd64.iso-CHECKSUM"
                        .to_string(),
                relative_path: "bazzite-nvidia-open-stable-amd64.iso".to_string(),
            },
            togo: Some(default_togo_spec(
                "gfl-togo-bazzite-nvidia-45-x86_64.raw.zst",
                6_979_321_856,
                21_474_836_480,
            )),
            pools: DistroPools {
                iso: "bazzite-releases".to_string(),
                pkg: "fedora".to_string(),
                rpmfusion: None,
                flathub: "flathub".to_string(),
            },
        });
    }

    for d in &mut cat.distros {
        match d.id.as_str() {
            "ubuntu-26.04-lts-desktop" => {
                fill_missing_i18n(
                    &mut d.scene_badge_i18n,
                    &[
                        ("ja-JP", "王道・高互換 · 迷ったらこれ"),
                        ("ko-KR", "최고의 호환성 · 가장 안정적인 표준 Linux"),
                    ],
                );
                fill_missing_i18n(
                    &mut d.summary_i18n,
                    &[
                        (
                            "ja-JP",
                            "普段使い・開発・古いPCの再生に最適。5年間の無償セキュリティ更新と最大の日本語・海外コミュニティを備えています。",
                        ),
                        (
                            "ko-KR",
                            "일상 업무, 개발, 구형 PC 부활에 가장 무난한 올라운더 배포판으로 5년 무료 보안 업데이트와 가장 큰 커뮤니티를 제공합니다.",
                        ),
                    ],
                );
                if d.togo.is_none() {
                    d.togo = Some(default_togo_spec(
                        "gfl-togo-ubuntu-26.04-amd64.raw.zst",
                        4_187_593_113,
                        15_032_385_536,
                    ));
                }
            }
            "fedora-kde-45" => {
                fill_missing_i18n(
                    &mut d.scene_badge_i18n,
                    &[
                        ("ja-JP", "Windows風の操作感 · 最新ドライバ＆ゲーム向き"),
                        ("ko-KR", "Windows와 친숙한 UI · 최신 드라이버 및 게이밍"),
                    ],
                );
                fill_missing_i18n(
                    &mut d.summary_i18n,
                    &[
                        (
                            "ja-JP",
                            "最初から馴染みのある下部タスクバーとスタートメニューを搭載。最新グラフィックドライバでゲームに強く、Snapなし。",
                        ),
                        (
                            "ko-KR",
                            "설치 직후 익숙한 하단 작업 표시줄과 시작 메뉴를 제공하며, 최신 그래픽 드라이버와 Snap 없는 쾌적한 환경을 갖췄습니다.",
                        ),
                    ],
                );
                if d.togo.is_none() {
                    d.togo = Some(default_togo_spec(
                        "gfl-togo-fedora-kde-45-x86_64.raw.zst",
                        3_543_348_019,
                        13_958_643_712,
                    ));
                }
            }
            _ => {}
        }
    }

    for p in &mut cat.curated_presets {
        match p.id.as_str() {
            "everyday" => {
                fill_missing_i18n(
                    &mut p.name_i18n,
                    &[
                        ("ja-JP", "日常オフィス＆メディア"),
                        ("ko-KR", "일상 오피스 & 미디어"),
                    ],
                );
                fill_missing_i18n(
                    &mut p.description_i18n,
                    &[
                        (
                            "ja-JP",
                            "ブラウザ、動画プレーヤー、オフィススイート、パスワード管理。",
                        ),
                        (
                            "ko-KR",
                            "브라우저, 미디어 플레이어, 오피스 제품군 및 비밀번호 관리자.",
                        ),
                    ],
                );
            }
            "gaming" => {
                fill_missing_i18n(
                    &mut p.name_i18n,
                    &[
                        ("ja-JP", "PCゲーミング即戦力パック"),
                        ("ko-KR", "PC 게이밍 올인원 팩"),
                    ],
                );
                fill_missing_i18n(
                    &mut p.description_i18n,
                    &[
                        (
                            "ja-JP",
                            "Steam (Proton)、Discord、Heroic、ProtonUp-Qt、GameMode、MangoHud、GPUドライバ。",
                        ),
                        (
                            "ko-KR",
                            "Steam (Proton), Discord, Heroic, ProtonUp-Qt, GameMode, MangoHud 및 GPU 드라이버.",
                        ),
                    ],
                );
            }
            "creator" => {
                fill_missing_i18n(
                    &mut p.name_i18n,
                    &[
                        ("ja-JP", "開発＆クリエイター"),
                        ("ko-KR", "크리에이터 & 개발자"),
                    ],
                );
                fill_missing_i18n(
                    &mut p.description_i18n,
                    &[
                        ("ja-JP", "VS Code、OBS Studio、GIMP、Blender、Obsidian。"),
                        ("ko-KR", "VS Code, OBS Studio, GIMP, Blender 및 Obsidian."),
                    ],
                );
            }
            "cn_daily" => {
                fill_missing_i18n(
                    &mut p.name_i18n,
                    &[
                        ("ja-JP", "中国語圏定番アプリ"),
                        ("ko-KR", "중국권 필수 앱 세트"),
                    ],
                );
                fill_missing_i18n(
                    &mut p.description_i18n,
                    &[
                        ("ja-JP", "WeChat、QQ、WPS Office。"),
                        ("ko-KR", "WeChat, QQ 및 WPS Office."),
                    ],
                );
            }
            _ => {}
        }
    }

    for a in &mut cat.curated_apps {
        match a.id.as_str() {
            "chrome" => fill_missing_i18n(
                &mut a.description_i18n,
                &[
                    (
                        "ja-JP",
                        "Google公式ブラウザ（公式アップデートリポジトリを自動登録）。",
                    ),
                    (
                        "ko-KR",
                        "Google 공식 웹 브라우저 (공식 업데이트 저장소 자동 등록).",
                    ),
                ],
            ),
            "vscode" => fill_missing_i18n(
                &mut a.description_i18n,
                &[
                    ("ja-JP", "Microsoft公式コードエディタパッケージ。"),
                    ("ko-KR", "Microsoft 공식 코드 에디터 패키지."),
                ],
            ),
            "steam" => fill_missing_i18n(
                &mut a.description_i18n,
                &[
                    (
                        "ja-JP",
                        "ProtonでWindowsゲームも動くValveのPCゲームプラットフォーム。",
                    ),
                    (
                        "ko-KR",
                        "Proton으로 Windows 게임을 실행할 수 있는 Valve PC 게임 플랫폼.",
                    ),
                ],
            ),
            "wechat" => fill_missing_i18n(
                &mut a.description_i18n,
                &[
                    ("ja-JP", "Tencent公式ネイティブLinuxクライアント。"),
                    ("ko-KR", "Tencent 공식 네이티브 Linux 클라이언트."),
                ],
            ),
            _ => {}
        }
    }

    let extra_apps = [
        (
            "firefox",
            "Mozilla Firefox (No-Snap)",
            "browser",
            &[
                (
                    "en",
                    "Fast, privacy-first Mozilla Firefox via pure Flathub/native build (no Snap startup lag).",
                ),
                (
                    "zh-CN",
                    "纯净无 Snap 版 Mozilla Firefox 浏览器（秒开无卡顿，支持硬件视频加速）。",
                ),
                (
                    "ja-JP",
                    "Snapなし高速起動のMozilla Firefoxブラウザ（ハードウェア動画再生対応）。",
                ),
                (
                    "ko-KR",
                    "Snap 없는 빠른 실행의 Mozilla Firefox 브라우저 (하드웨어 비디오 가속 지원).",
                ),
            ][..],
            "org.mozilla.firefox",
        ),
        (
            "lutris",
            "Lutris",
            "gaming",
            &[
                (
                    "en",
                    "Open gaming platform for Battle.net, EA App, Ubisoft Connect, and classic Windows games.",
                ),
                (
                    "zh-CN",
                    "全能 Linux 游戏管理器：一键运行暴雪战网、EA、育碧与经典单机 Windows 游戏。",
                ),
                (
                    "ja-JP",
                    "Battle.net、EA、Ubisoft、Windows名作ゲームを統合管理するオープンゲーミングランチャー。",
                ),
                (
                    "ko-KR",
                    "Battle.net, EA, Ubisoft 및 클래식 Windows 게임을 통합 실행하는 오픈 게이밍 런처.",
                ),
            ][..],
            "net.lutris.Lutris",
        ),
        (
            "bottles",
            "Bottles",
            "gaming",
            &[
                (
                    "en",
                    "Clean sandboxed Wine/Proton environments for running Windows apps and game launchers.",
                ),
                (
                    "zh-CN",
                    "清爽现代的 Wine/Proton 容器管理器，轻松隔离运行各类 Windows 独立软件与游戏。",
                ),
                (
                    "ja-JP",
                    "Windowsアプリやゲームをクリーンな独立環境で動かせるモダンなWine/Proton管理ツール。",
                ),
                (
                    "ko-KR",
                    "Windows 앱과 게임을 깔끔하게 격리된 Wine/Proton 환경에서 실행하는 관리 도구.",
                ),
            ][..],
            "com.usebottles.bottles",
        ),
    ];

    for (id, name, cat_name, desc_pairs, fp_id) in extra_apps {
        if !cat.curated_apps.iter().any(|a| a.id == id) {
            let mut installers = BTreeMap::new();
            for fam in [DistroFamily::Ubuntu, DistroFamily::Fedora] {
                installers.insert(
                    fam,
                    AppInstaller::Flatpak {
                        app_id: fp_id.to_string(),
                    },
                );
            }
            cat.curated_apps.push(CuratedApp {
                id: id.to_string(),
                name: name.to_string(),
                category: cat_name.to_string(),
                regions: regions_vec(&["*"]),
                description_i18n: i18n_map(desc_pairs),
                installers,
            });
        }
    }
}
