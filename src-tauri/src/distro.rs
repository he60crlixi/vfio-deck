use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DistroInfo {
    pub id: String,
    pub family: String, // "arch" | "fedora" | "debian" | "opensuse" | "unknown"
    pub pretty_name: String,
    pub support_tier: String, // "tier1" | "tier2" | "experimental"
    pub pkg_manager: String,
    pub aur_helper: Option<String>,
    pub ovmf_code_path: String,
    pub ovmf_vars_template: String,
    pub bootloader: String, // "grub" | "systemd-boot" | "limine" | "unknown"
    pub initramfs_tool: String, // "mkinitcpio" | "dracut" | "initramfs-tools" | "unknown"
    pub core_packages: Vec<PackageSpec>,
    pub optional_packages: Vec<PackageSpec>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PackageSpec {
    pub id: String,
    pub pkg_name: String,
    pub label: String,
    pub purpose: String,
    pub installed: bool,
    pub source: String, // "repo" | "aur" | "manual"
    pub optional: bool,
}

fn parse_os_release() -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Ok(content) = fs::read_to_string("/etc/os-release") {
        for line in content.lines() {
            if let Some((k, v)) = line.split_once('=') {
                map.insert(
                    k.trim().to_string(),
                    v.trim().trim_matches('"').to_string(),
                );
            }
        }
    }
    map
}

fn cmd_exists(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn is_pkg_installed(family: &str, pkg: &str, fallback_bin: Option<&str>) -> bool {
    let checked = match family {
        "arch" => Command::new("pacman")
            .args(["-Qq", pkg])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false),
        "fedora" | "opensuse" => Command::new("rpm")
            .args(["-q", pkg])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false),
        "debian" => Command::new("dpkg-query")
            .args(["-W", "-f=${Status}", pkg])
            .output()
            .map(|o| {
                o.status.success()
                    && String::from_utf8_lossy(&o.stdout).contains("install ok installed")
            })
            .unwrap_or(false),
        _ => false,
    };
    if checked {
        return true;
    }
    if let Some(bin) = fallback_bin {
        return cmd_exists(bin);
    }
    false
}

fn detect_bootloader() -> String {
    if Path::new("/boot/loader/loader.conf").exists() || Path::new("/efi/loader/loader.conf").exists()
    {
        "systemd-boot".to_string()
    } else if Path::new("/etc/default/grub").exists() {
        "grub".to_string()
    } else if Path::new("/boot/limine.conf").exists() || Path::new("/boot/limine/limine.conf").exists() {
        "limine".to_string()
    } else {
        "unknown".to_string()
    }
}

fn detect_initramfs_tool() -> String {
    if Path::new("/etc/mkinitcpio.conf").exists() {
        "mkinitcpio".to_string()
    } else if cmd_exists("dracut") {
        "dracut".to_string()
    } else if cmd_exists("update-initramfs") {
        "initramfs-tools".to_string()
    } else {
        "unknown".to_string()
    }
}

fn detect_ovmf_paths(family: &str) -> (String, String) {
    let candidates: &[(&str, &str)] = match family {
        "arch" => &[
            (
                "/usr/share/edk2/x64/OVMF_CODE.4m.fd",
                "/usr/share/edk2/x64/OVMF_VARS.4m.fd",
            ),
            (
                "/usr/share/edk2-ovmf/x64/OVMF_CODE.4m.fd",
                "/usr/share/edk2-ovmf/x64/OVMF_VARS.4m.fd",
            ),
        ],
        "fedora" => &[
            (
                "/usr/share/edk2/ovmf/OVMF_CODE.fd",
                "/usr/share/edk2/ovmf/OVMF_VARS.fd",
            ),
            (
                "/usr/share/edk2/ovmf/OVMF_CODE_4M.qcow2",
                "/usr/share/edk2/ovmf/OVMF_VARS_4M.qcow2",
            ),
        ],
        "debian" => &[
            (
                "/usr/share/OVMF/OVMF_CODE_4M.fd",
                "/usr/share/OVMF/OVMF_VARS_4M.fd",
            ),
            (
                "/usr/share/OVMF/OVMF_CODE.fd",
                "/usr/share/OVMF/OVMF_VARS.fd",
            ),
        ],
        _ => &[
            (
                "/usr/share/qemu/ovmf-x86_64-code.bin",
                "/usr/share/qemu/ovmf-x86_64-vars.bin",
            ),
            (
                "/usr/share/edk2/x64/OVMF_CODE.4m.fd",
                "/usr/share/edk2/x64/OVMF_VARS.4m.fd",
            ),
        ],
    };

    for (code, vars) in candidates {
        if Path::new(code).exists() {
            return (code.to_string(), vars.to_string());
        }
    }
    (candidates[0].0.to_string(), candidates[0].1.to_string())
}

