import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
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

function nowTime() {
  return new Date().toTimeString().slice(0, 8);
}

export default function App() {
  const [status, setStatus] = useState<SystemStatus | null>(null);
  const [logs, setLogs] = useState<LogItem[]>([]);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [confirmForce, setConfirmForce] = useState(false);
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

  const runAction = async (action: string) => {
    setBusyAction(action);
    setConfirmForce(false);
    try {
      await invoke<ActionResult>("run_vfio_action", { action });
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setBusyAction(null);
      refreshStatus();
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
          onClick={() => runAction("start")}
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
            {status?.ebpfActive ? "桌面零占卡保护中" : "允许宿主机使用独显"}
          </div>
          <div className="stat-sub">{status?.ebpfStatus ?? "查询中..."}</div>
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
            dae 服务: {status?.daeActive ? "运行中" : "未运行"} · 按需动态绑定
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
            onClick={() => runAction("start_no_lg")}
          >
            <Play size={13} /> 静默启动 VM
          </button>
          {!vmRunning && (
            <button
              className="tool-btn"
              disabled={isBusy}
              onClick={() =>
                runAction(status?.ebpfActive ? "linux_gpu_on" : "linux_gpu_off")
              }
            >
              <Shield size={14} />
              {status?.ebpfActive ? "宿主机临时用独显" : "恢复 eBPF 独显屏蔽"}
            </button>
          )}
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
    </div>
  );
}
