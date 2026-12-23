use crate::config::data_dir;
use chrono::Local;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotFileEntry {
    pub original_path: String,
    pub backup_rel_path: String,
    pub existed: bool,
    pub sha256: Option<String>,
    pub requires_root: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TransactionSnapshot {
    pub id: String,
    pub created_at: String,
    pub action: String,
    pub description: String,
    pub files: Vec<SnapshotFileEntry>,
}

pub fn backups_root() -> PathBuf {
    data_dir().join("backups")
}

pub fn compute_sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn compute_sha256_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("读取文件失败 {}: {}", path.display(), e))?;
    Ok(compute_sha256_bytes(&bytes))
}

/// Snapshot a set of target files before modifying them.
/// Files that do not yet exist are still recorded with `existed = false` so rollback can cleanly remove them.
pub fn create_snapshot(
    action: &str,
    description: &str,
    target_paths: &[&str],
) -> Result<TransactionSnapshot, String> {
    let now = Local::now();
    let id = format!(
        "{}-{}",
        now.format("%Y%m%d-%H%M%S"),
        action
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect::<String>()
    );
    let snap_dir = backups_root().join(&id);
    let files_dir = snap_dir.join("files");
    fs::create_dir_all(&files_dir).map_err(|e| format!("创建快照目录失败: {}", e))?;

    let mut entries = Vec::new();
    for (idx, orig) in target_paths.iter().enumerate() {
        let p = Path::new(orig);
        let requires_root = !orig.starts_with(
            &std::env::var("HOME").unwrap_or_else(|_| "/home/user".to_string()),
        );
        let rel = format!("files/{:02}_{}", idx, p.file_name().and_then(|n| n.to_str()).unwrap_or("file"));
        if p.exists() {
            match fs::read(p) {
                Ok(bytes) => {
                    let hash = compute_sha256_bytes(&bytes);
                    fs::write(snap_dir.join(&rel), &bytes)
                        .map_err(|e| format!("写入备份文件失败: {}", e))?;
                    entries.push(SnapshotFileEntry {
                        original_path: orig.to_string(),
                        backup_rel_path: rel,
                        existed: true,
                        sha256: Some(hash),
                        requires_root,
                    });
                }
                Err(_) => {
                    // File exists but might be root-only readable (e.g. /etc/sudoers.d/vfio-vm)
                    entries.push(SnapshotFileEntry {
                        original_path: orig.to_string(),
                        backup_rel_path: rel,
                        existed: true,
                        sha256: None,
                        requires_root: true,
                    });
                }
            }
        } else {
            entries.push(SnapshotFileEntry {
                original_path: orig.to_string(),
                backup_rel_path: rel,
                existed: false,
                sha256: None,
                requires_root,
            });
        }
    }

    let snapshot = TransactionSnapshot {
        id: id.clone(),
        created_at: now.format("%Y-%m-%d %H:%M:%S").to_string(),
        action: action.to_string(),
        description: description.to_string(),
        files: entries,
    };

    let manifest =
        serde_json::to_string_pretty(&snapshot).map_err(|e| format!("序列化快照清单失败: {}", e))?;
    fs::write(snap_dir.join("manifest.json"), manifest)
        .map_err(|e| format!("保存快照清单失败: {}", e))?;

    Ok(snapshot)
}

pub fn list_snapshots() -> Vec<TransactionSnapshot> {
    let root = backups_root();
    let mut out = Vec::new();
    if let Ok(read_dir) = fs::read_dir(&root) {
        for entry in read_dir.flatten() {
            let manifest_path = entry.path().join("manifest.json");
            if let Ok(raw) = fs::read_to_string(&manifest_path) {
                if let Ok(snap) = serde_json::from_str::<TransactionSnapshot>(&raw) {
                    out.push(snap);
                }
            }
        }
    }
    out.sort_by(|a, b| b.id.cmp(&a.id));
    out
}

pub fn load_snapshot(snapshot_id: &str) -> Result<(PathBuf, TransactionSnapshot), String> {
    if snapshot_id.contains("..") || snapshot_id.contains('/') {
        return Err("非法的快照 ID".to_string());
    }
    let dir = backups_root().join(snapshot_id);
    let raw = fs::read_to_string(dir.join("manifest.json"))
        .map_err(|e| format!("找不到快照 {}: {}", snapshot_id, e))?;
    let snap = serde_json::from_str::<TransactionSnapshot>(&raw)
        .map_err(|e| format!("解析快照清单失败: {}", e))?;
    Ok((dir, snap))
}

/// Build a shell script to restore all files recorded in a snapshot.
pub fn build_restore_script(snapshot_id: &str) -> Result<(bool, String), String> {
    let (dir, snap) = load_snapshot(snapshot_id)?;
    let mut needs_root = false;
    let mut script = String::from("#!/usr/bin/env bash\nset -euo pipefail\n");
    script.push_str(&format!(
        "echo '[rollback] 正在恢复快照: {} ({})'\n",
        snap.id, snap.description
    ));

    for f in &snap.files {
        if f.requires_root {
            needs_root = true;
        }
        let orig = shell_quote(&f.original_path);
        if f.existed {
            let bak = dir.join(&f.backup_rel_path);
            if bak.exists() {
                let bak_q = shell_quote(&bak.to_string_lossy());
                script.push_str(&format!(
                    "mkdir -p \"$(dirname {orig})\"\ncp -f {bak} {orig}\necho '[OK] 已还原 {orig}'\n",
                    orig = orig,
                    bak = bak_q
                ));
            } else {
                script.push_str(&format!(
                    "echo '[WARN] 跳过无备份副本的受限文件: {orig}'\n",
                    orig = orig
                ));
            }
        } else {
            script.push_str(&format!(
                "if [[ -e {orig} ]]; then rm -f {orig}; echo '[OK] 已移除新增文件 {orig}'; fi\n",
                orig = orig
            ));
        }
    }
    script.push_str("systemctl daemon-reload 2>/dev/null || true\n");
    script.push_str("echo '[OK] 快照回滚完成'\n");
    Ok((needs_root, script))
}

pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

/// Generate a concise unified-like diff preview between old content and new content.
pub fn render_simple_diff(path: &str, old_text: Option<&str>, new_text: &str) -> String {
    let mut out = String::new();
    match old_text {
        None => {
            out.push_str(&format!("--- /dev/null\n+++ {} (新建)\n", path));
            for line in new_text.lines().take(120) {
                out.push_str("+ ");
                out.push_str(line);
                out.push('\n');
            }
            let total = new_text.lines().count();
            if total > 120 {
                out.push_str(&format!("... (共 {} 行，已省略剩余预览)\n", total));
            }
        }
        Some(old) => {
            if old == new_text {
                return format!("=== {} (无变更) ===", path);
            }
            out.push_str(&format!("--- {} (当前)\n+++ {} (变更后)\n", path, path));
            let old_lines: Vec<&str> = old.lines().collect();
            let new_lines: Vec<&str> = new_text.lines().collect();
            let max_len = old_lines.len().max(new_lines.len());
            let mut shown = 0usize;
            for i in 0..max_len {
                let o = old_lines.get(i).copied();
                let n = new_lines.get(i).copied();
                if o != n {
                    if let Some(ol) = o {
                        out.push_str(&format!("- {:>4} | {}\n", i + 1, ol));
                        shown += 1;
                    }
                    if let Some(nl) = n {
                        out.push_str(&format!("+ {:>4} | {}\n", i + 1, nl));
                        shown += 1;
                    }
                    if shown > 120 {
                        out.push_str("... (差异较多，已截断预览)\n");
                        break;
                    }
                }
            }
        }
    }
    out
}
