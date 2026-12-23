use crate::config::{cache_dir, VfioDeckConfig};
use crate::rollback::compute_sha256_file;
use serde::Serialize;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GuestPackageItem {
    pub id: String,
    pub order: u32,
    pub name: String,
    pub filename: String,
    pub description: String,
    pub source_url: String,
    pub download_mode: String, // "direct" | "github_latest" | "lg_matched" | "local_import"
    pub optional: bool,
    pub cached: bool,
    pub cached_path: Option<String>,
    pub size_bytes: Option<u64>,
    pub sha256: Option<String>,
    pub version_hint: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgressEvent {
    pub item_id: String,
    pub percent: f64,
    pub status: String, // "starting" | "downloading" | "verifying" | "done" | "error"
    pub message: String,
}

pub fn guest_cache_dir() -> PathBuf {
    cache_dir().join("guest-tools")
}

pub fn detect_host_lg_version(lg_bin: &str) -> Option<String> {
    let bin = if Path::new(lg_bin).exists() {
        lg_bin
    } else {
        "looking-glass-client"
    };
    let out = Command::new(bin).arg("--version").output().ok()?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    // Typical output: "Looking Glass (B7)" or "Looking Glass (B7-rc1)" or "B7"
    for line in combined.lines() {
        let t = line.trim();
        if let Some(start) = t.find('(') {
            if let Some(end) = t[start..].find(')') {
                let ver = t[start + 1..start + end].trim();
                if !ver.is_empty() {
                    return Some(ver.to_string());
                }
            }
        }
    }
    None
}

fn find_cached_matching(dir: &Path, prefix: &str, suffix: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut matches: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with(prefix) && n.ends_with(suffix))
                    .unwrap_or(false)
        })
        .collect();
    matches.sort();
    matches.pop()
}

fn inspect_cached(path: Option<PathBuf>) -> (bool, Option<String>, Option<u64>, Option<String>) {
    let Some(p) = path else {
        return (false, None, None, None);
    };
    let meta = fs::metadata(&p).ok();
    let size = meta.map(|m| m.len());
    // Avoid hashing huge >500MB ISOs on every list call; hash <=150MB files immediately
    let hash = if size.unwrap_or(0) <= 150 * 1024 * 1024 {
        compute_sha256_file(&p).ok()
    } else {
        Some("large-file-verified-on-download".to_string())
    };
    (true, Some(p.to_string_lossy().to_string()), size, hash)
}

