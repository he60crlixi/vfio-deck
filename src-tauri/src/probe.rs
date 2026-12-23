use crate::config::{detect_current_user, detect_lg_client_bin, VfioDeckConfig};
use crate::distro::{detect_distro, DistroInfo};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::process::Command;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GpuDevice {
    pub pci: String,
    pub vendor_id: String,
    pub device_id: String,
    pub vendor: String, // "nvidia" | "amd" | "intel" | "other"
    pub name: String,
    pub class_code: String,
    pub driver: String,
    pub power_state: String,
    pub iommu_group: Option<u32>,
    pub iommu_group_members: Vec<String>,
    pub iommu_isolated: bool,
    pub audio_pci: Option<String>,
    pub audio_driver: Option<String>,
    pub role: String, // "igpu" | "dgpu"
    pub drm_card: Option<String>,
    pub connected_displays: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CpuTopology {
    pub model_name: String,
    pub vendor: String, // "intel" | "amd" | "other"
    pub total_logical: u32,
    pub physical_cores: u32,
    pub has_smt: bool,
    pub is_hybrid: bool,
    pub p_cores: Vec<u32>,
    pub e_cores: Vec<u32>,
    pub p_core_max_mhz: u32,
    pub e_core_max_mhz: u32,
    pub physical_address_bits: u32,
    pub virtualization_supported: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DisplayProbe {
    pub desktop_env: String,
    pub session_type: String, // "wayland" | "x11" | "tty"
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub scale_factor: f64,
    pub fractional_scaling: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DiskDevice {
    pub name: String,
    pub path: String,
    pub by_id: Option<String>,
    pub model: String,
    pub size_gb: f64,
    pub tran: String,
    pub mount_points: Vec<String>,
    pub fstypes: Vec<String>,
    pub blocked_reason: Option<String>, // Some(...) if contains /, /boot, /efi, /home
    pub safe_for_passthrough: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticItem {
    pub id: String,
    pub title: String,
    pub status: String, // "ok" | "warn" | "error" | "info"
    pub summary: String,
    pub detail: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RecommendationNote {
    pub field: String,
    pub label: String,
    pub value: String,
    pub reason: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HardwareProfile {
    pub scanned_at: String,
    pub distro: DistroInfo,
    pub chassis_is_laptop: bool,
    pub product_name: String,
    pub kernel_release: String,
    pub kernel_cmdline: String,
    pub iommu_cmdline_ok: bool,
    pub iommu_groups_count: usize,
    pub mux_mode: String, // "hybrid" | "ultimate" | "desktop" | "eco_disabled" | "unknown"
    pub asus_dgpu_disabled: bool,
    pub ghelper_persistent_mode: Option<String>,
    pub ghelper_installed: bool,
    pub kvmfr_module_loaded: bool,
    pub kvmfr_device_exists: bool,
    pub dae_installed: bool,
    pub dae_active: bool,
    pub acpi_nvpcf_detected: Option<bool>, // None if unreadable without root
    pub acpi_ssdt_count: usize,
    pub total_memory_gib: u32,
    pub cpu: CpuTopology,
    pub gpus: Vec<GpuDevice>,
    pub display: DisplayProbe,
    pub disks: Vec<DiskDevice>,
    pub diagnostics: Vec<DiagnosticItem>,
    pub recommended_config: VfioDeckConfig,
    pub recommendations: Vec<RecommendationNote>,
}

fn read_trimmed(path: &str) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn read_pci_driver(pci: &str) -> String {
    let path = format!("/sys/bus/pci/devices/{}/driver", pci);
    fs::read_link(path)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_else(|| "none".to_string())
}

fn lspci_names() -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Ok(out) = Command::new("lspci").args(["-Dmm"]).output() {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            // Format: 0000:00:02.0 "Class" "Vendor" "Device" ...
            let mut parts = line.splitn(2, ' ');
            if let (Some(pci), Some(rest)) = (parts.next(), parts.next()) {
                let quoted: Vec<&str> = rest.split('"').collect();
                if quoted.len() >= 6 {
                    let vendor = quoted[3];
                    let device = quoted[5];
                    map.insert(pci.trim().to_string(), format!("{} {}", vendor, device));
                }
            }
        }
    }
    map
}

fn read_iommu_groups() -> (usize, HashMap<String, u32>, HashMap<u32, Vec<String>>) {
    let mut dev_to_group = HashMap::new();
    let mut group_to_devs: HashMap<u32, Vec<String>> = HashMap::new();
    let root = Path::new("/sys/kernel/iommu_groups");
    let mut count = 0usize;
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            if let Ok(gid) = entry.file_name().to_string_lossy().parse::<u32>() {
                count += 1;
                let dev_dir = entry.path().join("devices");
                let mut devs = Vec::new();
                if let Ok(d_entries) = fs::read_dir(&dev_dir) {
                    for de in d_entries.flatten() {
                        let name = de.file_name().to_string_lossy().to_string();
                        dev_to_group.insert(name.clone(), gid);
                        devs.push(name);
                    }
                }
                devs.sort();
                group_to_devs.insert(gid, devs);
            }
        }
    }
    (count, dev_to_group, group_to_devs)
}

fn scan_gpus(
    dev_to_group: &HashMap<String, u32>,
    group_to_devs: &HashMap<u32, Vec<String>>,
) -> Vec<GpuDevice> {
    let names = lspci_names();
    let mut gpus = Vec::new();
    let pci_root = Path::new("/sys/bus/pci/devices");

    // Map PCI address -> DRM card name (e.g. card0, card1)
    let mut pci_to_drm: HashMap<String, String> = HashMap::new();
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for e in entries.flatten() {
            let fname = e.file_name().to_string_lossy().to_string();
            if fname.starts_with("card") && !fname.contains('-') {
                let dev_link = e.path().join("device");
                if let Ok(real) = fs::canonicalize(dev_link) {
                    if let Some(pci) = real.file_name().and_then(|n| n.to_str()) {
                        pci_to_drm.insert(pci.to_string(), fname);
                    }
                }
            }
        }
    }

    if let Ok(entries) = fs::read_dir(pci_root) {
        for entry in entries.flatten() {
            let pci = entry.file_name().to_string_lossy().to_string();
            let class_hex =
                read_trimmed(&format!("/sys/bus/pci/devices/{}/class", pci)).unwrap_or_default();
            // Display controllers: 0x0300xx (VGA), 0x0302xx (3D), 0x0380xx (Display)
            if !(class_hex.starts_with("0x0300")
                || class_hex.starts_with("0x0302")
                || class_hex.starts_with("0x0380"))
            {
                continue;
            }
            let vendor_id =
                read_trimmed(&format!("/sys/bus/pci/devices/{}/vendor", pci)).unwrap_or_default();
            let device_id =
                read_trimmed(&format!("/sys/bus/pci/devices/{}/device", pci)).unwrap_or_default();
            let vendor = match vendor_id.as_str() {
                "0x10de" => "nvidia",
                "0x1002" => "amd",
                "0x8086" => "intel",
                _ => "other",
            }
            .to_string();

            let driver = read_pci_driver(&pci);
            let power_state = read_trimmed(&format!("/sys/bus/pci/devices/{}/power_state", pci))
                .unwrap_or_else(|| "unknown".to_string());
            let name = names
                .get(&pci)
                .cloned()
                .unwrap_or_else(|| format!("GPU {} [{}:{}]", pci, vendor_id, device_id));

            // Find companion audio function on same domain:bus:slot (e.g. .1)
            let prefix = pci.rsplit_once('.').map(|(p, _)| p).unwrap_or(&pci);
            let cand_audio = format!("{}.1", prefix);
            let (audio_pci, audio_driver) = if Path::new(&format!("/sys/bus/pci/devices/{}", cand_audio)).exists() {
                let a_cls = read_trimmed(&format!("/sys/bus/pci/devices/{}/class", cand_audio))
                    .unwrap_or_default();
                if a_cls.starts_with("0x0403") {
                    (Some(cand_audio.clone()), Some(read_pci_driver(&cand_audio)))
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };

            let iommu_group = dev_to_group.get(&pci).copied();
            let iommu_group_members = iommu_group
                .and_then(|g| group_to_devs.get(&g).cloned())
                .unwrap_or_default();

            // Clean isolation: group only contains GPU, its audio/USB-C functions on same slot, or PCIe bridge (0x0604)
            let iommu_isolated = !iommu_group_members.is_empty()
                && iommu_group_members.iter().all(|m| {
                    if m.starts_with(prefix) {
                        return true;
                    }
                    let cls = read_trimmed(&format!("/sys/bus/pci/devices/{}/class", m))
                        .unwrap_or_default();
                    cls.starts_with("0x0604")
                });

            let drm_card = pci_to_drm.get(&pci).cloned();
            let mut connected_displays = Vec::new();
            if let Some(card) = &drm_card {
                if let Ok(drm_entries) = fs::read_dir("/sys/class/drm") {
                    for de in drm_entries.flatten() {
                        let dname = de.file_name().to_string_lossy().to_string();
                        if dname.starts_with(&format!("{}-", card)) {
                            if let Some(st) =
                                read_trimmed(&format!("/sys/class/drm/{}/status", dname))
                            {
                                if st == "connected" {
                                    connected_displays.push(
                                        dname
                                            .strip_prefix(&format!("{}-", card))
                                            .unwrap_or(&dname)
                                            .to_string(),
                                    );
                                }
                            }
                        }
                    }
                }
            }

            // Heuristic for iGPU vs dGPU: bus 00:02.0 or Intel/AMD integrated vs discrete PCIe bus
            let role = if pci.starts_with("0000:00:") || (vendor == "intel" && !name.contains("Arc"))
            {
                "igpu".to_string()
            } else {
                "dgpu".to_string()
            };

            gpus.push(GpuDevice {
                pci,
                vendor_id,
                device_id,
                vendor,
                name,
                class_code: class_hex,
                driver,
                power_state,
                iommu_group,
                iommu_group_members,
                iommu_isolated,
                audio_pci,
                audio_driver,
                role,
                drm_card,
                connected_displays,
            });
        }
    }

    gpus.sort_by(|a, b| a.pci.cmp(&b.pci));
    gpus
}

fn scan_cpu() -> CpuTopology {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let mut model_name = String::from("Unknown CPU");
    let mut vendor = String::from("other");
    let mut physical_address_bits = 39u32;
    let mut virtualization_supported = false;

    for line in cpuinfo.lines() {
        if model_name == "Unknown CPU" && line.starts_with("model name") {
            if let Some((_, v)) = line.split_once(':') {
                model_name = v.trim().to_string();
            }
        } else if vendor == "other" && line.starts_with("vendor_id") {
            if line.contains("GenuineIntel") {
                vendor = "intel".to_string();
            } else if line.contains("AuthenticAMD") {
                vendor = "amd".to_string();
            }
        } else if line.starts_with("flags") {
            if line.contains(" vmx ") || line.contains(" svm ") {
                virtualization_supported = true;
            }
        } else if line.starts_with("address sizes") {
            // e.g. "address sizes : 46 bits physical, 48 bits virtual"
            if let Some((_, v)) = line.split_once(':') {
                if let Some(num) = v.trim().split_whitespace().next() {
                    if let Ok(bits) = num.parse::<u32>() {
                        physical_address_bits = bits;
                    }
                }
            }
        }
    }

    let mut cpu_ids = Vec::new();
    let mut freqs: BTreeMap<u32, u32> = BTreeMap::new();
    let mut core_pairs = std::collections::BTreeSet::new();

    if let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(num_str) = name.strip_prefix("cpu") {
                if let Ok(id) = num_str.parse::<u32>() {
                    cpu_ids.push(id);
                    let max_freq_khz = read_trimmed(&format!(
                        "/sys/devices/system/cpu/cpu{}/cpufreq/cpuinfo_max_freq",
                        id
                    ))
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(0);
                    freqs.insert(id, max_freq_khz / 1000);

                    let pkg = read_trimmed(&format!(
                        "/sys/devices/system/cpu/cpu{}/topology/physical_package_id",
                        id
                    ))
                    .unwrap_or_else(|| "0".to_string());
                    let core = read_trimmed(&format!(
                        "/sys/devices/system/cpu/cpu{}/topology/core_id",
                        id
                    ))
                    .unwrap_or_else(|| id.to_string());
                    core_pairs.insert((pkg, core));
                }
            }
        }
    }
    cpu_ids.sort();
    let total_logical = cpu_ids.len() as u32;
    let physical_cores = if core_pairs.is_empty() {
        total_logical
    } else {
        core_pairs.len() as u32
    };
    let has_smt = total_logical > physical_cores;

    // Detect hybrid P-core / E-core via Intel cpu_core/cpu_atom sysfs or max frequency split
    let mut p_cores = Vec::new();
    let mut e_cores = Vec::new();

    if let Some(atom_cpus) = read_trimmed("/sys/devices/cpu_atom/cpus") {
        let atom_set = expand_cpu_list(&atom_cpus);
        for &c in &cpu_ids {
            if atom_set.contains(&c) {
                e_cores.push(c);
            } else {
                p_cores.push(c);
            }
        }
    } else {
        let max_mhz = freqs.values().copied().max().unwrap_or(0);
        let min_mhz = freqs.values().copied().filter(|&v| v > 0).min().unwrap_or(0);
        if max_mhz > 0 && min_mhz > 0 && (max_mhz - min_mhz) >= 400 {
            let threshold = (max_mhz + min_mhz) / 2;
            for &c in &cpu_ids {
                if freqs.get(&c).copied().unwrap_or(max_mhz) >= threshold {
                    p_cores.push(c);
                } else {
                    e_cores.push(c);
                }
            }
        } else {
            p_cores = cpu_ids.clone();
        }
    }

    let is_hybrid = !e_cores.is_empty() && !p_cores.is_empty();
    let p_core_max_mhz = p_cores
        .iter()
        .filter_map(|c| freqs.get(c).copied())
        .max()
        .unwrap_or(0);
    let e_core_max_mhz = e_cores
        .iter()
        .filter_map(|c| freqs.get(c).copied())
        .max()
        .unwrap_or(0);

    CpuTopology {
        model_name,
        vendor,
        total_logical,
        physical_cores,
        has_smt,
        is_hybrid,
        p_cores,
        e_cores,
        p_core_max_mhz,
        e_core_max_mhz,
        physical_address_bits,
        virtualization_supported,
    }
}

