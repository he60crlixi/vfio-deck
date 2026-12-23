mod acpi;
mod config;
mod distro;
mod guest_iso;
mod probe;
mod provisioner;
mod rollback;
mod vm_builder;

use acpi::NvpcfExtractedData;
use config::{load_config, save_config, VfioDeckConfig};
use distro::{build_install_command, detect_distro, DistroInfo};
use guest_iso::GuestPackageItem;
use probe::{run_hardware_probe, HardwareProfile};
use provisioner::{
    get_iommu_bootloader_guide, prepare_apply_script, preview_ebpf_and_scripts_stage,
    preview_host_stage, ProvisionPreview,
};
use rollback::{
    build_restore_script, create_snapshot, list_snapshots, render_simple_diff, shell_quote,
    TransactionSnapshot,
};
use serde::Serialize;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State, WindowEvent,
};

const VFIO_VM_BIN: &str = "/usr/local/bin/vfio-vm";

struct AppState {
    busy: Arc<AtomicBool>,
    config: Arc<Mutex<VfioDeckConfig>>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SystemStatus {
    gpu_pci: String,
    gpu_driver: String,
    gpu_power: String,
    aud_driver: String,
    ebpf_status: String,
    ebpf_active: bool,
    libvirtd_active: bool,
    vm_name: String,
    vm_state: String,
    vm_running: bool,
    lg_running: bool,
    hugepages_pages: u64,
    hugepages_mib: u64,
    kvmfr_ready: bool,
    data_mounted: bool,
    data_source: String,
    data_mount_point: String,
    enable_game_disk: bool,
    virbr0_active: bool,
    dae_active: bool,
    dae_virbr0_attached: bool,
    share_dir: String,
    share_dir_exists: bool,
    vfio_vm_installed: bool,
    ssdt_installed: bool,
    busy: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct LogEvent {
    level: String,
    line: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ActionResult {
    ok: bool,
    code: i32,
    message: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct GpuHolder {
    pid: u32,
    comm: String,
    critical: bool,
    cmd: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct VmXmlPreview {
    xml: String,
    diff: String,
    vm_defined: bool,
    disk_exists: bool,
    ssdt_exists: bool,
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if let Some(&'[') = chars.peek() {
                chars.next();
                while let Some(&nc) = chars.peek() {
                    chars.next();
                    if ('@'..='~').contains(&nc) {
                        break;
                    }
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn read_pci_driver(pci: &str) -> String {
    if pci.trim().is_empty() {
        return "none".to_string();
    }
    let path = format!("/sys/bus/pci/devices/{}/driver", pci);
    fs::read_link(path)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_else(|| "none".to_string())
}

fn read_pci_power(pci: &str) -> String {
    if pci.trim().is_empty() {
        return "unknown".to_string();
    }
    let path = format!("/sys/bus/pci/devices/{}/power_state", pci);
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unknown".to_string())
}

fn is_service_active(name: &str) -> bool {
    Command::new("systemctl")
        .args(["is-active", "--quiet", name])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn query_status(cfg: &VfioDeckConfig, busy: bool) -> SystemStatus {
    let gpu_driver = read_pci_driver(&cfg.gpu_pci);
    let gpu_power = read_pci_power(&cfg.gpu_pci);
    let aud_driver = read_pci_driver(&cfg.aud_pci);

    let ebpf_status = if Path::new(&cfg.gpu_helper_bin).exists() {
        Command::new("sudo")
            .args(["-n", &cfg.gpu_helper_bin, "bpf-block", "status"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "unavailable".to_string())
    } else {
        "not installed".to_string()
    };
    let ebpf_active = ebpf_status.contains("attached=1");

    let libvirtd_active = is_service_active("libvirtd.service");
    let vm_state = if libvirtd_active {
        Command::new("virsh")
            .args(["-c", "qemu:///system", "domstate", &cfg.vm_name])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .next()
                    .unwrap_or("unknown")
                    .trim()
                    .to_string()
            })
            .unwrap_or_else(|| "undefined".to_string())
    } else {
        "shut off (libvirtd stopped)".to_string()
    };

    let vm_running = matches!(vm_state.as_str(), "running" | "运行" | "运行中");

    let lg_running = Command::new("pgrep")
        .args(["-f", "looking-glass-client"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let hugepages_pages = fs::read_to_string("/proc/sys/vm/nr_hugepages")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let hugepages_mib = hugepages_pages * 2;

    let kvmfr_ready = Path::new("/dev/kvmfr0").exists();

    let data_source = if cfg.enable_game_disk && !cfg.data_mount_point.is_empty() {
        Command::new("findmnt")
            .args(["-rn", "-o", "SOURCE,FSTYPE", &cfg.data_mount_point])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let data_mounted = !data_source.is_empty();

    let virbr0_active = Path::new("/sys/class/net/virbr0").exists();
    let dae_active = is_service_active("dae.service");
    let dae_virbr0_attached = if virbr0_active && dae_active && Path::new(VFIO_VM_BIN).exists() {
        Command::new("sudo")
            .args(["-n", VFIO_VM_BIN, "dae-status"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "attached")
            .unwrap_or(false)
    } else {
        false
    };

    let share_dir = cfg.share_dir.clone();
    let share_dir_exists = Path::new(&share_dir).is_dir();

    SystemStatus {
        gpu_pci: cfg.gpu_pci.clone(),
        gpu_driver,
        gpu_power,
        aud_driver,
        ebpf_status,
        ebpf_active,
        libvirtd_active,
        vm_name: cfg.vm_name.clone(),
        vm_state,
        vm_running,
        lg_running,
        hugepages_pages,
        hugepages_mib,
        kvmfr_ready,
        data_mounted,
        data_source,
        data_mount_point: cfg.data_mount_point.clone(),
        enable_game_disk: cfg.enable_game_disk,
        virbr0_active,
        dae_active,
        dae_virbr0_attached,
        share_dir,
        share_dir_exists,
        vfio_vm_installed: Path::new(VFIO_VM_BIN).exists(),
        ssdt_installed: acpi::ssdt_exists(&cfg.acpi_ssdt_path),
        busy,
    }
}

fn emit_log(app: &AppHandle, level: &str, line: &str) {
    let _ = app.emit(
        "vfio-log",
        LogEvent {
            level: level.to_string(),
            line: strip_ansi(line),
        },
    );
}

fn run_streaming_command(
    app: &AppHandle,
    program: &str,
    args: &[&str],
) -> Result<ActionResult, String> {
    emit_log(app, "cmd", &format!("$ {} {}", program, args.join(" ")));

    let mut child = Command::new(program)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("无法启动命令 {}: {}", program, e))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let app_out = app.clone();
    let t_out = std::thread::spawn(move || {
        if let Some(out) = stdout {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                emit_log(&app_out, "info", &line);
            }
        }
    });

    let app_err = app.clone();
    let t_err = std::thread::spawn(move || {
        if let Some(err) = stderr {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                emit_log(&app_err, "warn", &line);
            }
        }
    });

    let status = child
        .wait()
        .map_err(|e| format!("等待命令执行失败: {}", e))?;
    let _ = t_out.join();
    let _ = t_err.join();

    let code = status.code().unwrap_or(-1);
    let ok = status.success();
    let message = if ok {
        "操作完成".to_string()
    } else {
        format!("命令退出码: {}", code)
    };
    emit_log(
        app,
        if ok { "ok" } else { "err" },
        &format!("→ {}", message),
    );
    Ok(ActionResult { ok, code, message })
}

fn run_privileged_script(app: &AppHandle, script: &str) -> Result<ActionResult, String> {
    let tmp = std::env::temp_dir().join(format!(
        "vfio-deck-exec-{}-{}.sh",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    fs::write(&tmp, script).map_err(|e| format!("写入临时执行脚本失败: {}", e))?;
    let tmp_str = tmp.to_string_lossy().to_string();
    let res = run_streaming_command(app, "pkexec", &["bash", &tmp_str]);
    let _ = fs::remove_file(&tmp);
    res
}

fn current_cfg(state: &State<'_, AppState>) -> VfioDeckConfig {
    state
        .config
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| load_config())
}

// =========================================================================
// Phase 1: Dashboard & Daily Operations Commands
// =========================================================================

#[tauri::command]
fn get_system_status(state: State<'_, AppState>) -> SystemStatus {
    let cfg = current_cfg(&state);
    query_status(&cfg, state.busy.load(Ordering::SeqCst))
}

#[tauri::command]
async fn check_gpu_holders(app: AppHandle, prepare: bool) -> Result<Vec<GpuHolder>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut args = vec!["-n", VFIO_VM_BIN, "gpu-holders"];
        if prepare {
            args.push("--prepare");
        }
        let output = Command::new("sudo")
            .args(&args)
            .output()
            .map_err(|e| format!("无法检测独显占用进程: {}", e))?;

        if prepare {
            let _ = app.emit("vfio-status-refresh", ());
        }

        if !output.status.success() {
            let err_msg = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if err_msg.is_empty() {
                "检测独显占用进程失败（请确认已完成第 3 步部署 vfio-vm 与免密 sudoers）"
                    .to_string()
            } else {
                err_msg
            });
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut holders = Vec::new();
        for line in stdout.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let mut parts = trimmed.splitn(4, '|');
            if let (Some(pid_s), Some(comm), Some(crit_s), Some(cmd)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            {
                if let Ok(pid) = pid_s.parse::<u32>() {
                    holders.push(GpuHolder {
                        pid,
                        comm: comm.to_string(),
                        critical: crit_s == "1",
                        cmd: cmd.to_string(),
                    });
                }
            }
        }
        Ok(holders)
    })
    .await
    .map_err(|e| format!("后台检测任务异常: {}", e))?
}

#[tauri::command]
async fn run_vfio_action(
    app: AppHandle,
    state: State<'_, AppState>,
    action: String,
) -> Result<ActionResult, String> {
    let is_non_blocking = matches!(action.as_str(), "lg" | "lg_stop");
    if !is_non_blocking
        && state
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
    {
        return Err("当前已有任务正在执行，请稍候".to_string());
    }

    let busy_flag = state.busy.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let result = match action.as_str() {
            "start" => run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "start"]),
            "start_kill" => run_streaming_command(
                &app,
                "sudo",
                &["-n", VFIO_VM_BIN, "start", "--kill-holders"],
            ),
            "start_no_lg" => {
                run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "start", "--no-lg"])
            }
            "start_no_lg_kill" => run_streaming_command(
                &app,
                "sudo",
                &["-n", VFIO_VM_BIN, "start", "--no-lg", "--kill-holders"],
            ),
            "stop" => run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "stop"]),
            "stop_force" => {
                run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "stop", "--force"])
            }
            "lg" => run_streaming_command(&app, VFIO_VM_BIN, &["lg"]),
            "lg_stop" => run_streaming_command(&app, VFIO_VM_BIN, &["lg-stop"]),
            "linux_gpu_on" => {
                run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "linux-gpu", "on"])
            }
            "linux_gpu_off" => {
                run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "linux-gpu", "off"])
            }
            "bind_vfio" => run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "bind-vfio"]),
            "bind_vfio_kill" => run_streaming_command(
                &app,
                "sudo",
                &["-n", VFIO_VM_BIN, "bind-vfio", "--kill-holders"],
            ),
            "kill_gpu_holders" => {
                run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "kill-gpu-holders"])
            }
            "bind_nvidia" => {
                run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "bind-nvidia"])
            }
            "ebpf_on" => run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "ebpf", "on"]),
            "ebpf_off" => run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "ebpf", "off"]),
            "hugepages_on" => {
                run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "hugepages", "on"])
            }
            "hugepages_off" => {
                run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "hugepages", "off"])
            }
            "libvirtd_on" => {
                run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "libvirtd", "on"])
            }
            "libvirtd_off" => {
                run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "libvirtd", "off"])
            }
            "data_mount" => {
                run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "data", "mount"])
            }
            "data_umount" => {
                run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "data", "umount"])
            }
            "net_on" => run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "net", "on"]),
            "net_off" => run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "net", "off"]),
            "dae_on" => run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "dae", "on"]),
            "dae_off" => run_streaming_command(&app, "sudo", &["-n", VFIO_VM_BIN, "dae", "off"]),
            _ => Err(format!("未知操作: {}", action)),
        };

        if !is_non_blocking {
            busy_flag.store(false, Ordering::SeqCst);
        }
        let _ = app.emit("vfio-status-refresh", ());
        result
    })
    .await
    .map_err(|e| format!("后台任务异常: {}", e))?
}