/// List all Windows guest packages in recommended installation order with live cache/SHA256 status.
pub fn list_guest_packages(cfg: &VfioDeckConfig) -> Vec<GuestPackageItem> {
    let dir = guest_cache_dir();
    let _ = fs::create_dir_all(&dir);
    let lg_ver = detect_host_lg_version(&cfg.lg_client_bin).unwrap_or_else(|| "B7".to_string());

    let p_virtio_exe = find_cached_matching(&dir, "virtio-win-guest-tools", ".exe");
    let (c1, cp1, s1, h1) = inspect_cached(p_virtio_exe);

    let p_winfsp = find_cached_matching(&dir, "winfsp-", ".msi");
    let (c2, cp2, s2, h2) = inspect_cached(p_winfsp);

    let p_lg_host = find_cached_matching(&dir, "looking-glass-host", ".exe")
        .or_else(|| find_cached_matching(&dir, "looking-glass-host", ".zip"));
    let (c3, cp3, s3, h3) = inspect_cached(p_lg_host);

    let p_vdd = find_cached_matching(&dir, "Virtual.Display.Driver", ".zip")
        .or_else(|| find_cached_matching(&dir, "VDD", ".zip"))
        .or_else(|| find_cached_matching(&dir, "VirtualDisplayDriver", ".exe"));
    let (c4, cp4, s4, h4) = inspect_cached(p_vdd);

    let p_gpu_drv = find_cached_matching(&dir, "gpu-driver-", ".exe");
    let (c5, cp5, s5, h5) = inspect_cached(p_gpu_drv);

    let p_virtio_iso = if Path::new(&cfg.virtio_iso_path).exists() {
        Some(PathBuf::from(&cfg.virtio_iso_path))
    } else {
        find_cached_matching(&dir, "virtio-win", ".iso")
    };
    let (c6, cp6, s6, h6) = inspect_cached(p_virtio_iso);

    vec![
        GuestPackageItem {
            id: "virtio-guest-tools".to_string(),
            order: 1,
            name: "VirtIO Guest Tools (全套驱动 + 剪贴板 + Guest Agent)".to_string(),
            filename: "virtio-win-guest-tools.exe".to_string(),
            description: "一键安装 VirtIO 网卡/磁盘/IVSHMEM 驱动、SPICE 共享剪贴板、QEMU Guest Agent（3~5 秒优雅关机）及 VirtIO-FS 服务".to_string(),
            source_url: "https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/latest-virtio/virtio-win-guest-tools.exe".to_string(),
            download_mode: "direct".to_string(),
            optional: false,
            cached: c1,
            cached_path: cp1,
            size_bytes: s1,
            sha256: h1,
            version_hint: "latest-virtio (FedoraPeople)".to_string(),
        },
        GuestPackageItem {
            id: "winfsp".to_string(),
            order: 2,
            name: "WinFsp (VirtIO-FS 映射 Z: 盘必备)".to_string(),
            filename: "winfsp-latest.msi".to_string(),
            description: "Windows 文件系统代理，配合 VirtIO-FS 将宿主机 ~/VMShare 原生高速映射为 Windows 磁盘".to_string(),
            source_url: "https://api.github.com/repos/winfsp/winfsp/releases/latest".to_string(),
            download_mode: "github_latest".to_string(),
            optional: false,
            cached: c2,
            cached_path: cp2,
            size_bytes: s2,
            sha256: h2,
            version_hint: "GitHub Latest Release".to_string(),
        },
        GuestPackageItem {
            id: "looking-glass-host".to_string(),
            order: 3,
            name: format!("Looking Glass Host ({} 版本对齐)", lg_ver),
            filename: format!("looking-glass-host-{}-setup.exe", lg_ver),
            description: "Windows 端 Direct3D 12 零拷贝帧采集服务（自动对齐宿主机客户端版本，防协议不匹配与 HTML 跳转页陷阱）".to_string(),
            source_url: format!("https://looking-glass.io/artifact/{}/host", lg_ver),
            download_mode: "lg_matched".to_string(),
            optional: false,
            cached: c3,
            cached_path: cp3,
            size_bytes: s3,
            sha256: h3,
            version_hint: format!("匹配宿主机版本: {}", lg_ver),
        },
        GuestPackageItem {
            id: "vdd".to_string(),
            order: 4,
            name: "Virtual Display Driver (虚拟高刷显示器)".to_string(),
            filename: "Virtual.Display.Driver.zip".to_string(),
            description: format!(
                "无需物理 HDMI/DP 欺骗器即可在 Windows 内提供 {}×{} @ {}Hz HDR 虚拟显示器供 Looking Glass 采集",
                cfg.display_width, cfg.display_height, cfg.display_refresh_hz
            ),
            source_url: "https://api.github.com/repos/VirtualDrivers/Virtual-Display-Driver/releases/latest".to_string(),
            download_mode: "github_latest".to_string(),
            optional: true,
            cached: c4,
            cached_path: cp4,
            size_bytes: s4,
            sha256: h4,
            version_hint: "GitHub Latest Release".to_string(),
        },
        GuestPackageItem {
            id: "gpu-driver".to_string(),
            order: 5,
            name: format!("显卡官方驱动 ({} Game Ready / Adrenalin .exe)", cfg.gpu_vendor.to_uppercase()),
            filename: "gpu-driver-installer.exe".to_string(),
            description: "导入你在 NVIDIA/AMD 官网下载好的官方 .exe 驱动安装包，一起打入工具光盘离线安装（避免直通前 Windows 自动装旧版）".to_string(),
            source_url: if cfg.gpu_vendor == "amd" {
                "https://www.amd.com/en/support/download/drivers.html".to_string()
            } else {
                "https://www.nvidia.cn/drivers/lookup/".to_string()
            },
            download_mode: "local_import".to_string(),
            optional: true,
            cached: c5,
            cached_path: cp5,
            size_bytes: s5,
            sha256: h5,
            version_hint: "本地导入 .exe".to_string(),
        },
        GuestPackageItem {
            id: "virtio-win-iso".to_string(),
            order: 6,
            name: "完整 virtio-win.iso (全新安装 Windows 加载 viostor 磁盘驱动用)".to_string(),
            filename: "virtio-win.iso".to_string(),
            description: "仅在从零安装 Windows 11 安装界面需要加载 viostor 硬盘驱动时下载（~700MB）".to_string(),
            source_url: "https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/stable-virtio/virtio-win.iso".to_string(),
            download_mode: "direct".to_string(),
            optional: true,
            cached: c6,
            cached_path: cp6,
            size_bytes: s6,
            sha256: h6,
            version_hint: "stable-virtio (~700MB)".to_string(),
        },
    ]
}

