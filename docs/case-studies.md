# GoForLinux — 历史故障模式案例集（Case Studies）

> 本文档以客观、平实的工程复盘形式记录本项目在真实环境中遇到过的典型故障模式。
> **阅读提示**：
> - 每个案例都只是一类问题的**具体样本**，不是写死的检查清单，也不代表当时采取的修复方式是永久最优解。
> - 重点在于理解**“为什么实机行为与预期不符”**以及**“为什么之前的检查没有拦住”**，同时明确每条经验的适用边界，避免过度拟合到某个特定版本或特定发行版。
>
> **关联文档**：[AGENTS.md](../AGENTS.md)（工程宪法）、[design-tradeoffs.md](./design-tradeoffs.md)（架构权衡）、[UPSTREAM_CONTRACTS.md](./UPSTREAM_CONTRACTS.md)（当下上游契约快照）

---

## 案例 1：上游首启默认策略静默覆盖已注入的服务启用状态

- **现象**：在 Fedora Live 介质中，通过多 Initrd 将自定义的 systemd 服务文件及其 `multi-user.target.wants/` 软链正确合并进了目标根文件系统，但完整开机后服务并未运行，直接进入默认桌面。
- **真实原因**：通过串口查看 PID 1 日志发现，在 `switch-root` 后立即出现 `systemd[1]: Removed '/etc/systemd/system/multi-user.target.wants/...'`。Live 介质以空 `/etc/machine-id` 启动，触发了 `systemd` 的首启 `preset-all` 逻辑；而发行版内置的 `99-default-disable.preset` 以 `disable *` 结尾，导致未在 `.preset` 中显式声明启用的自定义单元被 PID 1 当场取消启用。同样的问题也出现在 To-Go 镜像的首启阶段（同时伴随 `systemd-firstboot.service` 阻塞终端）。
- **为何早期检查未捕获**：静态检查（L0）和在 `pre-pivot` 阶段截断的直启内核测试（L2）只验证了软链文件确实被复制到了 `$NEWROOT`，在 PID 1 接管并执行 `preset-all` 之前就已退出。
- **可泛化的教训**：
  - 文件落盘成功不等于目标 init 系统在真实启动事务中会接受该状态；
  - 涉及 `first-boot` 语义（空 `machine-id`）的系统，必须把发行版自身的默认 preset / firstboot 策略当作输入环境的一部分来验证。
- **防过拟合边界**：不要把“到处写 `00-*.preset`”当成通用模板。该现象仅在 systemd 触发首启 `preset-all` 且上游默认策略为默认禁用时生效；若未来采用不依赖 `/etc/systemd/system/*.wants` 启用机制的方案（或上游改变首启行为），需以实测为准。

---

## 案例 2：上游目录演进为符号链接导致归档解压破坏目标根结构

- **现象**：在 Ventoy 注入或 initramfs overlay 归档中，向 `/usr/lib/dracut/hooks/` 或顶级 `/lib/` 写入钩子文件，在部分发行版（如 Dracut 111+ 及 Atomic 镜像）上触发钩子不执行甚至破坏 usrmerge 符号链接。
- **真实原因**：检查真实目标 ISO 的 initrd 归档列表后确认，上游已将 `/lib` 规范化为指向 `usr/lib` 的符号链接，且新版本 Dracut 在部分镜像中将 `usr/lib/dracut/hooks` 改为指向 `../../../var/lib/dracut/hooks` 的符号链接。归档提取工具（tar / cpio）若在包内携带同名目录条目，可能覆盖符号链接或使路径落空。
- **为何早期检查未捕获**：开发时沿用了旧版本的目录记忆，没有对真实目标 ISO 的多段 initrd 执行解包列出，也没有在静态检查阶段校验归档内目录项与目标根符号链接是否冲突。
- **可泛化的教训**：
  - 向外部根文件系统投递 tar/cpio 归档时，不能假设目标路径一定是真实目录，必须以真实目标镜像的目录树为依据；
  - 归档结构本身很适合用毫秒级静态校验检查，不必等到实机启动崩溃再发现。
- **防过拟合边界**：`var/lib/dracut/hooks` 是当前 Dracut 版本的路径，不保证永久不变。真正需要保留的不是写死某条路径，而是“先解包核对真实目标 initrd，再决定投递位置”的做法。

---

