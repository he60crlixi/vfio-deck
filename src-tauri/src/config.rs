use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Complete user-tunable VFIO Deck configuration.
/// Persisted to `~/.config/vfio-deck/config.json` and mirrored to `/etc/vfio-deck/config.env`
/// when host scripts are deployed.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct VfioDeckConfig {
    /// Selected Linux distro family id ("arch", "fedora", "debian", "opensuse", "auto")
    pub distro_override: String,
    /// Libvirt VM domain name
    pub vm_name: String,
    /// Dedicated GPU PCI address (e.g. "0000:02:00.0")
    pub gpu_pci: String,
    /// Companion GPU Audio PCI address (e.g. "0000:02:00.1", empty if none)
    pub aud_pci: String,
    /// Integrated GPU PCI address (e.g. "0000:00:02.0", empty on single-GPU desktops)
    pub igpu_pci: String,
    /// GPU vendor ("nvidia", "amd", "intel")
    pub gpu_vendor: String,
    /// Host Linux user owning the graphical session & VMShare
    pub host_user: String,
    /// Path to eBPF GPU helper (G-Helper gpu-helper)
    pub gpu_helper_bin: String,
    /// Enable eBPF dGPU shielding during hot-swap and optionally at boot
    pub enable_ebpf_shield: bool,

    // --- Memory & Hugepages ---
    /// VM RAM size in GiB (e.g., 16)
    pub vm_memory_gib: u32,
    /// Enable dynamic 2MB hugepages allocation on VM start
    pub enable_hugepages: bool,

    // --- CPU Topology & Thermal Tuning ---
    /// Number of vCPUs allocated to VM (usually P-Core count)
    pub vm_vcpus: u32,
    /// Host CPU list pinned to VM vCPUs (e.g. "0-7")
    pub vm_cpu_range: String,
    /// Host CPU list reserved for Linux slices during VM execution (e.g. "8-23")
    pub host_cpu_range: String,
    /// Emulator pin CPU range (e.g. "8-11")
    pub emulator_cpu_range: String,
    /// IOThread 1 pin range (e.g. "12-13")
    pub iothread1_cpu_range: String,
    /// IOThread 2 pin range (e.g. "14-15")
    pub iothread2_cpu_range: String,
    /// Enable dynamic systemd AllowedCPUs host isolation while VM runs
    pub enable_cpu_isolation: bool,
    /// Optional thermal P-Core frequency cap in MHz while VM runs (0 = no cap, e.g. 4600)
    pub pcore_freq_cap_mhz: u32,
    /// Max physical address bits limit for IOMMU DMAR (0 = omit, 39 recommended for Intel Arrow Lake/modern)
    pub max_phys_addr_bits: u32,

    // --- Storage & Sharing ---
    /// VM primary system qcow2 image path
    pub vm_disk_path: String,
    /// System qcow2 disk size in GiB when creating a new image
    pub vm_disk_size_gib: u32,
    /// Optional Windows installer ISO path (used in Install Mode)
    pub windows_iso_path: String,
    /// Optional VirtIO driver ISO path
    pub virtio_iso_path: String,
    /// Enable dedicated game disk passthrough
    pub enable_game_disk: bool,
    /// Block device path (/dev/disk/by-id/...) for dedicated game disk
    pub game_disk_by_id: String,
    /// Host mount point for the shared game disk (e.g. "/mnt/data")
    pub data_mount_point: String,
    /// Host Virtio-FS shared directory (e.g. "~/VMShare")
    pub share_dir: String,
    /// Enable Virtio-FS shared folder in XML
    pub enable_virtiofs: bool,

    // --- Looking Glass & KVMFR ---
    /// KVMFR static shared memory size in MiB (32 / 64 / 128 / 256)
    pub kvmfr_size_mb: u32,
    /// Display target resolution width
    pub display_width: u32,
    /// Display target resolution height
    pub display_height: u32,
    /// Display target refresh rate (Hz)
    pub display_refresh_hz: u32,
    /// Enable Wayland fractional scaling 1:1 physical pixels (fractionScale=yes)
    pub lg_fraction_scale: bool,
    /// Enable EGL double buffering + disable jitRender for smooth high-Hz pacing
    pub lg_double_buffer: bool,
    /// Looking Glass escape key (e.g. "KEY_F12", "KEY_SCROLLLOCK")
    pub lg_escape_key: String,
    /// Looking Glass fullscreen on launch
    pub lg_fullscreen: bool,
    /// Looking Glass show FPS overlay
    pub lg_show_fps: bool,
    /// Looking Glass client binary path
    pub lg_client_bin: String,

    // --- ACPI Power Unlock ---
    /// ACPI SSDT mode: "nvpcf" (ADP1+BAT0+NVDA0820), "battery_only" (ADP1+BAT0), or "none"
    pub acpi_mode: String,
    /// Output compiled SSDT path
    pub acpi_ssdt_path: String,
    /// NVPCF AC Base TGP boost in 1/8 W units (e.g. 400 = +50W over 65W base = 115W)
    pub nvpcf_acbt_eighth_w: u32,
    /// NVPCF Dynamic Boost max in 1/8 W units (e.g. 200 = +25W -> 140W total)
    pub nvpcf_amat_eighth_w: u32,
    /// Enable AC Dynamic Boost (true -> DBAC=0, false -> DBAC=1 constant base TGP)
    pub nvpcf_dynamic_boost: bool,

    // --- Network & Misc ---
    /// Enable optional dae transparent proxy dynamic virbr0 attachment
    pub enable_dae_integration: bool,
    /// VM XML mode: "production" (no QXL, pure GPU+LG) or "install" (QXL+SPICE for Windows setup)
    pub vm_xml_mode: String,
    /// Enable PipeWire host audio bridge
    pub enable_pipewire_audio: bool,
    /// Enable SMBIOS host passthrough
    pub enable_smbios_host: bool,
    /// Custom Hyper-V vendor ID (12 chars)
    pub hyperv_vendor_id: String,
    /// OVMF CODE firmware path (auto-filled per distro if empty)
    pub ovmf_code_path: String,
    /// OVMF VARS template path (auto-filled per distro if empty)
    pub ovmf_vars_template: String,
}

