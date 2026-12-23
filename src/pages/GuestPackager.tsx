import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  CheckCircle2,
  Disc,
  Download,
  ExternalLink,
  FolderInput,
  Loader2,
  RefreshCw,
  Trash2,
} from "lucide-react";
import type { ActionResult, DownloadProgressEvent, GuestPackageItem, SystemStatus } from "../types";

interface Props {
  status: SystemStatus | null;
  appendLog: (level: string, line: string) => void;
  embedded?: boolean;
}

function formatBytes(bytes: number | null): string {
  if (!bytes) return "";
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
  if (bytes >= 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024).toFixed(0)} KB`;
}

export default function GuestPackager({ status, appendLog, embedded }: Props) {
  const [items, setItems] = useState<GuestPackageItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [downloadingId, setDownloadingId] = useState<string | null>(null);
  const [progressMap, setProgressMap] = useState<Record<string, DownloadProgressEvent>>({});
  const [packing, setPacking] = useState(false);
  const [manualPathFor, setManualPathFor] = useState<string | null>(null);
  const [manualPath, setManualPath] = useState("");

  const loadList = useCallback(async () => {
    setLoading(true);
    try {
      const res = await invoke<GuestPackageItem[]>("list_guest_packages_cmd");
      setItems(res);
    } catch (e) {
      appendLog("err", `加载 Windows 工具清单失败: ${String(e)}`);
    } finally {
      setLoading(false);
    }
  }, [appendLog]);

  useEffect(() => {
    loadList();
    const unlisten = listen<DownloadProgressEvent>("vfio-download-progress", (ev) => {
      setProgressMap((prev) => ({ ...prev, [ev.payload.itemId]: ev.payload }));
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, [loadList]);

  const handleDownload = async (item: GuestPackageItem) => {
    setDownloadingId(item.id);
    try {
      await invoke<ActionResult>("download_guest_package_cmd", { itemId: item.id });
      await loadList();
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setDownloadingId(null);
    }
  };

  const handleDownloadAllRequired = async () => {
    const targets = items.filter(
      (i) => !i.cached && i.downloadMode !== "local_import" && i.id !== "virtio-win-iso"
    );
    if (targets.length === 0) {
      appendLog("ok", "所有核心 Windows 组件均已下载缓存！");
      return;
    }
    for (const item of targets) {
      setDownloadingId(item.id);
      try {
        await invoke<ActionResult>("download_guest_package_cmd", { itemId: item.id });
      } catch (e) {
        appendLog("warn", `${item.name} 下载跳过/失败: ${String(e)}`);
      }
      await loadList();
    }
    setDownloadingId(null);
  };

  const handlePickAndImport = async (item: GuestPackageItem) => {
    try {
      const picked = await invoke<string | null>("pick_local_file", {
        title: `选择 ${item.name} 安装包`,
        filter: "*.exe *.msi *.zip *.iso",
      });
      if (!picked) return;
      await invoke<ActionResult>("import_guest_file_cmd", {
        itemId: item.id,
        srcPath: picked,
      });
      await loadList();
    } catch {
      // Fallback to inline path input if kdialog/zenity unavailable
      setManualPathFor(item.id);
      setManualPath("");
    }
  };

  const handleManualImportSubmit = async (itemId: string) => {
    if (!manualPath.trim()) return;
    try {
      await invoke<ActionResult>("import_guest_file_cmd", {
        itemId,
        srcPath: manualPath.trim(),
      });
      setManualPathFor(null);
      setManualPath("");
      await loadList();
    } catch (e) {
      appendLog("err", String(e));
    }
  };

  const handleDeleteCache = async (path: string) => {
    try {
      await invoke<ActionResult>("delete_guest_cache_file", { path });
      await loadList();
    } catch (e) {
      appendLog("err", String(e));
    }
  };

  const handleBuildIso = async (hotplug: boolean) => {
    setPacking(true);
    try {
      await invoke<ActionResult>("build_guest_iso_cmd", { hotplug });
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setPacking(false);
    }
  };

  const cachedCount = items.filter((i) => i.cached && i.id !== "virtio-win-iso").length;

  return (
    <div className="page-stack">
      <div className="panel-card">
        <div className="panel-head">
          <div>
            <div className="panel-title">
              <Disc size={16} className="text-cyan" /> Windows 客户机软件分步下载 &amp; 工具光盘打包中心
            </div>
            <div className="panel-sub">
              在宿主机侧按步骤下载并校验 SHA256（自动拦截 HTML 跳转页错误并匹配 Looking Glass
              版本），一键打包成 <code>VFIO_DECK_SETUP.iso</code>（附 <code>00-一键安装清单.txt</code> 与
              PowerShell 辅助脚本）热插到 Windows 光驱。
            </div>
          </div>
          <div className="btn-row">
            <button
              className="tool-btn"
              onClick={loadList}
              disabled={loading || downloadingId !== null}
            >
              <RefreshCw size={14} className={loading ? "spin" : ""} /> 刷新状态
            </button>
            <button
              className="tool-btn primary-solid"
              disabled={downloadingId !== null}
              onClick={handleDownloadAllRequired}
            >
              <Download size={14} /> 按序一键下载核心组件
            </button>
          </div>
        </div>

        <div className="pkg-list">
          {items.map((item) => {
            const prog = progressMap[item.id];
            const isDown = downloadingId === item.id;
            return (
              <div key={item.id} className={`pkg-item ${item.cached ? "cached" : ""}`}>
                <div className="pkg-top">
                  <div className="pkg-title-group">
                    <span className="step-num">{item.order}</span>
                    <div>
                      <div className="pkg-name">
                        {item.name}
                        {item.optional ? (
                          <span className="badge muted">可选</span>
                        ) : (
                          <span className="badge info">核心</span>
                        )}
                        {item.cached && (
                          <span className="badge ok">
                            <CheckCircle2 size={11} /> 已缓存 {formatBytes(item.sizeBytes)}
                          </span>
                        )}
                      </div>
                      <div className="pkg-desc">{item.description}</div>
                      <div className="pkg-meta">
                        <span>来源: {item.versionHint}</span>
                        {item.sha256 && (
                          <span>
                            SHA256: <code>{item.sha256.slice(0, 18)}…</code>
                          </span>
                        )}
                      </div>
                    </div>
                  </div>

                  <div className="pkg-actions">
                    {item.downloadMode !== "local_import" && (
                      <button
                        className="mini-btn ok"
                        disabled={downloadingId !== null}
                        onClick={() => handleDownload(item)}
                      >
                        {isDown ? <Loader2 size={12} className="spin" /> : <Download size={12} />}
                        {item.cached ? "重新下载" : "一步下载"}
                      </button>
                    )}
                    <button
                      className="mini-btn"
                      disabled={downloadingId !== null}
                      onClick={() => handlePickAndImport(item)}
                      title="导入本机已下载的 .exe / .msi / .zip 文件"
                    >
                      <FolderInput size={12} /> 本地导入
                    </button>
                    <button
                      className="mini-btn"
                      onClick={() =>
                        invoke("open_external_url", { url: item.sourceUrl }).catch(() => {})
                      }
                      title="在浏览器中打开官方下载页"
                    >
                      <ExternalLink size={12} /> 官网
                    </button>
                    {item.cached && item.cachedPath && item.id !== "virtio-win-iso" && (
                      <button
                        className="mini-btn danger"
                        onClick={() => handleDeleteCache(item.cachedPath!)}
                        title="清理此缓存文件"
                      >
                        <Trash2 size={12} />
                      </button>
                    )}
                  </div>
                </div>

                {prog && (isDown || prog.status === "error" || prog.status === "done") && (
                  <div className="progress-wrap">
                    <div className="progress-bar-bg">
                      <div
                        className={`progress-bar-fill ${prog.status}`}
                        style={{ width: `${Math.min(100, Math.max(2, prog.percent))}%` }}
                      />
                    </div>
                    <div className="progress-text">{prog.message}</div>
                  </div>
                )}

                {manualPathFor === item.id && (
                  <div className="inline-input-row">
                    <input
                      className="text-input"
                      placeholder="输入本地安装包绝对路径，例如 /home/user/Downloads/572.xx-notebook-win11.exe"
                      value={manualPath}
                      onChange={(e) => setManualPath(e.target.value)}
                    />
                    <button
                      className="mini-btn ok"
                      onClick={() => handleManualImportSubmit(item.id)}
                    >
                      确认导入
                    </button>
                    <button className="mini-btn" onClick={() => setManualPathFor(null)}>
                      取消
                    </button>
                  </div>
                )}
              </div>
            );
          })}
        </div>

        <div className="panel-footer">
          <div className="footer-note">
            当前已有 <strong>{cachedCount}</strong> 个组件准备就绪，将打包至{" "}
            <code>/tmp/vfio-deck-setup.iso</code>
          </div>
          <div className="btn-row">
            <button
              className="tool-btn"
              disabled={packing || cachedCount === 0}
              onClick={() => handleBuildIso(false)}
            >
              {packing ? <Loader2 size={14} className="spin" /> : <Disc size={14} />}
              仅生成工具 ISO
            </button>
            <button
              className="tool-btn primary-solid"
              disabled={packing || cachedCount === 0 || !status?.vmRunning}
              title={!status?.vmRunning ? "请先启动 Windows VM 再热插光盘" : "打包并实时热插进 sdb 光驱"}
              onClick={() => handleBuildIso(true)}
            >
              {packing ? <Loader2 size={14} className="spin" /> : <Disc size={14} />}
              打包并热插到 {status?.vmName ?? "VM"} 光驱
            </button>
          </div>
        </div>
      </div>

      {!embedded && (
        <div className="tip-card">
          <strong>Windows 内安装顺序提示：</strong>
          1. <code>virtio-win-guest-tools.exe</code>（驱动 + 剪贴板 + Guest Agent） → 2.{" "}
          <code>winfsp-*.msi</code>（共享盘 Z:） → 3. 显卡官方驱动（装完请确保宿主机已部署{" "}
          <code>SSDT1.dat</code> 解锁满血功耗与消除 Code 43） → 4.{" "}
          <code>looking-glass-host</code> → 5. Virtual Display Driver（无物理欺骗器时）。
        </div>
      )}
    </div>
  );
}
