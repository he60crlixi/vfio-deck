# VFIO Deck

> Linux 无重启显卡热切（VFIO GPU Passthrough）& Looking Glass 桌面控制中心（Tauri v2 + Rust + React）

**VFIO Deck** 是一款面向 Arch Linux / KDE Wayland 双显卡直通玩家的轻量级原生桌面控制面板，用来替代零散的终端脚本和多个桌面快捷方式。

## ✨ Phase 1（当前版本 v0.2.0）功能

- **一键控制**：启动 Windows VM、唤起 Looking Glass、优雅停止 VM、二次确认强制断电、静默启动 VM
- **实时硬件遥测面板**（轮询不唤醒 `libvirtd`，平时保持零虚拟机后台进程）：
  - 独显 PCI 驱动状态（`vfio-pci` / `nvidia`）与电源状态（`D0` / `D3cold`）
  - eBPF 独显屏蔽状态，支持一键临时切换回 Linux 宿主机使用独显
  - Looking Glass 与 `/dev/kvmfr0` 状态
  - 2MB 内存大页分配与释放状态
  - 共享游戏盘（`/mnt/data`）宿主机/VM 切换状态
  - `virbr0` 与 `dae` 透明分流动态挂载状态
- **快捷工具**：
  - 一键打开 Virtio-FS 共享目录（`~/VMShare`）
  - 一键打包并热插 Windows 工具光盘（`virtio-win-guest-tools` + `WinFsp`）
- **实时运行日志终端**：实时流式显示 `vfio-vm` 命令输出
- **系统托盘常驻**：关闭窗口自动最小化到托盘，托盘菜单直接启停 VM / 唤起 Looking Glass

## 🗺️ Phase 2（规划中）

- 面向新 Linux 用户的全自动 VFIO 引导配置向导（硬件 IOMMU / MUX 体检、ACPI `SSDT` 提取与满血功耗解锁、Looking Glass / Virtio-FS / `dae` 一键部署）
- 一键拉取并打包完整 Windows 驱动与工具包（显卡驱动引导、Looking Glass Host、VirtIO 驱动、WinFsp）热插进 VM

## 🛠️ 构建与安装（Arch Linux）

### 依赖

```bash
sudo pacman -S --needed webkit2gtk-4.1 libayatana-appindicator librsvg base-devel
```

需要配合宿主机上的 `/usr/local/bin/vfio-vm`（详见 [arch-laptop-vfio-hotswap-guide](https://github.com/he60crlixi/arch-laptop-vfio-hotswap-guide)）以及对应的免密 `sudoers` 规则。

### 本地构建

```bash
npm install
npm run tauri build
```

编译产物位于 `src-tauri/target/release/vfio-deck`。

## 📄 License

MIT