## 案例 3：构建环境与目标运行环境不一致引发的隐蔽运行时故障

- **现象**：两类表面无关的实机故障具有相同根源：
  1. 在非 SELinux 宿主机（如 Ubuntu CI runner）上构建的 Fedora To-Go 镜像，在首次 `SELINUX=enforcing` 实机启动时无法正常启动 PID 1 或登录会话；
  2. 在 Fedora 45 桌面环境中安装单个输入法配置组件（`kcm-fcitx5`）时，仅升级了部分 KDE Frameworks 6 依赖，导致 Plasma 桌面启动后因动态库未定义符号（`undefined symbol`）黑屏。
- **真实原因**：
  1. 非 SELinux 宿主创建的文件缺少 `security.selinux` 扩展属性（如 `/usr/lib/systemd/systemd` 的 `init_exec_t`），且精简包列表遗漏了 `systemd-pam`；
  2. 上游仓库滚动更新使新安装的单个包与预装镜像内的旧 `kf6-*` 共享库出现次版本 ABI 错位。
- **为何早期检查未捕获**：宿主端单测与过时的容器镜像无法反映目标版本的仓库状态、动态链接符号与 SELinux 扩展属性；镜像构建脚本也没有在产出前对根文件系统执行离线契约审计。
- **可泛化的教训**：
  - 跨发行版交叉构建系统镜像时，宿主机默认文件系统属性（xattr、权限、包集合）往往与目标运行环境存在隐性偏差，必须在镜像产出阶段显式校验；
  - 包管理器与动态库 ABI 问题高度依赖**当下真实目标仓库版本**，只能使用与目标一致的版本环境检测。
- **防过拟合边界**：不要把“装完任意包都顺手全量升级 `kf6-*`”泛化为所有发行版的标准动作；同样，SELinux xattr 要求只适用于启用 SELinux 的发行版。核心要点在于构建/测试环境与目标版本对齐，而非照搬某次具体包操作。

---

## 案例 4：上游安装器与引导配置的非公开细节变动

- **现象**：
  1. Ubuntu 安装期将离线缓存挂载在 `/target/run/...` 时，`curtin in-target` 阶段内看不到挂载内容；
  2. Fedora 45 Live ISO 自带的 `/boot/grub2/grub.cfg` 被包裹进 GoForLinux `submenu` 后，在 GRUB 2.12 下触发语法报错（`grub_script_yyerror`）。
- **真实原因**：
  1. `curtin in-target` 在进入目标 chroot 时会将宿主的 `/run` 重新 bind-mount 覆盖 `/target/run`，掩盖了此前挂在 `/target/run/` 下的子挂载点；
  2. 上游 Fedora 45 Kiwi 生成的 `grub.cfg` 在 `if [ "$grub_platform" == "efi" ]` 块内嵌套了 `function load_video { ... }`，外层再包一层 `submenu` 时触发了 GRUB 2.12 的语法限制。
- **为何早期检查未捕获**：对 `curtin` 挂载行为停留在经验假设；对改写后的 `grub.cfg` 最初未在合并真实上游 ISO 片段后执行 `grub-script-check`。
- **可泛化的教训**：
  - 凡是对上游生成的配置进行二次包裹或拼接，必须对**拼装后的最终产物**直接跑对应解析器检查，不能只测孤立模板；
  - 尽量减少对安装器内部挂载树和临时目录布局的依赖，选择语义更稳定的路径或公开接口。
- **防过拟合边界**：这些都是特定工具版本（Subiquity/curtin、Kiwi/GRUB 2.12）的当下行为。若未来上游修改默认模板或改用不同安装框架，对应处理逻辑应当同步简化或删除，而非长期保留无用的文本改写代码。

---

## 案例 5：区分测试基础设施噪音与真实产品缺陷

- **现象**：在嵌套 KVM 自动化验证中遇到两类干扰：
  1. 开启 `q35,smm=on`（OVMF Secure Boot）且分配 `-m 4096` 或多 vCPU 时，QEMU 在引导早期即因嵌套虚拟化 SMM 硬件异常中止；
  2. Fedora / Bazzite 在 KVM 虚拟机中正常装机并进入系统后，`systemctl --failed` 仍报告 `mcelog.service` 失败（Bazzite 还报告 `systemd-remount-fs.service` 失败）。
