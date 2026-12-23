# VFIO Deck

> Linux 无重启显卡热切（VFIO GPU Passthrough）、Looking Glass 控制中心 & 全流程一键配置向导（Tauri v2 + Rust + React）

基于实战指南 [arch-laptop-vfio-hotswap-guide](https://github.com/he60crlixi/arch-laptop-vfio-hotswap-guide) 完整实现 **Phase 1（日常控制面板）+ Phase 2（六大模块全自动配置向导）**，面向 Arch Linux（Tier 1 原生适配）并逐步扩展至 Fedora / Debian / Ubuntu / openSUSE（Tier 2 适配与多发行版 CI 自动打包）。

---

## ✨ v1.0.0 核心特性（全部阶段闭环）

### 1. 硬件体检与智能参数推荐（Module 1）
- 自动扫描 **CPU 大小核拓扑（P-Core / E-Core）**、物理地址位宽（自动推荐 Intel `<maxphysaddr limit='39'/>` 防 DMA 映射 `-22` 崩溃）、内存容量。
- 自动探测 **双显卡 PCI ID、伴生音频、IOMMU 分组隔离性、MUX（Hybrid / Ultimate）以及 ASUS G-Helper 持久 Eco 断电状态（`dgpu_disable=1` 一键唤醒重扫）**。
- 自动探测桌面环境分辨率、刷新率与 **Wayland 小数缩放比例**，精准计算最优 `kvmfr static_size_mb` 与 `fractionScale=yes`。
- 扫描所有物理磁盘并**强制禁止选择 `/`、`/boot`、`/efi`、`/home` 所在盘**，杜绝误直通宿主机系统盘。
- 扫描结果一键生成完整推荐参数，并支持用户在「参数调优」页对所有参数完全自主修改。

### 2. 宿主机环境与依赖分步部署（Module 2）
- 内置多发行版包管理适配层：**Arch Linux（`pacman` + `paru`/`yay` AUR）**、Fedora（`dnf`）、Debian/Ubuntu（`apt`）、openSUSE（`zypper`）。
- 图形化展示缺失组件清单，支持软件内按步骤一键安装。
- 修改任何系统文件（`/etc/modprobe.d/kvmfr.conf`、`/etc/udev/rules.d/99-kvmfr.rules`、`/etc/libvirt/qemu.conf`、`~/.config/looking-glass/client.ini`）前**强制展示 Diff 预览**。

### 3. 开机 eBPF 独显防占卡与通用热切主控脚本（Module 3-Host）
- 生成完全参数化的 `/etc/vfio-deck/config.env` 与通用 `/usr/local/bin/vfio-vm`（支持 NVIDIA & AMD，无任何硬编码 PCI/VM/挂载点）。
- 部署带 `nvidia-modprobe` 预建 19 节点逻辑的 `vfio-ebpf-shield.service`，避免 KDE Wayland 桌面进程占卡与 `KWIN_DRM_DEVICES` 黑屏。

### 4. ACPI 虚拟电池与笔记本满血功耗解锁（Module 3-ACPI）
- 自动读取宿主机 `/sys/firmware/acpi/tables/SSDT*` 并通过 `iasl -d` 提取本机真实 `NVDA0820 (NVPCF)` 参数（`ACBT` / `AMAT` / `ATPP` / `Case 1/3/4`）。
- 支持用户自主调节 Base TGP / Dynamic Boost 功耗增量或切换为纯虚拟电池模板（`ADP1 + BAT0`），一键调用 `iasl` 编译并安装 `/var/lib/libvirt/images/SSDT1.dat`，彻底消除 Code 43 与 65W 锁功耗。

### 5. Libvirt Q35 + OVMF + TPM 2.0 XML 智能构建（Module 4）
- 支持一键创建 `qcow2` 系统盘镜像（`preallocation=metadata`）。
- 支持一键切换 **「阶段 A：系统安装模式（临时 QXL + Windows ISO）」** 与 **「阶段 B：正式直通模式（移除 QXL + 独显 `multifunction='on'` + KVMFR + SSDT1 + Virtio-FS + PipeWire）」**，支持实时 XML 编辑与 Diff 对比。

### 6. Windows 客户机组件分步下载与工具光盘打包（Module 5）
- 集成在软件内**分步下载、实时进度条、SHA256 校验、HTML 跳转页拦截**与本地安装包导入：
  1. `virtio-win-guest-tools.exe`（全套驱动 + SPICE 剪贴板 + QEMU Guest Agent + VirtIO-FS）
  2. `winfsp-*.msi`（映射宿主机共享目录为 Windows 磁盘）
  3. `looking-glass-host`（自动检测宿主机客户端版本并版本对齐）
  4. `Virtual-Display-Driver`（无物理欺骗器高刷虚拟显示器）
  5. 显卡官方驱动 `.exe`（本地导入离线打包）
  6. `virtio-win.iso`（可选，全新装机加载 `viostor` 磁盘驱动）
- 自动生成 `00-一键安装清单.txt` 与 `01-Install-Helper.ps1`，打包 `VFIO_DECK_SETUP.iso` 并支持 `virsh change-media` 热插进运行中的 Windows 光驱。

### 7. 事务快照与一键安全回滚（Module 6）
- 每次修改系统配置前自动在 `~/.local/share/vfio-deck/backups/<timestamp>/` 保存原文件快照与清单，随时可在「快照回滚」页一键恢复。

### 8. 日常控制面板与系统托盘（Phase 1）
- 一键启动 VM / 唤起 Looking Glass / 优雅停止 / 强制断电 / 占卡进程检测与非关键进程清理 / 高级手动开关 / 实时流式终端日志 / 系统托盘常驻。

---

## 📦 安装方式

### Arch Linux（Tier 1 原生支持）

#### 方式 A：通过 AUR 安装
```bash
paru -S vfio-deck
# 或
yay -S vfio-deck
```

#### 方式 B：从 GitHub Releases 下载安装包
前往 [Releases](https://github.com/he60crlixi/vfio-deck/releases) 下载对应发行版安装包：
- **Arch Linux**: `vfio-deck-*.pkg.tar.zst`（`sudo pacman -U vfio-deck-*.pkg.tar.zst`）
- **Fedora / Nobara / openSUSE**: `*.rpm`（`sudo dnf install ./vfio-deck-*.rpm`）
- **Debian / Ubuntu / Pop!_OS**: `*.deb`（`sudo apt install ./vfio-deck_*.deb`）
- **通用 Linux**: `*.AppImage`（`chmod +x *.AppImage && ./vfio-deck*.AppImage`）

#### 方式 C：源码本地构建（Arch Linux）
```bash
sudo pacman -S --needed webkit2gtk-4.1 libayatana-appindicator librsvg base-devel rust nodejs npm
git clone https://github.com/he60crlixi/vfio-deck.git
cd vfio-deck
npm ci
npm run build
cargo build --release --manifest-path src-tauri/Cargo.toml
sudo install -Dm755 src-tauri/target/release/vfio-deck /usr/bin/vfio-deck
sudo install -Dm644 packaging/vfio-deck.desktop /usr/share/applications/vfio-deck.desktop
```

---

## 🗺️ 发行版适配路线图

| 发行版系列 | 支持等级 | 包管理器 | 打包产物 |
| :--- | :--- | :--- | :--- |
| **Arch Linux / CachyOS / EndeavourOS / Manjaro** | Tier 1（完整适配） | `pacman` + `paru`/`yay` | AUR `PKGBUILD` + `.pkg.tar.zst` |
| **Fedora / Nobara** | Tier 2（已适配） | `dnf` | GitHub Release `.rpm` |
| **Debian / Ubuntu / Pop!_OS** | Tier 2（已适配） | `apt` | GitHub Release `.deb` |
| **openSUSE** | Tier 2（已适配） | `zypper` | GitHub Release `.rpm` / `.AppImage` |

---

## 📄 License

MIT