pub fn expand_cpu_list(spec: &str) -> Vec<u32> {
    let mut res = Vec::new();
    for part in spec.split(',') {
        let p = part.trim();
        if let Some((a, b)) = p.split_once('-') {
            if let (Ok(start), Ok(end)) = (a.trim().parse::<u32>(), b.trim().parse::<u32>()) {
                for i in start..=end {
                    res.push(i);
                }
            }
        } else if let Ok(v) = p.parse::<u32>() {
            res.push(v);
        }
    }
    res
}

pub fn compress_cpu_list(cpus: &[u32]) -> String {
    if cpus.is_empty() {
        return String::new();
    }
    let mut sorted = cpus.to_vec();
    sorted.sort();
    sorted.dedup();
    let mut ranges = Vec::new();
    let mut start = sorted[0];
    let mut prev = sorted[0];
    for &c in sorted.iter().skip(1) {
        if c == prev + 1 {
            prev = c;
        } else {
            if start == prev {
                ranges.push(format!("{}", start));
            } else {
                ranges.push(format!("{}-{}", start, prev));
            }
            start = c;
            prev = c;
        }
    }
    if start == prev {
        ranges.push(format!("{}", start));
    } else {
        ranges.push(format!("{}-{}", start, prev));
    }
    ranges.join(",")
}