#[tauri::command]
fn open_share_folder(state: State<'_, AppState>) -> Result<(), String> {
    let dir = current_cfg(&state).share_dir;
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建共享目录: {}", e))?;
    Command::new("xdg-open")
        .arg(&dir)
        .spawn()
        .map_err(|e| format!("无法打开文件夹: {}", e))?;
    Ok(())
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("仅允许打开 HTTP/HTTPS 链接".to_string());
    }
    Command::new("xdg-open")
        .arg(&url)
        .spawn()
        .map_err(|e| format!("无法打开链接: {}", e))?;
    Ok(())
}

#[tauri::command]
async fn pick_local_file(title: String, filter: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // Prefer kdialog on KDE, fallback to zenity
        if Command::new("which")
            .arg("kdialog")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/".to_string());
            let out = Command::new("kdialog")
                .args(["--title", &title, "--getopenfilename", &home, &filter])
                .output()
                .map_err(|e| format!("调用 kdialog 失败: {}", e))?;
            if out.status.success() {
                let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
                return Ok(if p.is_empty() { None } else { Some(p) });
            }
            return Ok(None);
        }
        if Command::new("which")
            .arg("zenity")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            let out = Command::new("zenity")
                .args(["--file-selection", "--title", &title])
                .output()
                .map_err(|e| format!("调用 zenity 失败: {}", e))?;
            if out.status.success() {
                let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
                return Ok(if p.is_empty() { None } else { Some(p) });
            }
            return Ok(None);
        }
        Err("未检测到 kdialog 或 zenity，请直接手动输入文件绝对路径".to_string())
    })
    .await
    .map_err(|e| format!("文件选择异常: {}", e))?
}

