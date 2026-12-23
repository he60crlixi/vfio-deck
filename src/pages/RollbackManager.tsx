import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { History, Loader2, RefreshCw, RotateCcw, ShieldCheck } from "lucide-react";
import type { ActionResult, TransactionSnapshot } from "../types";

interface Props {
  appendLog: (level: string, line: string) => void;
  refreshStatus: () => void;
}

export default function RollbackManager({ appendLog, refreshStatus }: Props) {
  const [snapshots, setSnapshots] = useState<TransactionSnapshot[]>([]);
  const [loading, setLoading] = useState(false);
  const [restoringId, setRestoringId] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const list = await invoke<TransactionSnapshot[]>("list_snapshots_cmd");
      setSnapshots(list);
    } catch (e) {
      appendLog("err", `加载回滚快照失败: ${String(e)}`);
    } finally {
      setLoading(false);
    }
  }, [appendLog]);

  useEffect(() => {
    load();
  }, [load]);

  const handleRestore = async (snap: TransactionSnapshot) => {
    setRestoringId(snap.id);
    try {
      const res = await invoke<ActionResult>("restore_snapshot_cmd", {
        snapshotId: snap.id,
      });
      if (res.ok) {
        appendLog("ok", `快照 ${snap.id} 已成功回滚！`);
      } else {
        appendLog("err", `回滚失败: ${res.message}`);
      }
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setRestoringId(null);
      refreshStatus();
    }
  };

  return (
    <div className="page-stack">
      <div className="panel-card">
        <div className="panel-head">
          <div>
            <div className="panel-title">
              <History size={16} className="text-cyan" /> 系统修改快照与一键回滚
            </div>
            <div className="panel-sub">
              每次修改系统配置（qemu.conf / kvmfr / udev / sudoers / vfio-vm / SSDT / Libvirt XML）前，VFIO
              Deck 都会在 <code>~/.local/share/vfio-deck/backups/</code> 自动创建完整快照。
            </div>
          </div>
          <button className="tool-btn" onClick={load} disabled={loading}>
            <RefreshCw size={14} className={loading ? "spin" : ""} /> 刷新快照
          </button>
        </div>

        {snapshots.length === 0 ? (
          <div className="empty-box">
            <ShieldCheck size={28} className="text-emerald" />
            <div>当前暂无系统修改快照。当你在向导中执行任何部署操作时，备份将自动出现在这里。</div>
          </div>
        ) : (
          <div className="snapshot-list">
            {snapshots.map((snap) => (
              <div key={snap.id} className="snapshot-item">
                <div className="snapshot-top">
                  <div>
                    <div className="snapshot-title">
                      <span className="badge info">{snap.action}</span>
                      <span>{snap.description}</span>
                    </div>
                    <div className="snapshot-meta">
                      快照 ID: <code>{snap.id}</code> · 创建时间: {snap.createdAt} · 涉及{" "}
                      {snap.files.length} 个文件
                    </div>
                  </div>
                  <button
                    className="tool-btn warn-solid"
                    disabled={restoringId !== null}
                    onClick={() => handleRestore(snap)}
                  >
                    {restoringId === snap.id ? (
                      <Loader2 size={14} className="spin" />
                    ) : (
                      <RotateCcw size={14} />
                    )}
                    一键回滚到此快照
                  </button>
                </div>
                <div className="snapshot-files">
                  {snap.files.map((f) => (
                    <div key={f.originalPath} className="snapshot-file-chip">
                      <span className={`badge ${f.existed ? "muted" : "warn"}`}>
                        {f.existed ? "还原原文件" : "删除新建文件"}
                      </span>
                      <code>{f.originalPath}</code>
                    </div>
                  ))}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