- **真实原因**：
  1. 这是嵌套 KVM 环境下 QEMU/OVMF SMM 内存布局与多核 SMI 模拟的已知边界条件，并非目标镜像或固件配置错误；
  2. 虚拟化 CPU 不暴露裸机硬件 MCE 寄存器，`mcelog.service` 在虚拟 CPU 上预期退出；Atomic OSTree 模式下只读 `/sysroot` 会触发上游自身的 `systemd-remount-fs.service` 报错，两者均与 GoForLinux 配置无关。
- **为何值得记录**：若直接为了“让测试变绿”而关掉 Secure Boot 或删掉 `systemctl --failed` 检查，就会丧失真正的回归防护能力；反之，若不区分环境噪音，CI 门禁就会持续误报并最终被开发者忽略。
- **可泛化的教训**：
  - 遇到自动化门禁失败时，先用原始 stderr/日志区分“产品缺陷”还是“测试底座限制”；
  - 对确认为虚拟化环境噪音的项，应保留原始遥测输出供审计，仅做最小范围、显式标注的白名单过滤，绝不放宽对产品自身服务与安全边界的断言。
- **防过拟合边界**：`-m 2048 -smp 1` 与特定单位过滤仅针对当前所用的嵌套 KVM + QEMU 版本；若运行环境升级为裸机 KVM 或新版 QEMU/固件，应重新验证并在不再需要时移除对应限制。

---

## 案例 6：Linux To Go 实机首启登录失败、语言回落英文与下载估算异常

- **现象**：在实机上使用 Linux To Go 运行 Bazzite AMD 时出现四类问题：
  1. 登录界面仍为英文，且输入界面设置的账号密码提示不正确；
  2. GitHub Releases 自动切分的 `.raw.zst.part00/.part01/...` 分卷无法在界面直接选用，直连 GitHub 拉取与校验文件在受限网络下容易失败；
  3. 离线预打包估算体积显示数千亿 GiB，且多线程/分卷下载与刷写进度条在中途长时间卡住后骤然完成；
  4. 将网络区域设为日本（JP）时，测速仍混入宿主中国时区的镜像池，且缺少“关闭镜像源、直连官方”的总开关。
- **真实原因**：
  1. **前端启动竞态 + 目标端首启顺序缺陷**：应用启动时 `getHostDefaults()` 与 10 秒超时的目录拉取串行等待，且仅点击切换发行版（`distroTouched`）就会跳过宿主中文区域/语言默认回填；同时非 ASCII 显示名会静默生成英文用户名 `linuxuser` 而无醒目提示。在目标端，`gfl-togo-early.service` 依赖了 `systemd-udev-settle.service` 且先触发了 `udevadm trigger`，`GFLSEED` 搜索未限定于当前启动整盘，且缺少在 `display-manager.service` 启动前同步更新 PID 1 的 `LANG` 环境（`systemctl set-environment`）及 `/home -> /var/home` 的 SELinux `restorecon` 映射。
  2. **OSTree 静态增量字节序误判 + 二次拷盘与校验阶段混叠**：Flathub OSTree `delta superblock` 元数据使用 `ostree.endianness`（`b'l'` 为小端，`b'B'` 为大端），解析器误将其硬编码按大端读取导致字节序反转溢出；分卷下载在最后一个分块落盘后整块复制合并（1.9 GiB 阻塞），且提权写盘助手把写入前的 SHA-256 校验与真实扇区写入上报成同一进度字段。
  3. **区域标签泄漏**：`region_tags()` 在显式选择 `jp`/`kr` 时仍叠加宿主时区标签（例如 `Asia/Shanghai` 注入 `"cn"`）。
- **为何早期检查未捕获**：
  - 早期 `togo-gate` 仅以英文默认配置与空白虚拟宿主盘通过 SSH 公钥登录，未测试中文非 ASCII 配置、未在宿主盘放置诱饵 `GFLSEED`、也未通过真实 `libpam` 校验密码登录和显示管理器 `LANG` 环境；
  - OSTree 解析器单测此前只构造了大端夹具，未覆盖 Flathub 实际下发的小端 `ostree.endianness = b'l'` 样本。