#[tauri::command]
async fn attach_tools_iso(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ActionResult, String> {
    if state
        .busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("当前已有任务正在执行，请稍候".to_string());
    }
    let busy_flag = state.busy.clone();
    let cfg = current_cfg(&state);

    tauri::async_runtime::spawn_blocking(move || {
        emit_log(&app, "info", "正在打包已下载的 Windows 工具光盘并热插到虚拟机...");
        let res = match guest_iso::build_and_optionally_attach_iso(&cfg, true) {
            Ok((_iso, msg)) => {
                emit_log(&app, "ok", &msg);
                Ok(ActionResult {
                    ok: true,
                    code: 0,
                    message: msg,
                })
            }
            Err(e) => {
                emit_log(&app, "err", &e);
                Err(e)
            }
        };
        busy_flag.store(false, Ordering::SeqCst);
        let _ = app.emit("vfio-status-refresh", ());
        res
    })
    .await
    .map_err(|e| format!("后台任务异常: {}", e))?
}

// =========================================================================
// Phase 2: Config, Distro & Hardware Probe (Module 1)
// =========================================================================

#[tauri::command]
fn get_config(state: State<'_, AppState>) -> VfioDeckConfig {
    current_cfg(&state)
}

#[tauri::command]
fn save_config_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    cfg: VfioDeckConfig,
) -> Result<VfioDeckConfig, String> {
    save_config(&cfg)?;
    if let Ok(mut guard) = state.config.lock() {
        *guard = cfg.clone();
    }
    emit_log(&app, "ok", "已保存 VFIO Deck 参数配置 (~/.config/vfio-deck/config.json)");
    let _ = app.emit("vfio-status-refresh", ());
    Ok(cfg)
}

