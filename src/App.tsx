import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  Cpu,
  Disc,
  FolderOpen,
  HardDrive,
  Loader2,
  Monitor,
  Network,
  Play,
  Power,
  RefreshCw,
  Shield,
  Square,
  Terminal,
  X,
  Zap,
} from "lucide-react";

interface SystemStatus {
  gpuPci: string;
  gpuDriver: string;
  gpuPower: string;
  audDriver: string;
  ebpfStatus: string;
  ebpfActive: boolean;
  libvirtdActive: boolean;
  vmName: string;
  vmState: string;
  vmRunning: boolean;
  lgRunning: boolean;
  hugepagesPages: number;
  hugepagesMib: number;
  kvmfrReady: boolean;
  dataMounted: boolean;
  dataSource: string;
  virbr0Active: boolean;
  daeActive: boolean;
  daeVirbr0Attached: boolean;
  shareDir: string;
  shareDirExists: boolean;
  busy: boolean;
}

interface LogItem {
  id: number;
  ts: string;
  level: string;
  line: string;
}

interface ActionResult {
  ok: boolean;
  code: number;
  message: string;
}

interface ConfirmDialogState {
  action: string;
  title: string;
  description: string;
  risk: "high" | "warn";
  confirmLabel: string;
}

interface GpuHolder {
  pid: number;
  comm: string;
  critical: boolean;
  cmd: string;
}

interface GpuHolderDialogState {
  mode: "start" | "start_no_lg" | "bind_vfio" | "inspect";
  holders: GpuHolder[];
  hasCritical: boolean;
  restoreEbpfOff?: boolean;
}

function nowTime() {
  return new Date().toTimeString().slice(0, 8);
}