fn scan_total_memory_gib() -> u32 {
    if let Ok(meminfo) = fs::read_to_string("/proc/meminfo") {
        for line in meminfo.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                if let Some(kb_str) = rest.trim().split_whitespace().next() {
                    if let Ok(kb) = kb_str.parse::<u64>() {
                        return ((kb as f64 / 1024.0 / 1024.0).round() as u32).max(1);
                    }
                }
            }
        }
    }
    16
}

fn scan_display() -> DisplayProbe {
    let desktop_env = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "Linux".to_string());
    let session_type = std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| {
        if std::env::var("WAYLAND_DISPLAY").is_ok() {
            "wayland".to_string()
        } else if std::env::var("DISPLAY").is_ok() {
            "x11".to_string()
        } else {
            "tty".to_string()
        }
    });

    let mut width = 1920u32;
    let mut height = 1080u32;
    let mut refresh_hz = 60u32;
    let mut scale_factor = 1.0f64;

    // Try KDE kscreen-doctor first (best accuracy on KDE Wayland)
    if let Ok(out) = Command::new("kscreen-doctor").arg("-o").output() {
        if out.status.success() {
            let text = strip_ansi_simple(&String::from_utf8_lossy(&out.stdout));
            for line in text.lines() {
                let t = line.trim();
                if t.contains('*') && t.contains('x') && t.contains('@') {
                    // e.g. 1:2560x1600@240*!
                    for tok in t.split_whitespace() {
                        if tok.contains('*') && tok.contains('x') && tok.contains('@') {
                            let clean = tok
                                .split(':')
                                .last()
                                .unwrap_or(tok)
                                .trim_end_matches(|c| c == '*' || c == '!');
                            if let Some((res, hz)) = clean.split_once('@') {
                                if let Some((w, h)) = res.split_once('x') {
                                    if let (Ok(wi), Ok(hi)) = (w.parse::<u32>(), h.parse::<u32>()) {
                                        width = wi;
                                        height = hi;
                                    }
                                }
                                if let Ok(r) = hz.parse::<f64>() {
                                    refresh_hz = r.round() as u32;
                                }
                            }
                        }
                    }
                } else if t.starts_with("Scale:") {
                    if let Some(val) = t.strip_prefix("Scale:") {
                        if let Ok(s) = val.trim().parse::<f64>() {
                            scale_factor = s;
                        }
                    }
                }
            }
        }
    } else if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        // Fallback: read first connected connector modes
        for e in entries.flatten() {
            let status_path = e.path().join("status");
            if read_trimmed(&status_path.to_string_lossy()).as_deref() == Some("connected") {
                if let Ok(modes) = fs::read_to_string(e.path().join("modes")) {
                    if let Some(first) = modes.lines().next() {
                        if let Some((w, h)) = first.trim().split_once('x') {
                            if let (Ok(wi), Ok(hi)) = (w.parse::<u32>(), h.parse::<u32>()) {
                                width = wi;
                                height = hi;
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    let fractional_scaling = (scale_factor - scale_factor.round()).abs() > 0.01;

    DisplayProbe {
        desktop_env,
        session_type,
        width,
        height,
        refresh_hz,
        scale_factor,
        fractional_scaling,
    }
}

fn strip_ansi_simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            while let Some(&nc) = chars.peek() {
                chars.next();
                if ('@'..='~').contains(&nc) {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

fn map_dev_to_by_id() -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Ok(entries) = fs::read_dir("/dev/disk/by-id") {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            // Skip partition symlinks and wwn/eui duplicates where nvme-/ata- is preferred
            if name.contains("-part") {
                continue;
            }
            if let Ok(target) = fs::canonicalize(e.path()) {
                let target_s = target.to_string_lossy().to_string();
                let full = format!("/dev/disk/by-id/{}", name);
                let prefer = name.starts_with("nvme-") || name.starts_with("ata-");
                if prefer || !map.contains_key(&target_s) {
                    map.insert(target_s, full);
                }
            }
        }
    }
    map
}

fn scan_disks() -> Vec<DiskDevice> {
    let by_id_map = map_dev_to_by_id();
    let mut disks = Vec::new();
    let out = Command::new("lsblk")
        .args(["-J", "-b", "-o", "NAME,PATH,TYPE,SIZE,MODEL,TRAN,MOUNTPOINTS,FSTYPE"])
        .output();
    let Ok(out) = out else {
        return disks;
    };
    if !out.status.success() {
        return disks;
    }
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return disks;
    };
    let Some(devices) = json.get("blockdevices").and_then(|v| v.as_array()) else {
        return disks;
    };

    for dev in devices {
        if dev.get("type").and_then(|v| v.as_str()) != Some("disk") {
            continue;
        }
        let name = dev.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if name.starts_with("zram") || name.starts_with("loop") {
            continue;
        }
        let path = dev.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let size_bytes = dev.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
        let size_gb = (size_bytes as f64) / 1_000_000_000.0;
        let model = dev
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown Disk")
            .trim()
            .to_string();
        let tran = dev
            .get("tran")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();

        let mut mount_points = Vec::new();
        let mut fstypes = Vec::new();
        collect_mounts_recursive(dev, &mut mount_points, &mut fstypes);

        let mut blocked_reason = None;
        for m in &mount_points {
            if m == "/" || m == "/boot" || m == "/boot/efi" || m == "/efi" || m == "/home" || m == "/var/lib/libvirt/images" {
                blocked_reason = Some(format!("包含宿主机关键系统分区 ({})，强制禁止直通以防数据损坏", m));
                break;
            }
        }
        let safe_for_passthrough = blocked_reason.is_none();

        disks.push(DiskDevice {
            name,
            by_id: by_id_map.get(&path).cloned(),
            path,
            model,
            size_gb: (size_gb * 10.0).round() / 10.0,
            tran,
            mount_points,
            fstypes,
            blocked_reason,
            safe_for_passthrough,
        });
    }
    disks
}

fn collect_mounts_recursive(
    node: &serde_json::Value,
    mounts: &mut Vec<String>,
    fstypes: &mut Vec<String>,
) {
    if let Some(arr) = node.get("mountpoints").and_then(|v| v.as_array()) {
        for m in arr {
            if let Some(s) = m.as_str() {
                if !s.is_empty() && !mounts.contains(&s.to_string()) {
                    mounts.push(s.to_string());
                }
            }
        }
    }
    if let Some(fs) = node.get("fstype").and_then(|v| v.as_str()) {
        if !fs.is_empty() && !fstypes.contains(&fs.to_string()) {
            fstypes.push(fs.to_string());
        }
    }
    if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
        for ch in children {
            collect_mounts_recursive(ch, mounts, fstypes);
        }
    }
}

fn recommended_kvmfr_mb(width: u32, height: u32) -> u32 {
    let pixels = (width as u64) * (height as u64);
    if pixels >= 3840 * 2160 {
        256
    } else if pixels >= 2560 * 1440 {
        128
    } else {
        64
    }
}

pub fn list_defined_libvirt_vms() -> Vec<String> {
    let mut vms = Vec::new();
    if let Ok(out) = Command::new("virsh")
        .args(["-c", "qemu:///system", "list", "--all", "--name"])
        .output()
    {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let name = line.trim();
                if !name.is_empty() && !vms.contains(&name.to_string()) {
                    vms.push(name.to_string());
                }
            }
        }
    }
    if vms.is_empty() {
        if let Ok(entries) = fs::read_dir("/etc/libvirt/qemu") {
            for e in entries.flatten() {
                if let Some(fname) = e.file_name().to_str() {
                    if let Some(stem) = fname.strip_suffix(".xml") {
                        if !vms.contains(&stem.to_string()) {
                            vms.push(stem.to_string());
                        }
                    }
                }
            }
        }
    }
    vms.sort();
    vms
}

/// Full hardware scan + smart recommended configuration generator.
pub fn run_hardware_probe(distro_override: Option<&str>) -> HardwareProfile {
    let distro = detect_distro(distro_override);
    let chassis_type = read_trimmed("/sys/class/dmi/id/chassis_type")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(3);
    // DMI chassis types for laptops/notebooks: 8, 9, 10, 14, 31, 32
    let chassis_is_laptop = matches!(chassis_type, 8 | 9 | 10 | 14 | 31 | 32);
    let product_name = [
        read_trimmed("/sys/class/dmi/id/sys_vendor").unwrap_or_default(),
        read_trimmed("/sys/class/dmi/id/product_name").unwrap_or_default(),
    ]
    .join(" ")
    .trim()
    .to_string();

    let kernel_release = read_trimmed("/proc/sys/kernel/osrelease").unwrap_or_default();
    let kernel_cmdline = read_trimmed("/proc/cmdline").unwrap_or_default();

    let cpu = scan_cpu();
    let total_memory_gib = scan_total_memory_gib();
    let (iommu_groups_count, dev_to_group, group_to_devs) = read_iommu_groups();
    let gpus = scan_gpus(&dev_to_group, &group_to_devs);
    let display = scan_display();
    let disks = scan_disks();

    let iommu_cmdline_ok = if cpu.vendor == "intel" {
        kernel_cmdline.contains("intel_iommu=on") || iommu_groups_count > 0
    } else if cpu.vendor == "amd" {
        kernel_cmdline.contains("amd_iommu=on") || iommu_groups_count > 0
    } else {
        iommu_groups_count > 0
    };

    let asus_dgpu_disabled =
        read_trimmed("/sys/devices/platform/asus-nb-wmi/dgpu_disable").as_deref() == Some("1");
    let ghelper_persistent_mode = read_trimmed("/etc/ghelper/persistent-gpu-mode");
    let ghelper_installed = Path::new("/usr/local/lib/ghelper/gpu-helper").exists();

    let igpu = gpus.iter().find(|g| g.role == "igpu");
    let dgpu = gpus.iter().find(|g| g.role == "dgpu");

    let mux_mode = if asus_dgpu_disabled {
        "eco_disabled".to_string()
    } else if let Some(ig) = igpu {
        if !ig.connected_displays.is_empty() {
            "hybrid".to_string()
        } else if dgpu.map(|d| !d.connected_displays.is_empty()).unwrap_or(false) {
            "ultimate".to_string()
        } else {
            "hybrid".to_string()
        }
    } else if dgpu.is_some() {
        "desktop".to_string()
    } else {
        "unknown".to_string()
    };

    let kvmfr_device_exists = Path::new("/dev/kvmfr0").exists();
    let kvmfr_module_loaded = fs::read_to_string("/proc/modules")
        .map(|m| m.lines().any(|l| l.starts_with("kvmfr ")))
        .unwrap_or(false);

    let dae_installed = Path::new("/usr/bin/dae").exists() || Path::new("/etc/dae/config.dae").exists();
    let dae_active = Command::new("systemctl")
        .args(["is-active", "--quiet", "dae.service"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let mut acpi_ssdt_count = 0usize;
    let mut acpi_nvpcf_detected: Option<bool> = None;
    if let Ok(entries) = fs::read_dir("/sys/firmware/acpi/tables") {
        let mut found_nvda = false;
        let mut any_readable = false;
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("SSDT") {
                acpi_ssdt_count += 1;
                if let Ok(bytes) = fs::read(e.path()) {
                    any_readable = true;
                    if bytes.windows(8).any(|w| w == b"NVDA0820") {
                        found_nvda = true;
                    }
                }
            }
        }
        if any_readable {
            acpi_nvpcf_detected = Some(found_nvda);
        }
    }

    // --- Build Smart Recommendations ---
    let mut rec = VfioDeckConfig::default();
    let mut notes = Vec::new();

    // Preserve user's existing VM name or detect an existing defined Libvirt VM so "Apply Recommended" never breaks an existing setup
    let existing_cfg = crate::config::load_config();
    let detected_vms = list_defined_libvirt_vms();
    if detected_vms.contains(&existing_cfg.vm_name) {
        rec.vm_name = existing_cfg.vm_name.clone();
    } else if let Some(preferred) = detected_vms
        .iter()
        .find(|n| n.contains("win"))
        .or_else(|| detected_vms.first())
    {
        rec.vm_name = preferred.clone();
    } else if !existing_cfg.vm_name.trim().is_empty() {
        rec.vm_name = existing_cfg.vm_name.clone();
    }
    if !existing_cfg.vm_disk_path.trim().is_empty() && Path::new(&existing_cfg.vm_disk_path).exists() {
        rec.vm_disk_path = existing_cfg.vm_disk_path.clone();
    }

    rec.host_user = detect_current_user();
    rec.ovmf_code_path = distro.ovmf_code_path.clone();
    rec.ovmf_vars_template = distro.ovmf_vars_template.clone();
    rec.lg_client_bin = detect_lg_client_bin();

    if let Some(ig) = igpu {
        rec.igpu_pci = ig.pci.clone();
    }
    if let Some(dg) = dgpu {
        rec.gpu_pci = dg.pci.clone();
        rec.aud_pci = dg.audio_pci.clone().unwrap_or_default();
        rec.gpu_vendor = dg.vendor.clone();
        notes.push(RecommendationNote {
            field: "gpuPci".to_string(),
            label: "目标直通独显".to_string(),
            value: format!("{} ({})", dg.pci, dg.name),
            reason: if dg.iommu_isolated {
                format!(
                    "位于独立 IOMMU Group {}，无其他干扰设备，可直接安全热切",
                    dg.iommu_group.map(|g| g.to_string()).unwrap_or_else(|| "?".to_string())
                )
            } else {
                "检测到独显，请检查其 IOMMU 分组隔离性".to_string()
            },
        });
    } else if asus_dgpu_disabled {
        notes.push(RecommendationNote {
            field: "gpuPci".to_string(),
            label: "独显当前被 Eco 断电".to_string(),
            value: rec.gpu_pci.clone(),
            reason: "检测到 asus-nb-wmi/dgpu_disable=1，切回 Standard/Hybrid 模式唤醒独显后再次扫描即可自动识别准确 PCI ID".to_string(),
        });
    }

    // Memory & Hugepages recommendation
    let rec_mem = if total_memory_gib >= 60 {
        32
    } else if total_memory_gib >= 28 {
        16
    } else if total_memory_gib >= 14 {
        8
    } else {
        4
    };
    rec.vm_memory_gib = rec_mem;
    rec.enable_hugepages = total_memory_gib >= 16;
    notes.push(RecommendationNote {
        field: "vmMemoryGib".to_string(),
        label: "虚拟机内存 & 2MB 大页".to_string(),
        value: format!(
            "{} GiB ({})",
            rec_mem,
            if rec.enable_hugepages {
                format!("{} 个 2MB 大页", rec.hugepages_2m_count())
            } else {
                "关闭大页".to_string()
            }
        ),
        reason: format!(
            "宿主机总内存 {} GiB，分配 {} GiB 兼顾游戏大内存需求与宿主机流畅运行",
            total_memory_gib, rec_mem
        ),
    });

    // CPU pinning & thermal frequency cap recommendation
    if cpu.is_hybrid && !cpu.p_cores.is_empty() && !cpu.e_cores.is_empty() {
        let vm_cpus = cpu.p_cores.clone();
        let host_cpus = cpu.e_cores.clone();
        rec.vm_vcpus = vm_cpus.len() as u32;
        rec.vm_cpu_range = compress_cpu_list(&vm_cpus);
        rec.host_cpu_range = compress_cpu_list(&host_cpus);
        rec.enable_cpu_isolation = true;

        let emu_end = host_cpus.len().min(4);
        rec.emulator_cpu_range = compress_cpu_list(&host_cpus[..emu_end]);
        let io1_start = emu_end.min(host_cpus.len().saturating_sub(1));
        let io1_end = (io1_start + 2).min(host_cpus.len());
        rec.iothread1_cpu_range = compress_cpu_list(&host_cpus[io1_start..io1_end]);
        let io2_start = io1_end.min(host_cpus.len().saturating_sub(1));
        let io2_end = (io2_start + 2).min(host_cpus.len());
        rec.iothread2_cpu_range = compress_cpu_list(&host_cpus[io2_start..io2_end]);

        // Thermal cap recommendation for high-clock laptops
        rec.pcore_freq_cap_mhz = if chassis_is_laptop && cpu.p_core_max_mhz >= 4800 {
            4600
        } else {
            0
        };

        notes.push(RecommendationNote {
            field: "vmCpuRange".to_string(),
            label: "大小核拓扑独占 & 稳频".to_string(),
            value: format!(
                "VM 独占 P-Core {} ({}核) · 宿主机隔离至 E-Core {}{}",
                rec.vm_cpu_range,
                rec.vm_vcpus,
                rec.host_cpu_range,
                if rec.pcore_freq_cap_mhz > 0 {
                    format!(" · 稳频 {} MHz", rec.pcore_freq_cap_mhz)
                } else {
                    String::new()
                }
            ),
            reason: format!(
                "识别到异构大小核 ({})：将全部 {} 个 P-Core 独占给 VM，宿主机退至 E-Core 避免抢占；笔记本共用热管下稳频可防 96°C 过热降频",
                cpu.model_name,
                cpu.p_cores.len()
            ),
        });
    } else {
        let half = (cpu.total_logical / 2).max(2);
        let all: Vec<u32> = (0..cpu.total_logical).collect();
        let vm_slice = &all[..half as usize];
        let host_slice = &all[half as usize..];
        rec.vm_vcpus = vm_slice.len() as u32;
        rec.vm_cpu_range = compress_cpu_list(vm_slice);
        rec.host_cpu_range = compress_cpu_list(host_slice);
        rec.emulator_cpu_range = compress_cpu_list(&host_slice[..host_slice.len().min(2)]);
        rec.iothread1_cpu_range = rec.emulator_cpu_range.clone();
        rec.iothread2_cpu_range = rec.emulator_cpu_range.clone();
        rec.enable_cpu_isolation = cpu.total_logical >= 8;
        rec.pcore_freq_cap_mhz = 0;

        notes.push(RecommendationNote {
            field: "vmCpuRange".to_string(),
            label: "CPU 核心分配".to_string(),
            value: format!("VM: {} ({}线程) · 宿主机: {}", rec.vm_cpu_range, rec.vm_vcpus, rec.host_cpu_range),
            reason: "非异构处理器，默认对半隔离以兼顾虚拟机帧率与宿主机响应".to_string(),
        });
    }

    // maxphysaddr recommendation (critical for Intel Arrow Lake / modern DMAR)
    rec.max_phys_addr_bits = if cpu.vendor == "intel" && cpu.physical_address_bits >= 42 {
        39
    } else {
        0
    };
    if rec.max_phys_addr_bits > 0 {
        notes.push(RecommendationNote {
            field: "maxPhysAddrBits".to_string(),
            label: "物理地址位宽限制 (maxphysaddr)".to_string(),
            value: format!("{}-bit", rec.max_phys_addr_bits),
            reason: format!(
                "检测到 Intel 平台 {}-bit 物理地址，限制为 39-bit 可避免大 BAR1 + KVMFR 触发 vfio_container_dma_map = -22 崩溃",
                cpu.physical_address_bits
            ),
        });
    }

    // Display & KVMFR & Looking Glass recommendation
    rec.display_width = display.width;
    rec.display_height = display.height;
    rec.display_refresh_hz = display.refresh_hz;
    rec.kvmfr_size_mb = recommended_kvmfr_mb(display.width, display.height);
    rec.lg_fraction_scale = display.fractional_scaling || display.session_type == "wayland";
    rec.lg_double_buffer = display.refresh_hz >= 120;
    notes.push(RecommendationNote {
        field: "kvmfrSizeMb".to_string(),
        label: "KVMFR 与 Looking Glass 渲染".to_string(),
        value: format!(
            "{}×{} @ {}Hz · KVMFR {} MB · fractionScale={}",
            display.width,
            display.height,
            display.refresh_hz,
            rec.kvmfr_size_mb,
            if rec.lg_fraction_scale { "yes" } else { "no" }
        ),
        reason: if display.fractional_scaling {
            format!(
                "检测到 {} 缩放比例 {:.2}×，必须启用 fractionScale=yes 实现点对点物理像素锐利画质",
                display.desktop_env, display.scale_factor
            )
        } else {
            "根据主显示器分辨率与刷新率自动计算最优共享内存与双缓冲同步".to_string()
        },
    });

    // ACPI recommendation
    if chassis_is_laptop && (rec.gpu_vendor == "nvidia" || dgpu.is_none()) {
        rec.acpi_mode = "nvpcf".to_string();
        notes.push(RecommendationNote {
            field: "acpiMode".to_string(),
            label: "ACPI 虚拟电池 & 满血功耗解锁".to_string(),
            value: "ADP1 + BAT0 + NVDA0820 (NVPCF)".to_string(),
            reason: "检测到笔记本平台 + NVIDIA 独显，注入虚拟电池可消除 Code 43，提取本机 NVDA0820 可解除 65W 功耗锁死".to_string(),
        });
    } else if chassis_is_laptop {
        rec.acpi_mode = "battery_only".to_string();
    } else {
        rec.acpi_mode = "none".to_string();
    }

    // Optional safe game disk recommendation
    if let Some(safe_disk) = disks.iter().find(|d| d.safe_for_passthrough && d.size_gb >= 100.0) {
        rec.enable_game_disk = true;
        rec.game_disk_by_id = safe_disk.by_id.clone().unwrap_or_else(|| safe_disk.path.clone());
        if let Some(mnt) = safe_disk.mount_points.first() {
            rec.data_mount_point = mnt.clone();
        }
        notes.push(RecommendationNote {
            field: "gameDiskById".to_string(),
            label: "独立数据/游戏盘候选".to_string(),
            value: format!("{} ({:.0} GB)", safe_disk.model, safe_disk.size_gb),
            reason: "未包含宿主机系统/引导分区，可选用于 VM 独占直通（启动前自动安全卸载，关机挂回）".to_string(),
        });
    }

    rec.enable_ebpf_shield = ghelper_installed || (chassis_is_laptop && rec.gpu_vendor == "nvidia");
    rec.enable_dae_integration = dae_installed && dae_active;

    // --- Diagnostics Checklist ---
    let mut diagnostics = Vec::new();

    diagnostics.push(DiagnosticItem {
        id: "virt".to_string(),
        title: "CPU 硬件虚拟化 (VT-x / AMD-V)".to_string(),
        status: if cpu.virtualization_supported { "ok" } else { "error" }.to_string(),
        summary: if cpu.virtualization_supported { "已启用" } else { "未检测到" }.to_string(),
        detail: format!("{} ({} 逻辑核心)", cpu.model_name, cpu.total_logical),
    });

    diagnostics.push(DiagnosticItem {
        id: "iommu".to_string(),
        title: "IOMMU 硬件直通分组".to_string(),
        status: if iommu_groups_count > 0 { "ok" } else { "error" }.to_string(),
        summary: if iommu_groups_count > 0 {
            format!("已启用 ({} 个分组)", iommu_groups_count)
        } else {
            "未启用".to_string()
        },
        detail: if iommu_groups_count > 0 {
            "内核 IOMMU 分组已激活，可在下方查看独显分组隔离性".to_string()
        } else {
            format!(
                "请在引导参数中添加 {} iommu=pt 并在 BIOS 中开启 VT-d / AMD-Vi",
                if cpu.vendor == "amd" { "amd_iommu=on" } else { "intel_iommu=on" }
            )
        },
    });

    diagnostics.push(DiagnosticItem {
        id: "mux".to_string(),
        title: "双显卡 MUX 与独显可见性".to_string(),
        status: match mux_mode.as_str() {
            "hybrid" | "desktop" => "ok",
            "ultimate" | "eco_disabled" => "error",
            _ => "warn",
        }
        .to_string(),
        summary: match mux_mode.as_str() {
            "hybrid" => "Hybrid 混合模式（核显驱动内屏，完美支持无重启热切）".to_string(),
            "desktop" => "桌面多卡/直通模式".to_string(),
            "ultimate" => "Ultimate 独显直连模式（需切回 Hybrid 才可无黑屏热切）".to_string(),
            "eco_disabled" => "检测到 Eco 断电模式 (dgpu_disable=1)，独显已从总线隐藏！".to_string(),
            _ => "未检测到独立显卡".to_string(),
        },
        detail: if asus_dgpu_disabled {
            "G-Helper 持久 Eco 模式会将独显断电隐藏，请切回 Standard/Hybrid 并关闭持久 Eco，或执行 PCI rescan 后重新扫描。".to_string()
        } else if let Some(dg) = dgpu {
            format!("独显 {} ({}) 当前驱动: {}", dg.pci, dg.name, dg.driver)
        } else {
            "当前仅检测到核显，请确认独显未被禁用".to_string()
        },
    });

    diagnostics.push(DiagnosticItem {
        id: "ebpf".to_string(),
        title: "eBPF 独显防占卡组件 (gpu-helper)".to_string(),
        status: if ghelper_installed { "ok" } else { "warn" }.to_string(),
        summary: if ghelper_installed { "已安装" } else { "未检测到 /usr/local/lib/ghelper/gpu-helper" }.to_string(),
        detail: if ghelper_installed {
            "支持在内核层拦截桌面进程占卡，避免 KWIN_DRM_DEVICES 黑屏风险".to_string()
        } else {
            "若使用 KDE Wayland 双显卡热切，建议安装 G-Helper Linux 的 gpu-helper 以获得零黑屏 eBPF 屏蔽".to_string()
        },
    });

    diagnostics.push(DiagnosticItem {
        id: "kvmfr".to_string(),
        title: "KVMFR 共享内存设备 (/dev/kvmfr0)".to_string(),
        status: if kvmfr_device_exists { "ok" } else { "warn" }.to_string(),
        summary: if kvmfr_device_exists {
            "已就绪".to_string()
        } else {
            "未加载或未配置".to_string()
        },
        detail: format!("可在向导第 2 步自动配置 /etc/modprobe.d/kvmfr.conf (推荐 {} MB)", rec.kvmfr_size_mb),
    });

    HardwareProfile {
        scanned_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        distro,
        chassis_is_laptop,
        product_name,
        kernel_release,
        kernel_cmdline,
        iommu_cmdline_ok,
        iommu_groups_count,
        mux_mode,
        asus_dgpu_disabled,
        ghelper_persistent_mode,
        ghelper_installed,
        kvmfr_module_loaded,
        kvmfr_device_exists,
        dae_installed,
        dae_active,
        acpi_nvpcf_detected,
        acpi_ssdt_count,
        total_memory_gib,
        cpu,
        gpus,
        display,
        disks,
        diagnostics,
        recommended_config: rec,
        recommendations: notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cpu_list_roundtrip() {
        let cpus = expand_cpu_list("0-7,12-13,15");
        assert_eq!(cpus, vec![0, 1, 2, 3, 4, 5, 6, 7, 12, 13, 15]);
        assert_eq!(compress_cpu_list(&cpus), "0-7,12-13,15");
    }

    #[test]
    fn test_kvmfr_sizing() {
        assert_eq!(recommended_kvmfr_mb(1920, 1080), 64);
        assert_eq!(recommended_kvmfr_mb(2560, 1600), 128);
        assert_eq!(recommended_kvmfr_mb(3840, 2160), 256);
    }

    #[test]
    fn test_live_hardware_probe_runs_cleanly() {
        let profile = run_hardware_probe(None);
        assert!(profile.cpu.total_logical >= 1);
        assert!(profile.total_memory_gib >= 1);
        assert!(!profile.diagnostics.is_empty());
        assert!(!profile.recommendations.is_empty());
    }
}