pub fn detect_distro(override_family: Option<&str>) -> DistroInfo {
    let os = parse_os_release();
    let id = os
        .get("ID")
        .cloned()
        .unwrap_or_else(|| "linux".to_string())
        .to_lowercase();
    let id_like = os
        .get("ID_LIKE")
        .cloned()
        .unwrap_or_default()
        .to_lowercase();
    let pretty_name = os
        .get("PRETTY_NAME")
        .cloned()
        .unwrap_or_else(|| "Linux".to_string());

    let detected_family = if id == "arch"
        || id == "cachyos"
        || id == "endeavouros"
        || id == "manjaro"
        || id == "garuda"
        || id_like.contains("arch")
    {
        "arch"
    } else if id == "fedora" || id == "nobara" || id == "bazzite" || id_like.contains("fedora") {
        "fedora"
    } else if id == "debian"
        || id == "ubuntu"
        || id == "pop"
        || id == "linuxmint"
        || id_like.contains("debian")
        || id_like.contains("ubuntu")
    {
        "debian"
    } else if id.starts_with("opensuse") || id_like.contains("suse") {
        "opensuse"
    } else {
        "unknown"
    };

    let family = match override_family {
        Some(f) if !f.is_empty() && f != "auto" => f,
        _ => detected_family,
    }
    .to_string();

    let (support_tier, pkg_manager) = match family.as_str() {
        "arch" => ("tier1".to_string(), "pacman".to_string()),
        "fedora" => ("tier2".to_string(), "dnf".to_string()),
        "debian" => ("tier2".to_string(), "apt".to_string()),
        "opensuse" => ("tier2".to_string(), "zypper".to_string()),
        _ => ("experimental".to_string(), "unknown".to_string()),
    };

    let aur_helper = if family == "arch" {
        if cmd_exists("paru") {
            Some("paru".to_string())
        } else if cmd_exists("yay") {
            Some("yay".to_string())
        } else {
            None
        }
    } else {
        None
    };

    let (ovmf_code_path, ovmf_vars_template) = detect_ovmf_paths(&family);
    let bootloader = detect_bootloader();
    let initramfs_tool = detect_initramfs_tool();

    let core_packages = build_core_packages(&family);
    let optional_packages = build_optional_packages(&family);

    DistroInfo {
        id,
        family,
        pretty_name,
        support_tier,
        pkg_manager,
        aur_helper,
        ovmf_code_path,
        ovmf_vars_template,
        bootloader,
        initramfs_tool,
        core_packages,
        optional_packages,
    }
}

fn spec(
    family: &str,
    id: &str,
    pkg_name: &str,
    label: &str,
    purpose: &str,
    bin: Option<&str>,
    source: &str,
    optional: bool,
) -> PackageSpec {
    PackageSpec {
        id: id.to_string(),
        pkg_name: pkg_name.to_string(),
        label: label.to_string(),
        purpose: purpose.to_string(),
        installed: is_pkg_installed(family, pkg_name, bin),
        source: source.to_string(),
        optional,
    }
}