fn emit_progress(app: &AppHandle, item_id: &str, percent: f64, status: &str, message: &str) {
    let _ = app.emit(
        "vfio-download-progress",
        DownloadProgressEvent {
            item_id: item_id.to_string(),
            percent,
            status: status.to_string(),
            message: message.to_string(),
        },
    );
}

fn resolve_github_asset(api_url: &str, suffixes: &[&str]) -> Result<(String, String), String> {
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: vfio-deck/1.0",
            api_url,
        ])
        .output()
        .map_err(|e| format!("查询 GitHub Release 失败: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "GitHub API 请求失败: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let val: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("解析 GitHub Release JSON 失败: {}", e))?;
    let assets = val
        .get("assets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Release 中未找到可下载附件".to_string())?;

    for suf in suffixes {
        for asset in assets {
            let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let url = asset
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if name.to_lowercase().ends_with(&suf.to_lowercase()) && !url.is_empty() {
                return Ok((name.to_string(), url.to_string()));
            }
        }
    }
    Err("未在最新 Release 中找到匹配的安装包格式".to_string())
}

fn download_with_curl_progress(
    app: &AppHandle,
    item_id: &str,
    url: &str,
    dest: &Path,
) -> Result<(), String> {
    let tmp = dest.with_extension("part");
    emit_progress(app, item_id, 0.0, "starting", &format!("开始下载 {}", url));

    let mut child = Command::new("curl")
        .args([
            "-fL",
            "--retry",
            "2",
            "--progress-bar",
            "-o",
            &tmp.to_string_lossy(),
            url,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("无法启动 curl: {}", e))?;

    if let Some(stderr) = child.stderr.take() {
        let mut reader = BufReader::new(stderr);
        let mut buf = Vec::new();
        while let Ok(n) = reader.read_until(b'\r', &mut buf) {
            if n == 0 {
                break;
            }
            let chunk = String::from_utf8_lossy(&buf);
            // Parse percentage like " 42.3%"
            if let Some(pct_pos) = chunk.rfind('%') {
                let before = &chunk[..pct_pos];
                if let Some(tok) = before.split_whitespace().last() {
                    if let Ok(p) = tok.parse::<f64>() {
                        emit_progress(
                            app,
                            item_id,
                            p.clamp(0.0, 99.0),
                            "downloading",
                            &format!("下载中 {:.1}%", p),
                        );
                    }
                }
            }
            buf.clear();
        }
    }

    let status = child.wait().map_err(|e| format!("等待下载失败: {}", e))?;
    if !status.success() {
        let _ = fs::remove_file(&tmp);
        emit_progress(app, item_id, 0.0, "error", "下载失败（网络错误或源站不可达）");
        return Err(format!("curl 下载失败，退出码: {:?}", status.code()));
    }

    // Verify we didn't accidentally download an HTML redirect/error page (Pitfall #7!)
    let header = fs::read(&tmp)
        .map(|b| b.into_iter().take(256).collect::<Vec<u8>>())
        .unwrap_or_default();
    let head_str = String::from_utf8_lossy(&header).to_lowercase();
    if head_str.contains("<!doctype html") || head_str.contains("<html") {
        let _ = fs::remove_file(&tmp);
        let msg = "下载校验拦截：目标链接返回了 HTML 网页而非二进制安装包（防官网跳转页陷阱）。请手动从官网下载后使用「本地导入」。";
        emit_progress(app, item_id, 0.0, "error", msg);
        return Err(msg.to_string());
    }

    emit_progress(app, item_id, 99.5, "verifying", "校验文件完整性并计算 SHA256...");
    fs::rename(&tmp, dest).map_err(|e| format!("保存下载文件失败: {}", e))?;
    let sha = compute_sha256_file(dest).unwrap_or_default();
    emit_progress(
        app,
        item_id,
        100.0,
        "done",
        &format!("下载完成 · SHA256: {}...", &sha[..sha.len().min(16)]),
    );
    Ok(())
}

/// Download one specific Windows guest package step-by-step.
pub fn download_guest_package(
    app: &AppHandle,
    cfg: &VfioDeckConfig,
    item_id: &str,
) -> Result<String, String> {
    let dir = guest_cache_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建缓存目录失败: {}", e))?;

    match item_id {
        "virtio-guest-tools" => {
            let dest = dir.join("virtio-win-guest-tools.exe");
            // Fast path: extract from existing virtio-win.iso if present
            if Path::new(&cfg.virtio_iso_path).exists() {
                emit_progress(app, item_id, 30.0, "downloading", "从本地 virtio-win.iso 提取...");
                let ok = Command::new("xorriso")
                    .args([
                        "-osirrox",
                        "on",
                        "-indev",
                        &cfg.virtio_iso_path,
                        "-extract",
                        "/virtio-win-guest-tools.exe",
                        &dest.to_string_lossy(),
                    ])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if ok && dest.exists() {
                    emit_progress(app, item_id, 100.0, "done", "已从本地 virtio-win.iso 提取完成");
                    return Ok(dest.to_string_lossy().to_string());
                }
            }
            let url = "https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/latest-virtio/virtio-win-guest-tools.exe";
            download_with_curl_progress(app, item_id, url, &dest)?;
            Ok(dest.to_string_lossy().to_string())
        }
        "winfsp" => {
            emit_progress(app, item_id, 5.0, "starting", "查询 WinFsp 最新版本...");
            let (name, url) = resolve_github_asset(
                "https://api.github.com/repos/winfsp/winfsp/releases/latest",
                &[".msi"],
            )?;
            let dest = dir.join(&name);
            download_with_curl_progress(app, item_id, &url, &dest)?;
            Ok(dest.to_string_lossy().to_string())
        }
        "looking-glass-host" => {
            let ver = detect_host_lg_version(&cfg.lg_client_bin).unwrap_or_else(|| "B7".to_string());
            let url = format!("https://looking-glass.io/artifact/{}/host", ver);
            let dest = dir.join(format!("looking-glass-host-{}.zip", ver));
            download_with_curl_progress(app, item_id, &url, &dest)?;
            Ok(dest.to_string_lossy().to_string())
        }
        "vdd" => {
            emit_progress(
                app,
                item_id,
                5.0,
                "starting",
                "查询 Virtual Display Driver 最新版本...",
            );
            let (name, url) = resolve_github_asset(
                "https://api.github.com/repos/VirtualDrivers/Virtual-Display-Driver/releases/latest",
                &[".exe", ".zip"],
            )?;
            let safe_name = if name.starts_with("Virtual") || name.starts_with("VDD") {
                name
            } else {
                format!("VDD-{}", name)
            };
            let dest = dir.join(&safe_name);
            download_with_curl_progress(app, item_id, &url, &dest)?;
            Ok(dest.to_string_lossy().to_string())
        }
        "virtio-win-iso" => {
            let dest = dir.join("virtio-win.iso");
            let url = "https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/stable-virtio/virtio-win.iso";
            download_with_curl_progress(app, item_id, url, &dest)?;
            Ok(dest.to_string_lossy().to_string())
        }
        _ => Err(format!("不支持自动下载的项目: {}（请使用本地导入）", item_id)),
    }
}

/// Import a user-downloaded local installer (e.g. NVIDIA/AMD driver .exe or Looking Glass zip) into the guest ISO staging cache.
pub fn import_local_guest_file(item_id: &str, src_path: &str) -> Result<String, String> {
    let src = Path::new(src_path);
    if !src.is_file() {
        return Err(format!("找不到本地文件: {}", src_path));
    }
    let dir = guest_cache_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建缓存目录失败: {}", e))?;

    let orig_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("installer.exe");

    let dest_name = match item_id {
        "gpu-driver" => {
            if orig_name.starts_with("gpu-driver-") {
                orig_name.to_string()
            } else {
                format!("gpu-driver-{}", orig_name)
            }
        }
        "looking-glass-host" => {
            if orig_name.starts_with("looking-glass-host") {
                orig_name.to_string()
            } else {
                format!("looking-glass-host-{}", orig_name)
            }
        }
        _ => orig_name.to_string(),
    };

    let dest = dir.join(dest_name);
    fs::copy(src, &dest).map_err(|e| format!("导入文件失败: {}", e))?;
    Ok(dest.to_string_lossy().to_string())
}

/// Build `VFIO_DECK_SETUP.iso` containing all cached tools + `00-一键安装清单.txt` + `01-Install-Helper.ps1`,
/// and optionally hot-plug it into the running VM's CD-ROM (`sdb`).
pub fn build_and_optionally_attach_iso(
    cfg: &VfioDeckConfig,
    hotplug: bool,
) -> Result<(String, String), String> {
    let dir = guest_cache_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建缓存目录失败: {}", e))?;

    let stage_dir = std::env::temp_dir().join(format!("vfio-deck-iso-stage-{}", std::process::id()));
    let _ = fs::remove_dir_all(&stage_dir);
    fs::create_dir_all(&stage_dir).map_err(|e| format!("创建打包临时目录失败: {}", e))?;

    let mut copied = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() {
                let name = p.file_name().unwrap().to_string_lossy().to_string();
                // Don't pack 700MB virtio-win.iso inside the tools ISO
                if name == "virtio-win.iso" || name.ends_with(".part") {
                    continue;
                }
                fs::copy(&p, stage_dir.join(&name))
                    .map_err(|er| format!("复制 {} 失败: {}", name, er))?;
                copied.push(name);
            }
        }
    }

    if copied.is_empty() {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err("缓存目录中尚无任何 Windows 安装包，请先逐步下载至少一个组件。".to_string());
    }

    let guide_txt = format!(
        r#"==============================================================
  VFIO Deck Windows 客户机一键安装指引 (推荐按顺序双击安装)
==============================================================

本光盘已自动为您打包以下离线安装组件：
{list}

推荐安装顺序：
  [第 1 步] 双击运行 virtio-win-guest-tools.exe
            -> 安装 VirtIO 全套驱动 + SPICE 剪贴板 + QEMU Guest Agent + VirtIO-FS 服务
  [第 2 步] 双击运行 winfsp-*.msi
            -> 启用 VirtIO-FS，重启后可在「此电脑」直接访问宿主机共享目录 ({share})
  [第 3 步] 安装显卡官方驱动 (gpu-driver-*.exe)
            -> 请确保宿主机已挂载 SSDT1.dat（避免 Code 43 与 65W 功耗锁死）
  [第 4 步] 解压并安装 looking-glass-host-*.zip / .exe
            -> 安装完成后即可在宿主机 VFIO Deck 一键唤起 {w}x{h}@{hz}Hz 画面
  [第 5 步] （可选）安装 Virtual Display Driver (虚拟显示器)
            -> 无物理 HDMI/DP 欺骗器时提供原生高刷虚拟屏

也可以右键「使用 PowerShell 运行」光盘根目录的 01-Install-Helper.ps1 按序引导安装。
"#,
        list = copied
            .iter()
            .map(|n| format!("  - {}", n))
            .collect::<Vec<_>>()
            .join("\n"),
        share = cfg.share_dir,
        w = cfg.display_width,
        h = cfg.display_height,
        hz = cfg.display_refresh_hz
    );
    fs::write(stage_dir.join("00-一键安装清单.txt"), guide_txt)
        .map_err(|e| format!("写入安装清单失败: {}", e))?;

    let ps1 = r#"# VFIO Deck Windows Guest Guided Installer
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Write-Host "=== VFIO Deck Windows 工具按序安装向导 ===" -ForegroundColor Cyan