impl Default for VfioDeckConfig {
    fn default() -> Self {
        let user = detect_current_user();
        let home = std::env::var("HOME").unwrap_or_else(|_| format!("/home/{}", user));
        Self {
            distro_override: "auto".to_string(),
            vm_name: "win11-vfio".to_string(),
            gpu_pci: "0000:02:00.0".to_string(),
            aud_pci: "0000:02:00.1".to_string(),
            igpu_pci: "0000:00:02.0".to_string(),
            gpu_vendor: "nvidia".to_string(),
            host_user: user,
            gpu_helper_bin: "/usr/local/lib/ghelper/gpu-helper".to_string(),
            enable_ebpf_shield: true,

            vm_memory_gib: 16,
            enable_hugepages: true,

            vm_vcpus: 8,
            vm_cpu_range: "0-7".to_string(),
            host_cpu_range: "8-23".to_string(),
            emulator_cpu_range: "8-11".to_string(),
            iothread1_cpu_range: "12-13".to_string(),
            iothread2_cpu_range: "14-15".to_string(),
            enable_cpu_isolation: true,
            pcore_freq_cap_mhz: 4600,
            max_phys_addr_bits: 39,

            vm_disk_path: "/var/lib/libvirt/images/win11-vfio.qcow2".to_string(),
            vm_disk_size_gib: 64,
            windows_iso_path: String::new(),
            virtio_iso_path: "/var/lib/libvirt/images/virtio-win.iso".to_string(),
            enable_game_disk: false,
            game_disk_by_id: String::new(),
            data_mount_point: "/mnt/data".to_string(),
            share_dir: format!("{}/VMShare", home),
            enable_virtiofs: true,

            kvmfr_size_mb: 128,
            display_width: 2560,
            display_height: 1600,
            display_refresh_hz: 240,
            lg_fraction_scale: true,
            lg_double_buffer: true,
            lg_escape_key: "KEY_F12".to_string(),
            lg_fullscreen: true,
            lg_show_fps: true,
            lg_client_bin: detect_lg_client_bin(),

            acpi_mode: "nvpcf".to_string(),
            acpi_ssdt_path: "/var/lib/libvirt/images/SSDT1.dat".to_string(),
            nvpcf_acbt_eighth_w: 400, // +50W
            nvpcf_amat_eighth_w: 200, // +25W
            nvpcf_dynamic_boost: true,

            enable_dae_integration: false,
            vm_xml_mode: "production".to_string(),
            enable_pipewire_audio: true,
            enable_smbios_host: true,
            hyperv_vendor_id: "1234567890ab".to_string(),
            ovmf_code_path: "/usr/share/edk2/x64/OVMF_CODE.4m.fd".to_string(),
            ovmf_vars_template: "/usr/share/edk2/x64/OVMF_VARS.4m.fd".to_string(),
        }
    }
}