fn build_core_packages(family: &str) -> Vec<PackageSpec> {
    match family {
        "arch" => vec![
            spec(family, "qemu", "qemu-desktop", "QEMU Desktop", "KVM/QEMU 虚拟化核心（支持 SPICE/PipeWire）", Some("qemu-system-x86_64"), "repo", false),
            spec(family, "libvirt", "libvirt", "Libvirt", "虚拟机生命周期与 PCI 直通编排守护进程", Some("virsh"), "repo", false),
            spec(family, "ovmf", "edk2-ovmf", "EDK2 OVMF", "UEFI 虚拟固件（Windows 11 必需）", None, "repo", false),
            spec(family, "swtpm", "swtpm", "SWTPM 2.0", "软件 TPM 2.0 模拟器（Windows 11 必需）", Some("swtpm"), "repo", false),
            spec(family, "dnsmasq", "dnsmasq", "dnsmasq", "Libvirt default NAT 虚拟网络与 DHCP", Some("dnsmasq"), "repo", false),
            spec(family, "virtiofsd", "virtiofsd", "virtiofsd", "宿主机与虚拟机原生高速共享目录后端", None, "repo", false),
            spec(family, "acpica", "acpica", "ACPICA (iasl)", "反编译主板 SSDT 并编译满血功耗 SSDT1.dat", Some("iasl"), "repo", false),
            spec(family, "xorriso", "xorriso", "xorriso", "打包 Windows 驱动与工具虚拟光盘 ISO", Some("xorriso"), "repo", false),
            spec(family, "dmidecode", "dmidecode", "dmidecode", "读取宿主机 SMBIOS 信息供 VM 透传", Some("dmidecode"), "repo", false),
            spec(family, "psmisc", "psmisc", "psmisc (fuser)", "精确扫描占卡进程与游戏盘占用进程", Some("fuser"), "repo", false),
            spec(family, "openbsd-netcat", "openbsd-netcat", "netcat", "Libvirt SSH/Socket 通信辅助工具", Some("nc"), "repo", false),
        ],
        "fedora" => vec![
            spec(family, "qemu", "qemu-kvm", "QEMU KVM", "KVM/QEMU 虚拟化核心", Some("qemu-system-x86_64"), "repo", false),
            spec(family, "libvirt", "libvirt", "Libvirt", "虚拟机与直通管理服务", Some("virsh"), "repo", false),
            spec(family, "ovmf", "edk2-ovmf", "EDK2 OVMF", "UEFI 虚拟固件", None, "repo", false),
            spec(family, "swtpm", "swtpm", "SWTPM 2.0", "TPM 2.0 模拟器", Some("swtpm"), "repo", false),
            spec(family, "dnsmasq", "dnsmasq", "dnsmasq", "虚拟网络 DHCP/NAT", Some("dnsmasq"), "repo", false),
            spec(family, "virtiofsd", "virtiofsd", "virtiofsd", "Virtio-FS 共享目录后端", None, "repo", false),
            spec(family, "acpica", "acpica-tools", "ACPICA (iasl)", "ACPI SSDT 反编译与编译", Some("iasl"), "repo", false),
            spec(family, "xorriso", "xorriso", "xorriso", "打包 Windows 工具光盘 ISO", Some("xorriso"), "repo", false),
            spec(family, "dmidecode", "dmidecode", "dmidecode", "SMBIOS 读取", Some("dmidecode"), "repo", false),
            spec(family, "psmisc", "psmisc", "psmisc (fuser)", "进程与设备占用扫描", Some("fuser"), "repo", false),
        ],
        "debian" => vec![
            spec(family, "qemu", "qemu-system-x86", "QEMU x86", "KVM/QEMU 虚拟化核心", Some("qemu-system-x86_64"), "repo", false),
            spec(family, "libvirt", "libvirt-daemon-system", "Libvirt Daemon", "虚拟机与直通管理服务", Some("virsh"), "repo", false),
            spec(family, "libvirt-clients", "libvirt-clients", "Libvirt CLI", "virsh 命令行工具", Some("virsh"), "repo", false),
            spec(family, "ovmf", "ovmf", "OVMF UEFI", "UEFI 虚拟固件", None, "repo", false),
            spec(family, "swtpm", "swtpm", "SWTPM 2.0", "TPM 2.0 模拟器", Some("swtpm"), "repo", false),
            spec(family, "dnsmasq", "dnsmasq-base", "dnsmasq", "虚拟网络 DHCP/NAT", Some("dnsmasq"), "repo", false),
            spec(family, "virtiofsd", "virtiofsd", "virtiofsd", "Virtio-FS 共享目录后端", None, "repo", false),
            spec(family, "acpica", "acpica-tools", "ACPICA (iasl)", "ACPI SSDT 反编译与编译", Some("iasl"), "repo", false),
            spec(family, "xorriso", "xorriso", "xorriso", "打包 Windows 工具光盘 ISO", Some("xorriso"), "repo", false),
            spec(family, "psmisc", "psmisc", "psmisc (fuser)", "进程与设备占用扫描", Some("fuser"), "repo", false),
        ],
        "opensuse" => vec![
            spec(family, "qemu", "qemu-x86", "QEMU x86", "KVM/QEMU 虚拟化核心", Some("qemu-system-x86_64"), "repo", false),
            spec(family, "libvirt", "libvirt", "Libvirt", "虚拟机管理服务", Some("virsh"), "repo", false),
            spec(family, "ovmf", "qemu-ovmf-x86_64", "OVMF UEFI", "UEFI 虚拟固件", None, "repo", false),
            spec(family, "swtpm", "swtpm", "SWTPM 2.0", "TPM 2.0 模拟器", Some("swtpm"), "repo", false),
            spec(family, "dnsmasq", "dnsmasq", "dnsmasq", "虚拟网络 DHCP/NAT", Some("dnsmasq"), "repo", false),
            spec(family, "virtiofsd", "virtiofsd", "virtiofsd", "Virtio-FS 共享目录后端", None, "repo", false),
            spec(family, "acpica", "acpica", "ACPICA (iasl)", "ACPI SSDT 反编译与编译", Some("iasl"), "repo", false),
            spec(family, "xorriso", "xorriso", "xorriso", "打包 Windows 工具光盘 ISO", Some("xorriso"), "repo", false),
            spec(family, "psmisc", "psmisc", "psmisc (fuser)", "进程与设备占用扫描", Some("fuser"), "repo", false),
        ],
        _ => vec![],
    }
}