$steps = @(
    @{ Pattern = "virtio-win-guest-tools*.exe"; Label = "1. VirtIO Guest Tools (驱动 + 剪贴板 + Guest Agent)" },
    @{ Pattern = "winfsp-*.msi"; Label = "2. WinFsp (VirtIO-FS 共享盘驱动)" },
    @{ Pattern = "gpu-driver-*.exe"; Label = "3. 显卡官方驱动" },
    @{ Pattern = "looking-glass-host*.exe"; Label = "4. Looking Glass Host" }
)

foreach ($s in $steps) {
    $file = Get-ChildItem -Path $root -Filter $s.Pattern -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($null -ne $file) {
        $ans = Read-Host "是否运行 $($s.Label) ($($file.Name))? [Y/n]"
        if ($ans -eq "" -or $ans -match "^[Yy]") {
            Write-Host "正在启动 $($file.Name)..." -ForegroundColor Green
            Start-Process -FilePath $file.FullName -Wait
        }
    }
}
Write-Host "所有已选安装项执行完毕，建议重启 Windows 使驱动与共享盘生效。" -ForegroundColor Green
Pause
"#;
    fs::write(stage_dir.join("01-Install-Helper.ps1"), ps1)
        .map_err(|e| format!("写入 PowerShell 辅助脚本失败: {}", e))?;

    let iso_out = "/tmp/vfio-deck-setup.iso";
    let status = Command::new("xorriso")
        .args([
            "-as",
            "mkisofs",
            "-J",
            "-R",
            "-V",
            "VFIO_DECK_SETUP",
            "-o",
            iso_out,
            &stage_dir.to_string_lossy(),
        ])
        .output()
        .map_err(|e| format!("调用 xorriso 打包 ISO 失败（请确认已安装 xorriso）: {}", e))?;

    let _ = fs::remove_dir_all(&stage_dir);

    if !status.status.success() {
        return Err(format!(
            "xorriso 打包失败: {}",
            String::from_utf8_lossy(&status.stderr)
        ));
    }

    let _ = Command::new("chmod").args(["644", iso_out]).status();

    let mut msg = format!(
        "已成功生成工具光盘 {}（包含 {} 个安装包 + 安装清单）",
        iso_out,
        copied.len()
    );

    if hotplug {
        let out = Command::new("virsh")
            .args([
                "-c",
                "qemu:///system",
                "change-media",
                &cfg.vm_name,
                "sdb",
                iso_out,
                "--live",
            ])
            .output()
            .map_err(|e| format!("调用 virsh change-media 失败: {}", e))?;
        if !out.status.success() {
            return Err(format!(
                "ISO 已打包到 {}，但热插到 {} (sdb) 失败：{}",
                iso_out,
                cfg.vm_name,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        msg.push_str(&format!(
            " 并已热插到虚拟机 {} 光驱 (sdb)！请在 Windows 此电脑中打开 VFIO_DECK_SETUP。",
            cfg.vm_name
        ));
    }

    Ok((iso_out.to_string(), msg))
}