#[tauri::command]
fn get_distro_info(override_family: Option<String>) -> DistroInfo {
    detect_distro(override_family.as_deref())
}

#[tauri::command]
async fn scan_hardware(
    app: AppHandle,
    distro_override: Option<String>,
) -> Result<HardwareProfile, String> {
    tauri::async_runtime::spawn_blocking(move || {
        emit_log(&app, "info", "正在全面扫描宿主机硬件拓扑（CPU / GPU / IOMMU / MUX / 显示器 / 磁盘 / 发行版）...");
        let profile = run_hardware_probe(distro_override.as_deref());
        emit_log(
            &app,
            "ok",
            &format!(
                "硬件体检完成：{} · {} ({}核) · {} 个 IOMMU 分组 · 检测到 {} 块显卡",
                profile.distro.pretty_name,
                profile.cpu.model_name,
                profile.cpu.total_logical,
                profile.iommu_groups_count,
                profile.gpus.len()
            ),
        );
        Ok(profile)
    })
    .await
    .map_err(|e| format!("硬件扫描任务异常: {}", e))?
}

#[tauri::command]
fn get_iommu_guide(state: State<'_, AppState>, cpu_vendor: String) -> String {
    let cfg = current_cfg(&state);
    get_iommu_bootloader_guide(Some(&cfg.distro_override), &cpu_vendor)
}

#[tauri::command]
async fn rescan_pci_dgpu(app: AppHandle, state: State<'_, AppState>) -> Result<ActionResult, String> {
    if state
        .busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("当前已有任务正在执行，请稍候".to_string());
    }
    let busy_flag = state.busy.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let script = r#"#!/usr/bin/env bash
set -euo pipefail
if [[ -w /sys/devices/platform/asus-nb-wmi/dgpu_disable ]]; then
  echo '[vfio-deck] 解除 ASUS Eco dgpu_disable=0...'
  echo 0 > /sys/devices/platform/asus-nb-wmi/dgpu_disable
  sleep 1
fi
echo '[vfio-deck] 触发 PCI 总线重新扫描...'
echo 1 > /sys/bus/pci/rescan
sleep 1.5
echo '[OK] PCI 总线扫描完成，请点击「重新扫描硬件」查看独显状态。'
"#;
        let res = run_privileged_script(&app, script);
        busy_flag.store(false, Ordering::SeqCst);
        let _ = app.emit("vfio-status-refresh", ());
        res
    })
    .await
    .map_err(|e| format!("唤醒独显任务异常: {}", e))?
}

// =========================================================================
// Phase 2: Host Provisioner (Module 2)
// =========================================================================

#[tauri::command]
async fn install_host_packages(
    app: AppHandle,
    state: State<'_, AppState>,
    packages: Vec<String>,
    use_aur: bool,
) -> Result<ActionResult, String> {
    if state
        .busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("当前已有任务正在执行，请稍候".to_string());
    }
    let busy_flag = state.busy.clone();
    let cfg = current_cfg(&state);

    tauri::async_runtime::spawn_blocking(move || {
        let distro = detect_distro(Some(&cfg.distro_override));
        let res = if use_aur {
            if let Some(helper) = distro.aur_helper {
                for p in &packages {
                    if !p
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'))
                    {
                        busy_flag.store(false, Ordering::SeqCst);
                        return Err(format!("非法包名: {}", p));
                    }
                }
                let mut args: Vec<&str> = vec!["-S", "--needed", "--noconfirm"];
                let pkg_refs: Vec<&str> = packages.iter().map(|s| s.as_str()).collect();
                args.extend(pkg_refs);
                run_streaming_command(&app, &helper, &args)
            } else {
                Err("未检测到 AUR 助手 (paru / yay)，请在终端手动安装 AUR 软件包".to_string())
            }
        } else {
            match build_install_command(&distro.family, &packages) {
                Ok(cmd) => {
                    let script = format!("#!/usr/bin/env bash\nset -euo pipefail\n{}\n", cmd);
                    run_privileged_script(&app, &script)
                }
                Err(e) => Err(e),
            }
        };

        busy_flag.store(false, Ordering::SeqCst);
        let _ = app.emit("vfio-status-refresh", ());
        res
    })
    .await
    .map_err(|e| format!("依赖安装任务异常: {}", e))?
}

#[tauri::command]
fn preview_provision_stage(
    state: State<'_, AppState>,
    stage: String,
) -> Result<ProvisionPreview, String> {
    let cfg = current_cfg(&state);
    match stage.as_str() {
        "host_env" => Ok(preview_host_stage(&cfg)),
        "scripts_ebpf" => Ok(preview_ebpf_and_scripts_stage(&cfg)),
        _ => Err(format!("未知部署阶段: {}", stage)),
    }
}