fn build_optional_packages(family: &str) -> Vec<PackageSpec> {
    let lg_installed = cmd_exists("looking-glass-client")
        || Path::new("/usr/local/bin/looking-glass-client").exists();
    let kvmfr_installed = Path::new("/dev/kvmfr0").exists()
        || Command::new("modinfo")
            .arg("kvmfr")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);

    match family {
        "arch" => vec![
            PackageSpec {
                id: "looking-glass".to_string(),
                pkg_name: "looking-glass".to_string(),
                label: "Looking Glass Client".to_string(),
                purpose: "低延迟零拷贝 240Hz 共享内存画面客户端（AUR 或源码编译）".to_string(),
                installed: lg_installed,
                source: "aur".to_string(),
                optional: false,
            },
            PackageSpec {
                id: "kvmfr".to_string(),
                pkg_name: "looking-glass-module-dkms".to_string(),
                label: "KVMFR 内核模块 (DKMS)".to_string(),
                purpose: "提供 /dev/kvmfr0 DMA-BUF 零拷贝帧缓冲设备".to_string(),
                installed: kvmfr_installed,
                source: "aur".to_string(),
                optional: false,
            },
            spec(family, "virt-manager", "virt-manager", "virt-manager", "可选图形化虚拟机管理器（装完 Looking Glass 后建议关闭避免抢 SPICE）", Some("virt-manager"), "repo", true),
            spec(family, "dae", "dae", "dae 透明代理", "可选 eBPF 透明分流，支持启动 VM 时自动动态绑定 virbr0", Some("dae"), "aur", true),
        ],
        _ => vec![
            PackageSpec {
                id: "looking-glass".to_string(),
                pkg_name: "looking-glass-client".to_string(),
                label: "Looking Glass Client".to_string(),
                purpose: "低延迟零拷贝共享内存画面客户端（参考官网源码编译或 COPR/PPA）".to_string(),
                installed: lg_installed,
                source: "manual".to_string(),
                optional: false,
            },
            PackageSpec {
                id: "kvmfr".to_string(),
                pkg_name: "kvmfr-dkms".to_string(),
                label: "KVMFR 内核模块".to_string(),
                purpose: "提供 /dev/kvmfr0 DMA-BUF 零拷贝帧缓冲设备".to_string(),
                installed: kvmfr_installed,
                source: "manual".to_string(),
                optional: false,
            },
            spec(family, "virt-manager", "virt-manager", "virt-manager", "可选图形化虚拟机管理器", Some("virt-manager"), "repo", true),
        ],
    }
}

pub fn build_install_command(family: &str, packages: &[String]) -> Result<String, String> {
    if packages.is_empty() {
        return Err("没有需要安装的软件包".to_string());
    }
    for p in packages {
        if !p
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'))
        {
            return Err(format!("非法软件包名称: {}", p));
        }
    }
    let joined = packages.join(" ");
    match family {
        "arch" => Ok(format!("pacman -S --needed --noconfirm {}", joined)),
        "fedora" => Ok(format!("dnf install -y {}", joined)),
        "debian" => Ok(format!("apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y {}", joined)),
        "opensuse" => Ok(format!("zypper --non-interactive install {}", joined)),
        _ => Err("当前发行版暂不支持自动包管理命令，请手动安装对应依赖".to_string()),
    }
}