pub fn detect_current_user() -> String {
    std::env::var("SUDO_USER")
        .ok()
        .filter(|u| !u.is_empty() && u != "root")
        .or_else(|| std::env::var("USER").ok().filter(|u| !u.is_empty()))
        .unwrap_or_else(|| "user".to_string())
}

pub fn detect_lg_client_bin() -> String {
    for p in [
        "/usr/bin/looking-glass-client",
        "/usr/local/bin/looking-glass-client",
    ] {
        if std::path::Path::new(p).exists() {
            return p.to_string();
        }
    }
    "/usr/bin/looking-glass-client".to_string()
}

pub fn config_dir() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            PathBuf::from(home).join(".config")
        });
    base.join("vfio-deck")
}

pub fn config_file_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            PathBuf::from(home).join(".local/share")
        });
    base.join("vfio-deck")
}

pub fn cache_dir() -> PathBuf {
    let base = std::env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            PathBuf::from(home).join(".cache")
        });
    base.join("vfio-deck")
}

pub fn load_config() -> VfioDeckConfig {
    let path = config_file_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<VfioDeckConfig>(&raw) {
            return cfg;
        }
    }
    // Check if an existing /etc/vfio-deck/config.env or legacy /usr/local/bin/vfio-vm exists
    let mut cfg = VfioDeckConfig::default();
    if let Ok(legacy) = fs::read_to_string("/usr/local/bin/vfio-vm") {
        for line in legacy.lines().take(30) {
            let trimmed = line.trim();
            if let Some(v) = extract_shell_var(trimmed, "VM_NAME") {
                cfg.vm_name = v;
            } else if let Some(v) = extract_shell_var(trimmed, "GPU_PCI") {
                cfg.gpu_pci = v;
            } else if let Some(v) = extract_shell_var(trimmed, "AUD_PCI") {
                cfg.aud_pci = v;
            } else if let Some(v) = extract_shell_var(trimmed, "DATA_MNT") {
                cfg.data_mount_point = v;
                cfg.enable_game_disk = true;
            } else if let Some(v) = extract_shell_var(trimmed, "HUGEPAGES_2M") {
                if let Ok(pages) = v.parse::<u32>() {
                    cfg.vm_memory_gib = (pages * 2) / 1024;
                }
            }
        }
    }
    cfg
}

fn extract_shell_var(line: &str, name: &str) -> Option<String> {
    let prefix = format!("{}=", name);
    let rest = line.strip_prefix(&prefix)?;
    let before_comment = rest.split('#').next()?.trim();
    let unquoted = before_comment.trim_matches('"').trim_matches('\'');
    if unquoted.is_empty() {
        None
    } else {
        Some(unquoted.to_string())
    }
}

pub fn save_config(cfg: &VfioDeckConfig) -> Result<(), String> {
    validate_config(cfg)?;
    let dir = config_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建配置目录: {}", e))?;
    let json =
        serde_json::to_string_pretty(cfg).map_err(|e| format!("序列化配置失败: {}", e))?;
    fs::write(config_file_path(), json).map_err(|e| format!("写入配置文件失败: {}", e))
}