#[tauri::command]
async fn apply_provision_stage(
    app: AppHandle,
    state: State<'_, AppState>,
    stage: String,
) -> Result<ActionResult, String> {
    if state
        .busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("当前已有任务正在执行，请稍候".to_string());
    }
    let busy_flag = state.busy.clone();
    let cfg = current_cfg(&state);

    tauri::async_runtime::spawn_blocking(move || {
        let preview = match stage.as_str() {
            "host_env" => preview_host_stage(&cfg),
            "scripts_ebpf" => preview_ebpf_and_scripts_stage(&cfg),
            _ => {
                busy_flag.store(false, Ordering::SeqCst);
                return Err(format!("未知部署阶段: {}", stage));
            }
        };
        let res = match prepare_apply_script(&preview, &cfg) {
            Ok((snap_id, script)) => {
                emit_log(
                    &app,
                    "info",
                    &format!("已自动创建回滚快照 {}，开始执行特权部署...", snap_id),
                );
                run_privileged_script(&app, &script)
            }
            Err(e) => Err(e),
        };
        busy_flag.store(false, Ordering::SeqCst);
        let _ = app.emit("vfio-status-refresh", ());
        res
    })
    .await
    .map_err(|e| format!("部署任务异常: {}", e))?
}

// =========================================================================
// Phase 2: ACPI SSDT Builder (Module 3)
// =========================================================================

#[tauri::command]
async fn extract_host_nvpcf_cmd(app: AppHandle) -> Result<NvpcfExtractedData, String> {
    tauri::async_runtime::spawn_blocking(move || {
        emit_log(&app, "info", "正在请求特权读取本机 /sys/firmware/acpi/tables/SSDT* 并反编译 NVDA0820...");
        let data = acpi::extract_host_nvpcf()?;
        emit_log(&app, if data.found_nvda0820 { "ok" } else { "warn" }, &data.notes);
        Ok(data)
    })
    .await
    .map_err(|e| format!("ACPI 提取任务异常: {}", e))?
}

#[tauri::command]
fn preview_acpi_asl(
    state: State<'_, AppState>,
    extracted: Option<NvpcfExtractedData>,
) -> String {
    let cfg = current_cfg(&state);
    acpi::generate_asl_source(&cfg, extracted.as_ref())
}

#[tauri::command]
async fn compile_and_install_ssdt(
    app: AppHandle,
    state: State<'_, AppState>,
    asl_source: String,
) -> Result<ActionResult, String> {
    if state
        .busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("当前已有任务正在执行，请稍候".to_string());
    }
    let busy_flag = state.busy.clone();
    let cfg = current_cfg(&state);

    tauri::async_runtime::spawn_blocking(move || {
        emit_log(&app, "info", "正在调用 iasl 编译 ACPI SSDT 源码...");
        let res = match acpi::compile_asl_to_temp(&asl_source) {
            Ok(aml_path) => {
                let target = cfg.acpi_ssdt_path.trim().to_string();
                let _ = create_snapshot("acpi_ssdt", &format!("编译并安装 {}", target), &[&target]);
                let script = format!(
                    "#!/usr/bin/env bash\nset -euo pipefail\nmkdir -p \"$(dirname {dst})\"\ninstall -m 0644 {src} {dst}\necho '[OK] 已安装编译后的 ACPI 功耗/电池表至 {dst}'\n",
                    src = shell_quote(&aml_path.to_string_lossy()),
                    dst = shell_quote(&target)
                );
                let r = run_privileged_script(&app, &script);
                if let Some(parent) = aml_path.parent() {
                    let _ = fs::remove_dir_all(parent);
                }
                r
            }
            Err(e) => {
                emit_log(&app, "err", &e);
                Err(e)
            }
        };
        busy_flag.store(false, Ordering::SeqCst);
        let _ = app.emit("vfio-status-refresh", ());
        res
    })
    .await
    .map_err(|e| format!("SSDT 编译安装异常: {}", e))?
}

// =========================================================================
// Phase 2: Libvirt XML & Disk Builder (Module 4)
// =========================================================================

#[tauri::command]
fn list_libvirt_vms_cmd() -> Vec<String> {
    probe::list_defined_libvirt_vms()
}

#[tauri::command]
fn inspect_live_vm_cmd(
    state: State<'_, AppState>,
    vm_name: Option<String>,
) -> vm_builder::VmLiveSummary {
    let target = vm_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| current_cfg(&state).vm_name);
    let (summary, _) = vm_builder::inspect_existing_vm(&target);
    summary
}

