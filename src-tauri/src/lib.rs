use serde::Serialize;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State, WindowEvent,
};

const VFIO_VM_BIN: &str = "/usr/local/bin/vfio-vm";
const GPU_HELPER_BIN: &str = "/usr/local/lib/ghelper/gpu-helper";
const GPU_PCI: &str = "0000:02:00.0";
const AUD_PCI: &str = "0000:02:00.1";
const VM_NAME: &str = "win11-xlite";
const DATA_MNT: &str = "/mnt/data";

struct AppState {
    busy: Arc<AtomicBool>,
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
    virbr0_active: bool,
    dae_active: bool,
    dae_virbr0_attached: bool,
    share_dir: String,
    share_dir_exists: bool,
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
    let path = format!("/sys/bus/pci/devices/{}/driver", pci);
    fs::read_link(path)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_else(|| "none".to_string())
}

fn read_pci_power(pci: &str) -> String {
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

fn get_share_dir() -> String {
    let home = std::env::var("HOME")
        .unwrap_or_else(|_| format!("/home/{}", std::env::var("USER").unwrap_or_default()));
    format!("{}/VMShare", home)
}

fn query_status(busy: bool) -> SystemStatus {
    let gpu_driver = read_pci_driver(GPU_PCI);
    let gpu_power = read_pci_power(GPU_PCI);
    let aud_driver = read_pci_driver(AUD_PCI);

    let ebpf_status = Command::new("sudo")
        .args(["-n", GPU_HELPER_BIN, "bpf-block", "status"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unavailable".to_string());
    let ebpf_active = ebpf_status.contains("attached=1");

    let libvirtd_active = is_service_active("libvirtd.service");
    let vm_state = if libvirtd_active {
        Command::new("virsh")
            .args(["-c", "qemu:///system", "domstate", VM_NAME])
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
        .args(["-f", "/looking-glass-client"])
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

    let data_source = Command::new("findmnt")
        .args(["-rn", "-o", "SOURCE,FSTYPE", DATA_MNT])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let data_mounted = !data_source.is_empty();

    let virbr0_active = Path::new("/sys/class/net/virbr0").exists();
    let dae_active = is_service_active("dae.service");
    let dae_virbr0_attached = if virbr0_active && dae_active {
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

    let share_dir = get_share_dir();
    let share_dir_exists = Path::new(&share_dir).is_dir();

    SystemStatus {
        gpu_pci: GPU_PCI.to_string(),
        gpu_driver,
        gpu_power,
        aud_driver,
        ebpf_status,
        ebpf_active,
        libvirtd_active,
        vm_name: VM_NAME.to_string(),
        vm_state,
        vm_running,
        lg_running,
        hugepages_pages,
        hugepages_mib,
        kvmfr_ready,
        data_mounted,
        data_source,
        virbr0_active,
        dae_active,
        dae_virbr0_attached,
        share_dir,
        share_dir_exists,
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

#[tauri::command]
fn get_system_status(state: State<'_, AppState>) -> SystemStatus {
    query_status(state.busy.load(Ordering::SeqCst))
}

#[tauri::command]
async fn check_gpu_holders(app: AppHandle, prepare: bool) -> Result<Vec<GpuHolder>, String> {
    let res = tauri::async_runtime::spawn_blocking(move || {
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
                "检测独显占用进程失败".to_string()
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
    .map_err(|e| format!("后台检测任务异常: {}", e))?;

    res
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

    let res = tauri::async_runtime::spawn_blocking(move || {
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
    .map_err(|e| format!("后台任务异常: {}", e))?;

    res
}

#[tauri::command]
fn open_share_folder() -> Result<(), String> {
    let dir = get_share_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建共享目录: {}", e))?;
    Command::new("xdg-open")
        .arg(&dir)
        .spawn()
        .map_err(|e| format!("无法打开文件夹: {}", e))?;
    Ok(())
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

    let script = r#"
set -e
CACHE_DIR="${HOME}/.cache/vfio-deck/tools"
ISO_OUT="/tmp/vfio-deck-tools.iso"
mkdir -p "$CACHE_DIR"

if [[ ! -f "$CACHE_DIR/virtio-win-guest-tools.exe" ]]; then
  if [[ -f /var/lib/libvirt/images/virtio-win.iso ]]; then
    echo "从 /var/lib/libvirt/images/virtio-win.iso 提取 virtio-win-guest-tools.exe..."
    xorriso -osirrox on -indev /var/lib/libvirt/images/virtio-win.iso -extract /virtio-win-guest-tools.exe "$CACHE_DIR/virtio-win-guest-tools.exe" 2>/dev/null
  else
    echo "下载 virtio-win-guest-tools.exe..."
    curl -fL -o "$CACHE_DIR/virtio-win-guest-tools.exe" "https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/latest-virtio/virtio-win-guest-tools.exe"
  fi
fi

if ! ls "$CACHE_DIR"/winfsp-*.msi >/dev/null 2>&1; then
  echo "获取最新版 WinFsp 安装包..."
  URL=$(curl -sL https://api.github.com/repos/winfsp/winfsp/releases/latest | grep -oE 'https://[^"]+\.msi' | head -n 1)
  FILE=$(basename "$URL")
  curl -fL -o "$CACHE_DIR/$FILE" "$URL"
fi

echo "打包工具光盘 $ISO_OUT..."
xorriso -as mkisofs -J -R -V "VFIO_DECK_TOOLS" -o "$ISO_OUT" "$CACHE_DIR" 2>/dev/null
chmod 644 "$ISO_OUT"

echo "热插光盘到 win11-xlite (sdb)..."
virsh -c qemu:///system change-media win11-xlite sdb "$ISO_OUT" --live
echo "已热插成功！请在 Windows 此电脑中打开 VFIO_DECK_TOOLS 光驱。"
"#;

    let res = tauri::async_runtime::spawn_blocking(move || {
        let result = run_streaming_command(&app, "bash", &["-c", script]);
        busy_flag.store(false, Ordering::SeqCst);
        let _ = app.emit("vfio-status-refresh", ());
        result
    })
    .await
    .map_err(|e| format!("后台任务异常: {}", e))?;

    res
}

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
    tauri::Builder::default()
        .manage(AppState {
            busy: Arc::new(AtomicBool::new(false)),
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
                .tooltip("VFIO Deck — GPU 热切控制中心")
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
            get_system_status,
            check_gpu_holders,
            run_vfio_action,
            open_share_folder,
            attach_tools_iso,
        ])
        .run(tauri::generate_context!())
        .expect("error while running VFIO Deck");
}