pub fn validate_config(cfg: &VfioDeckConfig) -> Result<(), String> {
    if cfg.vm_name.trim().is_empty()
        || !cfg
            .vm_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err("虚拟机名称仅允许字母、数字、-、_ 和 .".to_string());
    }
    if cfg.vm_memory_gib < 2 || cfg.vm_memory_gib > 512 {
        return Err("虚拟机内存必须在 2 GiB 到 512 GiB 之间".to_string());
    }
    if cfg.vm_vcpus < 1 || cfg.vm_vcpus > 256 {
        return Err("虚拟机 vCPU 数量必须在 1 到 256 之间".to_string());
    }
    if !matches!(cfg.kvmfr_size_mb, 16 | 32 | 64 | 128 | 256 | 512) {
        return Err("KVMFR 共享内存大小必须是 16 / 32 / 64 / 128 / 256 / 512 MiB".to_string());
    }
    if cfg.enable_game_disk {
        let mnt = cfg.data_mount_point.trim();
        if matches!(mnt, "/" | "/boot" | "/boot/efi" | "/efi" | "/home" | "/usr") {
            return Err(format!("安全拦截：禁止将系统关键挂载点 {} 用作游戏直通盘！", mnt));
        }
    }
    Ok(())
}

impl VfioDeckConfig {
    pub fn hugepages_2m_count(&self) -> u64 {
        (self.vm_memory_gib as u64) * 512
    }

    pub fn render_env_file(&self) -> String {
        let freq_khz = self.pcore_freq_cap_mhz as u64 * 1000;
        format!(
            r#"# Generated by VFIO Deck — Do not edit manually unless you know what you are doing
VM_NAME="{vm_name}"
GPU_PCI="{gpu_pci}"
AUD_PCI="{aud_pci}"
IGPU_PCI="{igpu_pci}"
GPU_VENDOR="{gpu_vendor}"
HOST_USER="{host_user}"
GPU_HELPER="{gpu_helper}"
ENABLE_EBPF_SHIELD="{enable_ebpf}"
ENABLE_HUGEPAGES="{enable_hp}"
HUGEPAGES_2M="{hp_count}"
ENABLE_CPU_ISOLATION="{enable_iso}"
VM_CPU_RANGE="{vm_cpus}"
HOST_CPU_RANGE="{host_cpus}"
PCORE_FREQ_CAP_KHZ="{freq_khz}"
ENABLE_GAME_DISK="{enable_disk}"
DATA_MNT="{data_mnt}"
LG_CLIENT_BIN="{lg_bin}"
ENABLE_DAE="{enable_dae}"
"#,
            vm_name = self.vm_name,
            gpu_pci = self.gpu_pci,
            aud_pci = self.aud_pci,
            igpu_pci = self.igpu_pci,
            gpu_vendor = self.gpu_vendor,
            host_user = self.host_user,
            gpu_helper = self.gpu_helper_bin,
            enable_ebpf = if self.enable_ebpf_shield { "1" } else { "0" },
            enable_hp = if self.enable_hugepages { "1" } else { "0" },
            hp_count = self.hugepages_2m_count(),
            enable_iso = if self.enable_cpu_isolation { "1" } else { "0" },
            vm_cpus = self.vm_cpu_range,
            host_cpus = self.host_cpu_range,
            freq_khz = freq_khz,
            enable_disk = if self.enable_game_disk { "1" } else { "0" },
            data_mnt = self.data_mount_point,
            lg_bin = self.lg_client_bin,
            enable_dae = if self.enable_dae_integration { "1" } else { "0" },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_blocks_root_mount() {
        let mut cfg = VfioDeckConfig::default();
        cfg.enable_game_disk = true;
        cfg.data_mount_point = "/boot".to_string();
        assert!(validate_config(&cfg).is_err());

        cfg.data_mount_point = "/mnt/data".to_string();
        assert!(validate_config(&cfg).is_ok());
    }

    #[test]
    fn test_hugepages_math() {
        let mut cfg = VfioDeckConfig::default();
        cfg.vm_memory_gib = 16;
        assert_eq!(cfg.hugepages_2m_count(), 8192);
    }
}