/// Atomically save config, sync host scripts + Looking Glass client.ini, AND surgically patch
/// the existing Libvirt VM XML (memory / hugepages / vCPU / cputune / maxphysaddr / KVMFR) in one pkexec call.
#[tauri::command]
async fn sync_all_config_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    cfg: VfioDeckConfig,
) -> Result<ActionResult, String> {
    if state
        .busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("当前已有任务正在执行，请稍候".to_string());
    }
    let busy_flag = state.busy.clone();
    save_config(&cfg).map_err(|e| {
        busy_flag.store(false, Ordering::SeqCst);
        e
    })?;
    if let Ok(mut guard) = state.config.lock() {
        *guard = cfg.clone();
    }

    tauri::async_runtime::spawn_blocking(move || {
        // 1. Update user-owned Looking Glass client.ini
        let home = std::env::var("HOME").unwrap_or_else(|_| format!("/home/{}", cfg.host_user));
        let lg_ini_path = format!("{}/.config/looking-glass/client.ini", home);
        let lg_ini_content = provisioner::render_looking_glass_ini(&cfg);
        if let Some(parent) = Path::new(&lg_ini_path).parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&lg_ini_path, lg_ini_content);

        // 2. Prepare host script deployment (config.env + vfio-vm + sudoers + optional eBPF service)
        let preview = preview_ebpf_and_scripts_stage(&cfg);
        let (snap_id, mut script) = match prepare_apply_script(&preview, &cfg) {
            Ok(v) => v,
            Err(e) => {
                busy_flag.store(false, Ordering::SeqCst);
                return Err(e);
            }
        };

        // 3. Check if Libvirt domain exists and patch its XML in-place (preserving UUID/disks/secboot/custom devices)
        let (_summary, existing_xml) = vm_builder::inspect_existing_vm(&cfg.vm_name);
        let mut tmp_xml_path: Option<std::path::PathBuf> = None;

        if let Some(raw_xml) = existing_xml {
            let vm_is_running = Command::new("virsh")
                .args(["-c", "qemu:///system", "domstate", &cfg.vm_name])
                .output()
                .ok()
                .map(|o| {
                    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                    matches!(s.as_str(), "running" | "运行" | "运行中")
                })
                .unwrap_or(false);

            if vm_is_running {
                emit_log(
                    &app,
                    "warn",
                    &format!(
                        "虚拟机 {} 当前正在运行，已更新 config.env，但内存/CPU 变更需在关闭虚拟机后再次点击同步才会写入 VM XML！",
                        cfg.vm_name
                    ),
                );
            } else {
                match vm_builder::patch_existing_vm_xml(&raw_xml, &cfg) {
                    Ok(patched_xml) => {
                        let xml_etc = format!("/etc/libvirt/qemu/{}.xml", cfg.vm_name);
                        let _ = create_snapshot(
                            "sync_vm_xml",
                            &format!(
                                "同步调优参数至虚拟机 {} XML ({} GiB / {} vCPU / 大页={})",
                                cfg.vm_name, cfg.vm_memory_gib, cfg.vm_vcpus, cfg.enable_hugepages
                            ),
                            &[&xml_etc],
                        );
                        let tmp = std::env::temp_dir()
                            .join(format!("vfio-deck-sync-{}.xml", std::process::id()));
                        if fs::write(&tmp, &patched_xml).is_ok() {
                            let libvirtd_was_active = is_service_active("libvirtd.service");
                            script.push_str(&format!(
                                r#"
echo '[vfio-deck] 正在无损同步内存({mem} GiB) / CPU({vcpu} 核) / 大页({hp}) 至 Libvirt 虚拟机 {vm}...'
systemctl start libvirtd.service
virsh -c qemu:///system define {xml}
echo '[OK] 虚拟机 {vm} XML 已同步更新（保留原有磁盘、UUID 与安全启动配置）！'
"#,
                                mem = cfg.vm_memory_gib,
                                vcpu = cfg.vm_vcpus,
                                hp = if cfg.enable_hugepages { "开启" } else { "关闭" },
                                vm = shell_quote(&cfg.vm_name),
                                xml = shell_quote(&tmp.to_string_lossy()),
                            ));
                            if !libvirtd_was_active {
                                script.push_str("systemctl stop libvirtd.service 2>/dev/null || true\n");
                            }
                            tmp_xml_path = Some(tmp);
                        }
                    }
                    Err(e) => {
                        emit_log(&app, "warn", &format!("跳过自动修补 VM XML: {}", e));
                    }
                }
            }
        } else {
            emit_log(
                &app,
                "info",
                &format!(
                    "Libvirt 中尚未定义虚拟机 {}，仅同步系统脚本配置（可在向导第 5 步创建虚拟机）。",
                    cfg.vm_name
                ),
            );
        }

        emit_log(
            &app,
            "info",
            &format!("已创建回滚快照 {}，正在同步配置到系统脚本与虚拟机...", snap_id),
        );
        let res = run_privileged_script(&app, &script);
        if let Some(p) = tmp_xml_path {
            let _ = fs::remove_file(p);
        }
        busy_flag.store(false, Ordering::SeqCst);
        let _ = app.emit("vfio-status-refresh", ());
        res
    })
    .await
    .map_err(|e| format!("同步配置任务异常: {}", e))?
}

#[tauri::command]
fn preview_vm_xml(state: State<'_, AppState>) -> Result<VmXmlPreview, String> {
    let cfg = current_cfg(&state);
    let xml = vm_builder::generate_vm_xml(&cfg)?;

    let existing_xml = Command::new("virsh")
        .args(["-c", "qemu:///system", "dumpxml", &cfg.vm_name])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string());

    let vm_defined = existing_xml.is_some();
    let diff = render_simple_diff(
        &format!("/etc/libvirt/qemu/{}.xml", cfg.vm_name),
        existing_xml.as_deref(),
        &xml,
    );

    Ok(VmXmlPreview {
        xml,
        diff,
        vm_defined,
        disk_exists: Path::new(&cfg.vm_disk_path).exists(),
        ssdt_exists: acpi::ssdt_exists(&cfg.acpi_ssdt_path),
    })
}