- **可泛化的教训**：
  - 认证、语言与磁盘隔离等用户面契约必须在真实目标环境下直接验证最终生效结果（真实 `pam_authenticate`、PID 1 `LANG` 环境、诱饵盘全盘哈希对比），而非只查配置文件是否写入；
  - 任何二进制协议解析器（GVariant/OSTree/FAT/GPT）都应直接用上游真实字节样本校验端序和边界，且多阶段流水线必须保持单一进度真源与零冗余磁盘拷贝。
- **防过拟合边界**：不要把“总是回填宿主语言”或“写死特定 GitHub 加速域名”当成硬约束；显式用户选择必须始终优先，第三方镜像与 GitHub 加速通道必须可关闭且绝不放松 Minisign Ed25519 + SHA-256 密码学校验。

---

## 案例 7：宿主机本机回环代理透传至目标系统导致新装 Linux 在线阶段整体失败

- **现象**：在 Windows 制作机配置本机代理（如 `http://127.0.0.1:<port>`）加速下载 Bazzite 随身盘镜像与 `GFLCACHE` 离线包后，实机启动目标系统：离线打包的 7 个 Flatpak（含 `org.fcitx.Fcitx5` + `ChineseAddons`）与 11 个运行时已成功安装，但随后联网补齐剩余 4 个 Extra Data 应用时，`gfl-agent apply --stage retry` 在约 2 秒内即把全部 11 个 Flatpak 标为 `FAILED`，同时开机仍弹出上游 Bazzite 的 Fcitx5 移除提示通知。
- **真实原因**：
  1. **宿主机与目标机网络作用域未隔离**：制作机上的 `127.0.0.1:<port>` 代理被无条件写入目标系统的 `plan-secrets.json` 与 `/etc/environment.d/95-goforlinux-proxy.conf`。新装 Linux 上并不存在该本机代理进程，所有桌面应用与 `curl`/`flatpak` 请求均在 `0 ms` 连接被拒；
  2. **目标机缺少代理可达性回退、环境变量隔离与诊断日志**：`probe_url()` 丢弃了 `curl`/`wget` 退出码与 stderr 导致日志无报错细节，且代理不可达时未剥离继承的 `*_proxy` 环境变量回退直连；
  3. **状态覆写与首启竞态**：`flatpak_online_stage()` 在镜像探测失败早退时未先过滤已安装的 Flatpak，直接把离线已装好的 7 个应用也写进了 `failed` 清单；上游 `/usr/share/ublue-os/announcements/fcitx5-flatpak.msg.json` 未设条件且 `togo.rs` 在 `display-manager.service` 启动前尚未写入 Flatpak Fcitx5 配置与公告已读标记。
- **为何早期检查未捕获**：
  - 早期单元测试与容器测试（`scenarios.rs`、`verify-upstream-contracts.py`、`run-agent-tests.sh`）本身直接用 `http://127.0.0.1:7890` 作为测试夹具来验证 `0600` 凭据隔离，并用始终返回成功的 mock `curl` 掩盖了目标机实际不可达该回环地址的事实；
  - 对 Bazzite 公告弹窗的抑制之前只停留在安装好 Flatpak 本身，未检查上游 `/usr/libexec/bazzite-announcement` 的实际已读机制。
- **可泛化的教训**：
  - 任何运行在**制作宿主机**上的网络参数（代理、本地路径、宿主机环境变量）都不能默认等同于**目标系统**的运行时配置；跨机器边界必须默认隔离（opt-in），并对不可跨机路由的地址（回环、链路本地、本机别名）在 Schema、生成期与目标端执行三层 fail-closed 防护；
  - 批处理阶段（如 Flatpak 在线补齐）发生前置早退时，只能将**尚未完成**的项标记为失败，绝不能覆写已完成的离线成果；
  - 测试夹具应使用与真实拓扑语义一致的样本（例如用可路由局域网地址测目标代理传递、用回环地址专门测拦截负例），避免“自圆其说”的夹具掩盖真实边界缺陷。
- **防过拟合边界**：不要把“彻底禁止目标系统配置代理”当成硬规则，也不要依赖特定代理客户端端口或硬编码某个 DNF/APT 版本的未实测参数（例如实测确认 `dnf5 5.4.6.0` 下 `--setopt=proxy=_none_` 无效，必须使用 `--setopt=proxy= --setopt=*.proxy=`）。局域网共享代理在用户显式勾选后仍应受支持，并在漫游不可达时通过标准直连回退保证可用性。
