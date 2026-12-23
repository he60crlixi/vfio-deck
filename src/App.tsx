import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  ChevronDown,
  ChevronUp,
  Cpu,
  Disc,
  History,
  LayoutDashboard,
  RefreshCw,
  Sliders,
  Sparkles,
  Terminal,
} from "lucide-react";
import Dashboard from "./pages/Dashboard";
import GuestPackager from "./pages/GuestPackager";
import RollbackManager from "./pages/RollbackManager";
import Settings from "./pages/Settings";
import SetupWizard from "./pages/SetupWizard";
import type { HardwareProfile, LogItem, PageTab, SystemStatus, VfioDeckConfig } from "./types";

function nowTime() {
  return new Date().toTimeString().slice(0, 8);
}

const NAV_ITEMS: { id: PageTab; label: string; icon: typeof LayoutDashboard }[] = [
  { id: "dashboard", label: "控制台", icon: LayoutDashboard },
  { id: "wizard", label: "一键配置向导", icon: Sparkles },
  { id: "guest", label: "工具光盘下载", icon: Disc },
  { id: "settings", label: "参数调优", icon: Sliders },
  { id: "rollback", label: "快照回滚", icon: History },
];

export default function App() {
  const [activeTab, setActiveTab] = useState<PageTab>("dashboard");
  const [status, setStatus] = useState<SystemStatus | null>(null);
  const [config, setConfig] = useState<VfioDeckConfig | null>(null);
  const [profile, setProfile] = useState<HardwareProfile | null>(null);
  const [logs, setLogs] = useState<LogItem[]>([]);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [consoleExpanded, setConsoleExpanded] = useState(true);

  const logIdRef = useRef(1);
  const consoleEndRef = useRef<HTMLDivElement | null>(null);

  const appendLog = useCallback((level: string, line: string) => {
    setLogs((prev) => [
      ...prev.slice(-300),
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

  const loadConfig = useCallback(async () => {
    try {
      const c = await invoke<VfioDeckConfig>("get_config");
      setConfig(c);
    } catch (e) {
      appendLog("err", `读取配置失败: ${String(e)}`);
    }
  }, [appendLog]);

  const handleSaveConfig = useCallback(
    async (nextCfg: VfioDeckConfig) => {
      const saved = await invoke<VfioDeckConfig>("save_config_cmd", { cfg: nextCfg });
      setConfig(saved);
    },
    []
  );

  const handleScanHardware = useCallback(async (): Promise<HardwareProfile | null> => {
    try {
      const p = await invoke<HardwareProfile>("scan_hardware", {
        distroOverride: config?.distroOverride ?? "auto",
      });
      setProfile(p);
      return p;
    } catch (e) {
      appendLog("err", `硬件扫描失败: ${String(e)}`);
      return null;
    }
  }, [appendLog, config?.distroOverride]);

  useEffect(() => {
    loadConfig();
    refreshStatus();
    const timer = setInterval(refreshStatus, 2500);

    const unlistenLog = listen<{ level: string; line: string }>("vfio-log", (event) => {
      appendLog(event.payload.level, event.payload.line);
    });
    const unlistenRefresh = listen("vfio-status-refresh", () => {
      refreshStatus();
    });

    return () => {
      clearInterval(timer);
      unlistenLog.then((f) => f());
      unlistenRefresh.then((f) => f());
    };
  }, [appendLog, loadConfig, refreshStatus]);

  useEffect(() => {
    if (consoleExpanded) {
      consoleEndRef.current?.scrollIntoView({ behavior: "smooth" });
    }
  }, [logs, consoleExpanded]);

  const isBusy = Boolean(busyAction) || Boolean(status?.busy);
  const vmRunning = Boolean(status?.vmRunning);

  return (
    <div className="app-shell">
      {/* Header + Top Navigation */}
      <header className="header">
        <div className="brand">
          <div className="brand-icon">
            <Cpu size={20} />
          </div>
          <div>
            <div className="brand-title">
              VFIO Deck
              <span className="brand-version">v1.0</span>
            </div>
            <div className="brand-sub">
              Linux 无重启显卡热切 &amp; 一键向导 · {status?.vmName ?? config?.vmName ?? "..."}
            </div>
          </div>
        </div>

        <nav className="top-nav">
          {NAV_ITEMS.map((item) => {
            const Icon = item.icon;
            return (
              <button
                key={item.id}
                className={`nav-tab ${activeTab === item.id ? "active" : ""}`}
                onClick={() => setActiveTab(item.id)}
              >
                <Icon size={14} />
                <span>{item.label}</span>
              </button>
            );
          })}
        </nav>

        <div className="header-right">
          <div
            className={`status-pill ${
              isBusy ? "busy" : vmRunning ? "running" : "stopped"
            }`}
          >
            <span className={`dot ${isBusy || vmRunning ? "pulse" : ""}`} />
            {isBusy ? "执行中..." : vmRunning ? "VM 运行中" : "已停止 · 零后台"}
          </div>
          <button className="icon-btn" onClick={refreshStatus} title="刷新系统状态">
            <RefreshCw size={15} className={isBusy ? "spin" : ""} />
          </button>
        </div>
      </header>

      {/* Main Scrollable Content */}
      <main className="main-content">
        {config && activeTab === "dashboard" && (
          <Dashboard
            status={status}
            config={config}
            busyAction={busyAction}
            setBusyAction={setBusyAction}
            appendLog={appendLog}
            refreshStatus={refreshStatus}
            onNavigate={setActiveTab}
          />
        )}
        {config && activeTab === "wizard" && (
          <SetupWizard
            status={status}
            config={config}
            profile={profile}
            onScanHardware={handleScanHardware}
            onSaveConfig={handleSaveConfig}
            appendLog={appendLog}
            refreshStatus={refreshStatus}
          />
        )}
        {activeTab === "guest" && (
          <GuestPackager status={status} appendLog={appendLog} />
        )}
        {config && activeTab === "settings" && (
          <Settings
            config={config}
            profile={profile}
            onSaveConfig={handleSaveConfig}
            onScanHardware={handleScanHardware}
            appendLog={appendLog}
          />
        )}
        {activeTab === "rollback" && (
          <RollbackManager appendLog={appendLog} refreshStatus={refreshStatus} />
        )}
      </main>

      {/* Persistent Collapsible Live Console */}
      <section className={`console-panel ${consoleExpanded ? "expanded" : "collapsed"}`}>
        <div
          className="console-header clickable"
          onClick={() => setConsoleExpanded((v) => !v)}
        >
          <div className="console-title">
            <Terminal size={13} /> 实时运行日志 ({logs.length})
          </div>
          <div className="btn-row" onClick={(e) => e.stopPropagation()}>
            <button className="clear-btn" onClick={() => setLogs([])}>
              清空
            </button>
            <button
              className="clear-btn"
              onClick={() => setConsoleExpanded((v) => !v)}
            >
              {consoleExpanded ? <ChevronDown size={14} /> : <ChevronUp size={14} />}
            </button>
          </div>
        </div>
        {consoleExpanded && (
          <div className="console-body">
            {logs.length === 0 ? (
              <div className="console-empty">
                就绪。点击上方任意操作，命令输出、下载进度与回滚日志将实时显示在这里（关闭窗口会最小化到系统托盘）。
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
        )}
      </section>
    </div>
  );
}