#[tauri::command]
async fn create_vm_disk_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ActionResult, String> {
    if state
        .busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("当前已有任务正在执行，请稍候".to_string());
    }
    let busy_flag = state.busy.clone();
    let cfg = current_cfg(&state);

    tauri::async_runtime::spawn_blocking(move || {
        let disk = cfg.vm_disk_path.trim().to_string();
        if Path::new(&disk).exists() {
            busy_flag.store(false, Ordering::SeqCst);
            return Err(format!("镜像文件 {} 已存在，为防误覆盖已拒绝创建", disk));
        }
        let script = format!(
            "#!/usr/bin/env bash\nset -euo pipefail\nmkdir -p \"$(dirname {d})\"\nqemu-img create -f qcow2 -o preallocation=metadata {d} {sz}G\nchown {u}:kvm {d} 2>/dev/null || true\nchmod 660 {d}\necho '[OK] 已创建 {sz}G qcow2 镜像: {d}'\n",
            d = shell_quote(&disk),
            sz = cfg.vm_disk_size_gib,
            u = shell_quote(&cfg.host_user)
        );
        let res = run_privileged_script(&app, &script);
        busy_flag.store(false, Ordering::SeqCst);
        let _ = app.emit("vfio-status-refresh", ());
        res
    })
    .await
    .map_err(|e| format!("创建虚拟磁盘异常: {}", e))?
}

#[tauri::command]
async fn define_vm_xml_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    xml: String,
) -> Result<ActionResult, String> {
    if state
        .busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("当前已有任务正在执行，请稍候".to_string());
    }
    let busy_flag = state.busy.clone();
    let cfg = current_cfg(&state);

    tauri::async_runtime::spawn_blocking(move || {
        let xml_path_etc = format!("/etc/libvirt/qemu/{}.xml", cfg.vm_name);
        let _ = create_snapshot(
            "libvirt_xml",
            &format!("定义/更新虚拟机 {} XML ({})", cfg.vm_name, cfg.vm_xml_mode),
            &[&xml_path_etc],
        );

        let tmp = std::env::temp_dir().join(format!(
            "vfio-deck-vm-{}.xml",
            std::process::id()
        ));
        if let Err(e) = fs::write(&tmp, &xml) {
            busy_flag.store(false, Ordering::SeqCst);
            return Err(format!("写入临时 XML 失败: {}", e));
        }

        let script = format!(
            r#"#!/usr/bin/env bash
set -euo pipefail
systemctl start libvirtd.service
mkdir -p {share}
chown {user}:{user} {share} 2>/dev/null || true
virsh -c qemu:///system define {xml}
echo '[OK] 虚拟机 {vm} 已成功定义并写入 Libvirt！'
"#,
            share = shell_quote(&cfg.share_dir),
            user = shell_quote(&cfg.host_user),
            xml = shell_quote(&tmp.to_string_lossy()),
            vm = shell_quote(&cfg.vm_name)
        );

        let res = run_privileged_script(&app, &script);
        let _ = fs::remove_file(&tmp);
        busy_flag.store(false, Ordering::SeqCst);
        let _ = app.emit("vfio-status-refresh", ());
        res
    })
    .await
    .map_err(|e| format!("定义虚拟机异常: {}", e))?
}

// =========================================================================
// Phase 2: Guest Tools Step-by-Step Downloader & ISO Packager (Module 5)
// =========================================================================

#[tauri::command]
fn list_guest_packages_cmd(state: State<'_, AppState>) -> Vec<GuestPackageItem> {
    let cfg = current_cfg(&state);
    guest_iso::list_guest_packages(&cfg)
}

#[tauri::command]
async fn download_guest_package_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    item_id: String,
) -> Result<ActionResult, String> {
    let cfg = current_cfg(&state);
    tauri::async_runtime::spawn_blocking(move || {
        emit_log(&app, "info", &format!("开始下载 Windows 组件: {}...", item_id));
        match guest_iso::download_guest_package(&app, &cfg, &item_id) {
            Ok(path) => {
                let msg = format!("组件 {} 已下载并缓存至 {}", item_id, path);
                emit_log(&app, "ok", &msg);
                Ok(ActionResult {
                    ok: true,
                    code: 0,
                    message: msg,
                })
            }
            Err(e) => {
                emit_log(&app, "err", &e);
                Err(e)
            }
        }
    })
    .await
    .map_err(|e| format!("下载任务异常: {}", e))?
}

#[tauri::command]
fn import_guest_file_cmd(
    app: AppHandle,
    item_id: String,
    src_path: String,
) -> Result<ActionResult, String> {
    let dest = guest_iso::import_local_guest_file(&item_id, &src_path)?;
    let msg = format!("已将本地文件导入光盘缓存: {}", dest);
    emit_log(&app, "ok", &msg);
    Ok(ActionResult {
        ok: true,
        code: 0,
        message: msg,
    })
}

#[tauri::command]
fn delete_guest_cache_file(app: AppHandle, path: String) -> Result<ActionResult, String> {
    let cache = guest_iso::guest_cache_dir();
    let target = Path::new(&path);
    if !target.starts_with(&cache) {
        return Err("安全拦截：仅允许删除 VFIO Deck 缓存目录内的文件".to_string());
    }
    fs::remove_file(target).map_err(|e| format!("删除缓存文件失败: {}", e))?;
    let msg = format!("已删除缓存文件: {}", path);
    emit_log(&app, "info", &msg);
    Ok(ActionResult {
        ok: true,
        code: 0,
        message: msg,
    })
}

#[tauri::command]
async fn build_guest_iso_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    hotplug: bool,
) -> Result<ActionResult, String> {
    let cfg = current_cfg(&state);
    tauri::async_runtime::spawn_blocking(move || {
        match guest_iso::build_and_optionally_attach_iso(&cfg, hotplug) {
            Ok((_iso, msg)) => {
                emit_log(&app, "ok", &msg);
                Ok(ActionResult {
                    ok: true,
                    code: 0,
                    message: msg,
                })
            }
            Err(e) => {
                emit_log(&app, "err", &e);
                Err(e)
            }
        }
    })
    .await
    .map_err(|e| format!("打包 ISO 任务异常: {}", e))?
}