export default function App() {
  const [status, setStatus] = useState<SystemStatus | null>(null);
  const [logs, setLogs] = useState<LogItem[]>([]);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [confirmForce, setConfirmForce] = useState(false);
  const [confirmDialog, setConfirmDialog] = useState<ConfirmDialogState | null>(null);
  const [gpuHolderDialog, setGpuHolderDialog] = useState<GpuHolderDialogState | null>(null);
  const logIdRef = useRef(1);
  const consoleEndRef = useRef<HTMLDivElement | null>(null);

  const appendLog = useCallback((level: string, line: string) => {
    setLogs((prev) => [
      ...prev.slice(-250),
      { id: logIdRef.current++, ts: nowTime(), level, line },
    ]);
  }, []);

  const refreshStatus = useCallback(async () => {
    try {
      const s = await invoke<SystemStatus>("get_system_status");
      setStatus(s);
      if (!s.busy) {
        setBusyAction((curr) => (curr && curr !== "lg" ? null : curr));
      }
    } catch (e) {
      appendLog("err", `读取状态失败: ${String(e)}`);
    }
  }, [appendLog]);

  useEffect(() => {
    refreshStatus();
    const timer = setInterval(refreshStatus, 2500);

    const unlistenLog = listen<{ level: string; line: string }>(
      "vfio-log",
      (event) => {
        appendLog(event.payload.level, event.payload.line);
      }
    );
    const unlistenRefresh = listen("vfio-status-refresh", () => {
      refreshStatus();
    });

    return () => {
      clearInterval(timer);
      unlistenLog.then((f) => f());
      unlistenRefresh.then((f) => f());
    };
  }, [appendLog, refreshStatus]);

  useEffect(() => {
    consoleEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [logs]);

  useEffect(() => {
    if (!confirmForce) return;
    const t = setTimeout(() => setConfirmForce(false), 4000);
    return () => clearTimeout(t);
  }, [confirmForce]);

  useEffect(() => {
    if (!confirmDialog) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setConfirmDialog(null);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [confirmDialog]);

  const runAction = async (action: string) => {
    setBusyAction(action);
    setConfirmForce(false);
    setConfirmDialog(null);
    setGpuHolderDialog(null);
    try {
      await invoke<ActionResult>("run_vfio_action", { action });
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setBusyAction(null);
      refreshStatus();
    }
  };

  const closeGpuHolderDialog = useCallback(
    (cancelledByUser: boolean) => {
      const dialog = gpuHolderDialog;
      setGpuHolderDialog(null);
      if (
        cancelledByUser &&
        dialog &&
        dialog.mode !== "inspect" &&
        !dialog.hasCritical
      ) {
        appendLog(
          "err",
          "已取消强制结束占卡进程，独显仍被其他进程占用，操作已失败中止。"
        );
        if (dialog.restoreEbpfOff) {
          invoke("run_vfio_action", { action: "ebpf_off" })
            .catch(() => {})
            .finally(() => refreshStatus());
        }
      }
    },
    [appendLog, gpuHolderDialog, refreshStatus]
  );

  useEffect(() => {
    if (!gpuHolderDialog) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") closeGpuHolderDialog(true);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [gpuHolderDialog, closeGpuHolderDialog]);

  const handleStartOrBind = async (
    mode: "start" | "start_no_lg" | "bind_vfio"
  ) => {
    if (status?.gpuDriver === "vfio-pci") {
      await runAction(mode);
      return;
    }
    const wasEbpfActive = Boolean(status?.ebpfActive);
    setBusyAction(mode);
    appendLog("info", "正在开启 eBPF 屏蔽并释放常规独显占用（nvidia-powerd / 桌面热插拔）...");
    try {
      const holders = await invoke<GpuHolder[]>("check_gpu_holders", {
        prepare: true,
      });
      if (holders.length === 0) {
        await runAction(mode);
        return;
      }
      setBusyAction(null);
      const hasCritical = holders.some((h) => h.critical);
      if (hasCritical) {
        const critNames = holders
          .filter((h) => h.critical)
          .map((h) => `${h.comm}(PID ${h.pid})`)
          .join(", ");
        appendLog(
          "err",
          `操作失败：开启 eBPF 屏蔽后仍有关键桌面/系统进程占用独显，禁止强制结束：${critNames}`
        );
        if (!wasEbpfActive) {
          invoke("run_vfio_action", { action: "ebpf_off" })
            .catch(() => {})
            .finally(() => refreshStatus());
        }
      }
      setGpuHolderDialog({
        mode,
        holders,
        hasCritical,
        restoreEbpfOff: !wasEbpfActive && !hasCritical,
      });
    } catch (e) {
      setBusyAction(null);
      appendLog("err", `检测独显占用失败: ${String(e)}`);
      refreshStatus();
    }
  };

  const handleInspectGpuHolders = async () => {
    try {
      const holders = await invoke<GpuHolder[]>("check_gpu_holders", {
        prepare: false,
      });
      if (holders.length === 0) {
        appendLog("ok", "当前无任何进程占用独显（可随时秒切 VFIO）");
        return;
      }
      const hasCritical = holders.some((h) => h.critical);
      setGpuHolderDialog({ mode: "inspect", holders, hasCritical });
    } catch (e) {
      appendLog("err", `检测独显占用失败: ${String(e)}`);
    }
  };

  const handleOpenShare = async () => {
    try {
      await invoke("open_share_folder");
      appendLog("ok", `已打开共享文件夹: ${status?.shareDir ?? "~/VMShare"}`);
    } catch (e) {
      appendLog("err", String(e));
    }
  };

  const handleAttachToolsIso = async () => {
    setBusyAction("iso");
    try {
      await invoke<ActionResult>("attach_tools_iso");
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setBusyAction(null);
      refreshStatus();
    }
  };

  const isBusy = Boolean(busyAction) || Boolean(status?.busy);
  const vmRunning = Boolean(status?.vmRunning);

  return (
    <div className="app-shell">
      {/* Header */}
      <header className="header">
        <div className="brand">
          <div className="brand-icon">
            <Cpu size={20} />
          </div>
          <div>
            <div className="brand-title">
              VFIO Deck
              <span className="brand-version">v0.1</span>
            </div>
            <div className="brand-sub">
              无重启显卡热切 &amp; Looking Glass 控制中心 · {status?.vmName ?? "win11-xlite"}
            </div>
          </div>
        </div>

        <div className="header-right">
          <div
            className={`status-pill ${
              isBusy ? "busy" : vmRunning ? "running" : "stopped"
            }`}
          >
            <span className={`dot ${isBusy || vmRunning ? "pulse" : ""}`} />
            {isBusy
              ? "正在执行操作..."
              : vmRunning
              ? "Windows VM 运行中"
              : "VM 已停止 · 零后台常驻"}
          </div>
          <button
            className="icon-btn"
            onClick={refreshStatus}
            title="立即刷新状态"
          >
            <RefreshCw size={15} className={isBusy ? "spin" : ""} />
          </button>
        </div>
      </header>

      {/* Primary Action Cards */}
      <section className="actions-grid">
        <button
          className="action-card start"
          disabled={isBusy || vmRunning}
          onClick={() => handleStartOrBind("start")}
        >
          <div className="action-icon">
            {busyAction === "start" ? (
              <Loader2 size={21} className="spin" />
            ) : (
              <Play size={21} />
            )}
          </div>
          <div>
            <div className="action-title">启动 Windows VM</div>
            <div className="action-desc">
              热切独显 · 启动网络与 dae · 弹出画面
            </div>
          </div>
        </button>

        <button
          className="action-card lg"
          disabled={!vmRunning && !status?.kvmfrReady}
          onClick={() => runAction("lg")}
        >
          <div className="action-icon">
            <Monitor size={21} />
          </div>
          <div>
            <div className="action-title">唤起 Looking Glass</div>
            <div className="action-desc">
              {status?.lgRunning
                ? "画面窗口已在运行（F12 切换捕获）"
                : "2560×1600 @ 240Hz 低延迟画面"}
            </div>
          </div>
        </button>

        <button
          className="action-card stop"
          disabled={isBusy || !vmRunning}
          onClick={() => runAction("stop")}
        >
          <div className="action-icon">
            {busyAction === "stop" ? (
              <Loader2 size={21} className="spin" />
            ) : (
              <Square size={20} />
            )}
          </div>
          <div>
            <div className="action-title">停止 Windows VM</div>
            <div className="action-desc">
              优雅关机 · 归还独显与游戏盘 · 停后台
            </div>
          </div>
        </button>
      </section>

      {/* Telemetry Cards */}
      <section className="telemetry-grid">
        <div className="stat-card">
          <div className="stat-top">
            <span className="stat-label">
              <Zap size={13} /> 独显 ({status?.gpuPci ?? "0000:02:00.0"})
            </span>
            <span
              className={`badge ${
                status?.gpuDriver === "vfio-pci"
                  ? "ok"
                  : status?.gpuDriver === "nvidia"
                  ? "info"
                  : "warn"
              }`}
            >
              {status?.gpuDriver ?? "..."}
            </span>
          </div>
          <div className="stat-value">
            {status?.gpuDriver === "vfio-pci"
              ? "已切至 VFIO 直通态"
              : status?.gpuDriver === "nvidia"
              ? "已绑定宿主机 NVIDIA"
              : "未绑定驱动"}
          </div>
          <div className="stat-sub">
            电源状态: {status?.gpuPower ?? "?"} · 音频: {status?.audDriver ?? "?"}
          </div>
          <div className="stat-actions">
            {status?.gpuDriver === "vfio-pci" ? (
              <button
                className="mini-btn warn"
                disabled={isBusy || vmRunning}
                title={vmRunning ? "VM 运行中禁止归还独显" : "将独显从 VFIO 归还给宿主机 NVIDIA"}
                onClick={() =>
                  setConfirmDialog({
                    action: "bind_nvidia",
                    title: "归还独显给宿主机 NVIDIA？",
                    description:
                      "将把独显与独显音频从 vfio-pci 解绑并重新加载 NVIDIA 驱动。仅在 VM 已停止、独显未自动归还时使用。",
                    risk: "high",
                    confirmLabel: "确认归还 NVIDIA",
                  })
                }
              >
                归还 NVIDIA
              </button>
            ) : (
              <button
                className="mini-btn warn"
                disabled={isBusy || vmRunning}
                title={vmRunning ? "VM 运行中" : "手动将独显切至 VFIO 直通态"}
                onClick={() =>
                  setConfirmDialog({
                    action: "bind_vfio_check",
                    title: "切换独显至 VFIO 直通态？",
                    description:
                      "将卸载宿主机 NVIDIA 内核模块并绑定 vfio-pci。若检测到占卡进程将提示是否强制清理。",
                    risk: "high",
                    confirmLabel: "确认切至 VFIO",
                  })
                }
              >
                切至 VFIO
              </button>
            )}
            {status?.gpuDriver !== "vfio-pci" && (
              <button
                className="mini-btn"
                disabled={isBusy}
                title="扫描并清理当前占用独显的进程"
                onClick={handleInspectGpuHolders}
              >
                查占卡进程
              </button>
            )}
          </div>
        </div>

        <div className="stat-card">
          <div className="stat-top">
            <span className="stat-label">
              <Shield size={13} /> eBPF 独显屏蔽
            </span>
            <span className={`badge ${status?.ebpfActive ? "ok" : "muted"}`}>
              {status?.ebpfActive ? "已开启" : "已关闭"}
            </span>
          </div>
          <div className="stat-value">
            {status?.ebpfActive ? "桌面零占卡保护中" : "宿主机可自由调用独显"}
          </div>
          <div className="stat-sub">
            启动 VM 自动屏蔽 · 停止 VM 自动归还宿主机
          </div>
          <div className="stat-actions">
            <button
              className={`mini-btn ${status?.ebpfActive ? "danger" : "ok"}`}
              disabled={isBusy}
              onClick={() => runAction(status?.ebpfActive ? "ebpf_off" : "ebpf_on")}
            >
              {status?.ebpfActive ? "关闭屏蔽" : "开启屏蔽"}
            </button>
          </div>
        </div>

        <div className="stat-card">
          <div className="stat-top">
            <span className="stat-label">
              <Monitor size={13} /> Looking Glass / KVMFR
            </span>
            <span className={`badge ${status?.lgRunning ? "ok" : "muted"}`}>
              {status?.lgRunning ? "窗口运行中" : "待命"}
            </span>
          </div>
          <div className="stat-value">
            {status?.kvmfrReady ? "/dev/kvmfr0 就绪" : "/dev/kvmfr0 缺失"}
          </div>
          <div className="stat-sub">快捷键: F12 切换捕获 · F12+Q 退出</div>
          <div className="stat-actions">
            {status?.lgRunning ? (
              <button
                className="mini-btn danger"
                onClick={() => runAction("lg_stop")}
              >
                关闭画面
              </button>
            ) : (
              <button
                className="mini-btn ok"
                disabled={!vmRunning && !status?.kvmfrReady}
                onClick={() => runAction("lg")}
              >
                启动画面
              </button>
            )}
          </div>
        </div>

        <div className="stat-card">
          <div className="stat-top">
            <span className="stat-label">
              <Cpu size={13} /> 内存大页 (2MB)
            </span>
            <span
              className={`badge ${
                (status?.hugepagesPages ?? 0) > 0 ? "info" : "muted"
              }`}
            >
              {status?.hugepagesMib ?? 0} MiB
            </span>
          </div>
          <div className="stat-value">
            {(status?.hugepagesPages ?? 0) > 0
              ? `已分配 ${status?.hugepagesPages} 页`
              : "未占用（已全部释放）"}
          </div>
          <div className="stat-sub">
            libvirtd: {status?.libvirtdActive ? "运行中" : "已停止"}
          </div>
          <div className="stat-actions">
            {(status?.hugepagesPages ?? 0) > 0 ? (
              <button
                className="mini-btn danger"
                disabled={isBusy || vmRunning}
                title={vmRunning ? "VM 运行中禁止释放大页" : "释放残留的 2MB 大页内存"}
                onClick={() => runAction("hugepages_off")}
              >
                释放大页
              </button>
            ) : (
              <button
                className="mini-btn"
                disabled={isBusy || vmRunning}
                onClick={() =>
                  setConfirmDialog({
                    action: "hugepages_on",
                    title: "手动分配 16 GiB 内存大页？",
                    description:
                      "将清理缓存并申请 8192 个 2MB 大页（16 GiB），平时启动 VM 时会自动按需分配。",
                    risk: "warn",
                    confirmLabel: "确认分配",
                  })
                }
              >
                分配大页
              </button>
            )}
            <button
              className={`mini-btn ${status?.libvirtdActive ? "danger" : ""}`}
              disabled={isBusy || (Boolean(status?.libvirtdActive) && vmRunning)}
              title={
                status?.libvirtdActive && vmRunning
                  ? "VM 运行中禁止停止 libvirtd"
                  : status?.libvirtdActive
                  ? "手动停止残留的 libvirtd 服务"
                  : "启动 libvirtd 服务"
              }
              onClick={() =>
                runAction(status?.libvirtdActive ? "libvirtd_off" : "libvirtd_on")
              }
            >
              {status?.libvirtdActive ? "停 libvirtd" : "启 libvirtd"}
            </button>
          </div>
        </div>

        <div className="stat-card">
          <div className="stat-top">
            <span className="stat-label">
              <HardDrive size={13} /> 游戏盘 (/mnt/data)
            </span>
            <span className={`badge ${status?.dataMounted ? "info" : "ok"}`}>
              {status?.dataMounted ? "Linux 挂载" : "VM 可独占"}
            </span>
          </div>
          <div className="stat-value">
            {status?.dataMounted ? "当前由 Linux 宿主机使用" : "已安全卸载"}
          </div>
          <div className="stat-sub">
            {status?.dataMounted
              ? status.dataSource
              : "启动 VM 时自动直通，关机自动挂回"}
          </div>
          <div className="stat-actions">
            {status?.dataMounted ? (
              <button
                className="mini-btn warn"
                disabled={isBusy}
                onClick={() =>
                  setConfirmDialog({
                    action: "data_umount",
                    title: "卸载游戏盘 (/mnt/data)？",
                    description:
                      "将从 Linux 宿主机卸载 /mnt/data 以便虚拟机独占使用。若有程序正在访问该盘会自动中止并列出占用进程。",
                    risk: "high",
                    confirmLabel: "确认卸载",
                  })
                }
              >
                卸载 /mnt/data
              </button>
            ) : (
              <button
                className="mini-btn warn"
                disabled={isBusy || vmRunning}
                title={
                  vmRunning
                    ? "VM 运行中严禁在 Linux 挂载，防止双端写入损坏数据"
                    : "将游戏盘重新挂载回 Linux 宿主机"
                }
                onClick={() =>
                  setConfirmDialog({
                    action: "data_mount",
                    title: "将游戏盘 (/mnt/data) 挂回 Linux？",
                    description:
                      "仅在 Windows 虚拟机已完全关闭时允许挂载，严禁双系统同时读写同一块磁盘以免文件系统损坏。",
                    risk: "high",
                    confirmLabel: "确认挂回 Linux",
                  })
                }
              >
                挂回 Linux
              </button>
            )}
          </div>
        </div>

        <div className="stat-card">
          <div className="stat-top">
            <span className="stat-label">
              <Network size={13} /> 虚拟网络 &amp; dae 分流
            </span>
            <span
              className={`badge ${
                status?.daeVirbr0Attached
                  ? "ok"
                  : status?.virbr0Active
                  ? "warn"
                  : "muted"
              }`}
            >
              {status?.daeVirbr0Attached
                ? "已接入 dae"
                : status?.virbr0Active
                ? "仅 NAT"
                : "已关闭"}
            </span>
          </div>
          <div className="stat-value">
            {status?.virbr0Active ? "virbr0 活动中" : "virbr0 未启动"}
          </div>
          <div className="stat-sub">
            dae 服务: {status?.daeActive ? "运行中" : "未运行"} · 可独立开关
          </div>
          <div className="stat-actions">
            <button
              className={`mini-btn ${status?.virbr0Active ? "danger" : "ok"}`}
              disabled={isBusy}
              onClick={() => {
                if (status?.virbr0Active && vmRunning) {
                  setConfirmDialog({
                    action: "net_off",
                    title: "关闭虚拟网络 (virbr0)？",
                    description:
                      "Windows VM 当前正在运行，关闭 virbr0 会导致虚拟机立即断网，并同时解绑 dae 分流。",
                    risk: "warn",
                    confirmLabel: "确认关闭网络",
                  });
                } else {
                  runAction(status?.virbr0Active ? "net_off" : "net_on");
                }
              }}
            >
              {status?.virbr0Active ? "关虚拟网络" : "开虚拟网络"}
            </button>
            <button
              className={`mini-btn ${status?.daeVirbr0Attached ? "danger" : "ok"}`}
              disabled={
                isBusy ||
                (!status?.daeVirbr0Attached &&
                  (!status?.virbr0Active || !status?.daeActive))
              }
              title={
                !status?.daeVirbr0Attached && !status?.virbr0Active
                  ? "请先开启虚拟网络 virbr0"
                  : !status?.daeVirbr0Attached && !status?.daeActive
                  ? "dae.service 未运行"
                  : "独立开关虚拟机 dae 代理分流（不影响 NAT 上网）"
              }
              onClick={() =>
                runAction(status?.daeVirbr0Attached ? "dae_off" : "dae_on")
              }
            >
              {status?.daeVirbr0Attached ? "关 dae 分流" : "开 dae 分流"}
            </button>
          </div>
        </div>
      </section>

      {/* Quick Tools */}
      <section className="tools-bar">
        <div className="tools-group">
          <button className="tool-btn" onClick={handleOpenShare}>
            <FolderOpen size={14} /> 打开共享目录 (VMShare)
          </button>
          <button
            className="tool-btn"
            disabled={isBusy || !vmRunning}
            onClick={handleAttachToolsIso}
            title="打包 virtio-win-guest-tools + WinFsp 并热插到 Windows 光驱"
          >
            <Disc size={14} /> 热插 Windows 工具光盘
          </button>
          <button
            className="tool-btn"
            disabled={isBusy || vmRunning}
            onClick={() => handleStartOrBind("start_no_lg")}
          >
            <Play size={13} /> 静默启动 VM
          </button>
        </div>

        <div className="tools-group">
          {vmRunning && (
            <button
              className="tool-btn danger"
              disabled={isBusy}
              onClick={() => {
                if (!confirmForce) {
                  setConfirmForce(true);
                } else {
                  runAction("stop_force");
                }
              }}
            >
              <Power size={14} />
              {confirmForce ? "再次点击确认强制断电" : "强制断电"}
            </button>
          )}
        </div>
      </section>

      {/* Live Console */}
      <section className="console-panel">
        <div className="console-header">
          <div className="console-title">
            <Terminal size={13} /> 实时运行日志
          </div>
          <button className="clear-btn" onClick={() => setLogs([])}>
            清空
          </button>
        </div>
        <div className="console-body">
          {logs.length === 0 ? (
            <div className="console-empty">
              就绪。点击上方按钮执行操作，实时输出将显示在这里（关闭窗口会最小化到系统托盘）。
            </div>
          ) : (
            logs.map((item) => (
              <div key={item.id} className={`log-line ${item.level}`}>
                <span className="log-ts">{item.ts}</span>
                <span className="log-msg">{item.line}</span>
              </div>
            ))
          )}
          <div ref={consoleEndRef} />
        </div>
      </section>

      {/* Confirmation Modal */}
      {confirmDialog && (
        <div
          className="modal-backdrop"
          onClick={() => setConfirmDialog(null)}
        >
          <div
            className={`modal-card ${confirmDialog.risk}`}
            onClick={(e) => e.stopPropagation()}
          >
            <div className="modal-header">
              <div className="modal-title-row">
                <AlertTriangle
                  size={17}
                  className={
                    confirmDialog.risk === "high" ? "text-rose" : "text-amber"
                  }
                />
                <span className="modal-title">{confirmDialog.title}</span>
              </div>
              <button
                className="modal-close"
                onClick={() => setConfirmDialog(null)}
                aria-label="关闭"
              >
                <X size={15} />
              </button>
            </div>
            <div className="modal-badge-row">
              <span
                className={`badge ${
                  confirmDialog.risk === "high" ? "danger" : "warn"
                }`}
              >
                {confirmDialog.risk === "high" ? "高风险操作" : "操作确认"}
              </span>
            </div>
            <p className="modal-desc">{confirmDialog.description}</p>
            <div className="modal-actions">
              <button
                className="tool-btn"
                onClick={() => setConfirmDialog(null)}
              >
                取消
              </button>
              <button
                className={`tool-btn ${
                  confirmDialog.risk === "high" ? "danger-solid" : "warn-solid"
                }`}
                onClick={() => {
                  const act = confirmDialog.action;
                  setConfirmDialog(null);
                  if (act === "bind_vfio_check") {
                    handleStartOrBind("bind_vfio");
                  } else {
                    runAction(act);
                  }
                }}
              >
                {confirmDialog.confirmLabel}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* GPU Holders Pre-flight / Inspect Modal */}
      {gpuHolderDialog && (
        <div
          className="modal-backdrop"
          onClick={() => closeGpuHolderDialog(true)}
        >
          <div
            className={`modal-card wide ${
              gpuHolderDialog.hasCritical ? "high" : "warn"
            }`}
            onClick={(e) => e.stopPropagation()}
          >
            <div className="modal-header">
              <div className="modal-title-row">
                <AlertTriangle
                  size={17}
                  className={
                    gpuHolderDialog.hasCritical ? "text-rose" : "text-amber"
                  }
                />
                <span className="modal-title">
                  {gpuHolderDialog.hasCritical
                    ? "无法独占独显：关键系统/桌面进程占卡"
                    : gpuHolderDialog.mode === "inspect"
                    ? "当前占用独显的进程列表"
                    : "检测到其他进程占用独显"}
                </span>
              </div>
              <button
                className="modal-close"
                onClick={() => closeGpuHolderDialog(true)}
                aria-label="关闭"
              >
                <X size={15} />
              </button>
            </div>

            <div className="modal-badge-row">
              <span
                className={`badge ${
                  gpuHolderDialog.hasCritical ? "danger" : "warn"
                }`}
              >
                {gpuHolderDialog.hasCritical
                  ? "操作失败 · 禁止强杀关键进程"
                  : `共 ${gpuHolderDialog.holders.length} 个普通占卡进程`}
              </span>
            </div>

            <p className="modal-desc">
              {gpuHolderDialog.hasCritical
                ? "以下包含桌面合成器或核心系统进程，强杀会导致桌面崩溃或注销，已直接中止操作。请先注销/重启桌面会话后再试。"
                : gpuHolderDialog.mode === "inspect"
                ? "以下非关键进程正在占用独显。可一键开启 eBPF 屏蔽并强制结束它们以释放独显（如 Firefox rdd 子进程被杀后会自动切核显重建，网页不会丢失）。"
                : "是否先开启 eBPF 屏蔽并强制结束以下非关键进程以独占独显？如果取消，本次启动将直接失败中止。"}
            </p>

            <div className="holder-list">
              {gpuHolderDialog.holders.map((h) => (
                <div
                  key={h.pid}
                  className={`holder-item ${h.critical ? "critical" : ""}`}
                >
                  <div className="holder-top">
                    <span className="holder-name">
                      {h.comm} <span className="holder-pid">PID {h.pid}</span>
                    </span>
                    <span
                      className={`badge ${h.critical ? "danger" : "warn"}`}
                    >
                      {h.critical ? "关键进程" : "可强杀"}
                    </span>
                  </div>
                  <div className="holder-cmd" title={h.cmd}>
                    {h.cmd}
                  </div>
                </div>
              ))}
            </div>

            <div className="modal-actions">
              {gpuHolderDialog.hasCritical ? (
                <button
                  className="tool-btn danger-solid"
                  onClick={() => closeGpuHolderDialog(false)}
                >
                  我知道了（操作失败）
                </button>
              ) : (
                <>
                  <button
                    className="tool-btn"
                    onClick={() => closeGpuHolderDialog(true)}
                  >
                    {gpuHolderDialog.mode === "inspect"
                      ? "取消"
                      : "取消（中止启动）"}
                  </button>
                  <button
                    className="tool-btn danger-solid"
                    onClick={() => {
                      const nextAction =
                        gpuHolderDialog.mode === "inspect"
                          ? "kill_gpu_holders"
                          : `${gpuHolderDialog.mode}_kill`;
                      runAction(nextAction);
                    }}
                  >
                    {gpuHolderDialog.mode === "inspect"
                      ? "强制清理占卡进程"
                      : "强制杀掉并继续"}
                  </button>
                </>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