// =========================================================================
// Phase 2: Transaction Snapshots & Rollback (Module 6)
// =========================================================================

#[tauri::command]
fn list_snapshots_cmd() -> Vec<TransactionSnapshot> {
    list_snapshots()
}

#[tauri::command]
async fn restore_snapshot_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    snapshot_id: String,
) -> Result<ActionResult, String> {
    if state
        .busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("当前已有任务正在执行，请稍候".to_string());
    }
    let busy_flag = state.busy.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let res = match build_restore_script(&snapshot_id) {
            Ok((needs_root, script)) => {
                if needs_root {
                    run_privileged_script(&app, &script)
                } else {
                    run_streaming_command(&app, "bash", &["-c", &script])
                }
            }
            Err(e) => Err(e),
        };
        busy_flag.store(false, Ordering::SeqCst);
        let _ = app.emit("vfio-status-refresh", ());
        res
    })
    .await
    .map_err(|e| format!("快照回滚任务异常: {}", e))?
}

// =========================================================================
// Tray & App Entrypoint
// =========================================================================

fn trigger_tray_action(app: &AppHandle, action: &'static str) {
    let app_clone = app.clone();
    std::thread::spawn(move || {
        let busy = app_clone.state::<AppState>().busy.clone();
        if action != "lg"
            && busy
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            emit_log(&app_clone, "warn", "当前已有任务正在执行，已忽略托盘操作");
            return;
        }
        let _ = match action {
            "start" => run_streaming_command(&app_clone, "sudo", &["-n", VFIO_VM_BIN, "start"]),
            "stop" => run_streaming_command(&app_clone, "sudo", &["-n", VFIO_VM_BIN, "stop"]),
            "lg" => run_streaming_command(&app_clone, VFIO_VM_BIN, &["lg"]),
            _ => Ok(ActionResult {
                ok: false,
                code: 1,
                message: "unknown".to_string(),
            }),
        };
        if action != "lg" {
            busy.store(false, Ordering::SeqCst);
        }
        let _ = app_clone.emit("vfio-status-refresh", ());
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let initial_cfg = load_config();
    tauri::Builder::default()
        .manage(AppState {
            busy: Arc::new(AtomicBool::new(false)),
            config: Arc::new(Mutex::new(initial_cfg)),
        })
        .setup(|app| {
            let show_i = MenuItem::with_id(app, "show", "显示 VFIO Deck", true, None::<&str>)?;
            let sep1 = PredefinedMenuItem::separator(app)?;
            let start_i = MenuItem::with_id(app, "start", "启动 Windows VM", true, None::<&str>)?;
            let lg_i = MenuItem::with_id(app, "lg", "唤起 Looking Glass", true, None::<&str>)?;
            let stop_i = MenuItem::with_id(app, "stop", "停止 Windows VM", true, None::<&str>)?;
            let sep2 = PredefinedMenuItem::separator(app)?;
            let quit_i = MenuItem::with_id(app, "quit", "退出 VFIO Deck", true, None::<&str>)?;

            let menu = Menu::with_items(
                app,
                &[&show_i, &sep1, &start_i, &lg_i, &stop_i, &sep2, &quit_i],
            )?;

            let icon = Image::from_bytes(include_bytes!("../icons/32x32.png"))
                .expect("failed to load tray icon");

            let _tray = TrayIconBuilder::new()
                .icon(icon)
                .tooltip("VFIO Deck — Linux GPU 热切直通与配置中心")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.unminimize();
                            let _ = window.set_focus();
                        }
                    }
                    "start" => trigger_tray_action(app, "start"),
                    "lg" => trigger_tray_action(app, "lg"),
                    "stop" => trigger_tray_action(app, "stop"),
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(window) = app.get_webview_window("main") {
                            if window.is_visible().unwrap_or(false) {
                                let _ = window.hide();
                            } else {
                                let _ = window.show();
                                let _ = window.unminimize();
                                let _ = window.set_focus();
                            }
                        }
                    }
                })
                .build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            // Phase 1
            get_system_status,
            check_gpu_holders,
            run_vfio_action,
            open_share_folder,
            open_external_url,
            pick_local_file,
            attach_tools_iso,
            // Config & Probe
            get_config,
            save_config_cmd,
            get_distro_info,
            scan_hardware,
            get_iommu_guide,
            rescan_pci_dgpu,
            // Provisioner
            install_host_packages,
            preview_provision_stage,
            apply_provision_stage,
            // ACPI
            extract_host_nvpcf_cmd,
            preview_acpi_asl,
            compile_and_install_ssdt,
            // VM Builder
            list_libvirt_vms_cmd,
            inspect_live_vm_cmd,
            sync_all_config_cmd,
            preview_vm_xml,
            create_vm_disk_cmd,
            define_vm_xml_cmd,
            // Guest ISO
            list_guest_packages_cmd,
            download_guest_package_cmd,
            import_guest_file_cmd,
            delete_guest_cache_file,
            build_guest_iso_cmd,
            // Rollback
            list_snapshots_cmd,
            restore_snapshot_cmd,
        ])
        .run(tauri::generate_context!())
        .expect("error while running VFIO Deck");
}
