import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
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
  Shield,
  Sparkles,
  Square,
  X,
  Zap,
} from "lucide-react";
import type { ActionResult, GpuHolder, PageTab, SystemStatus, VfioDeckConfig } from "../types";

interface ConfirmDialogState {
  action: string;
  title: string;
  description: string;
  risk: "high" | "warn";
  confirmLabel: string;
}

interface GpuHolderDialogState {
  mode: "start" | "start_no_lg" | "bind_vfio" | "inspect";
  holders: GpuHolder[];
  hasCritical: boolean;
  restoreEbpfOff?: boolean;
}

interface Props {
  status: SystemStatus | null;
  config: VfioDeckConfig;
  busyAction: string | null;
  setBusyAction: (a: string | null) => void;
  appendLog: (level: string, line: string) => void;
  refreshStatus: () => void;
  onNavigate: (tab: PageTab) => void;
}

export default function Dashboard({
  status,
  config,
  busyAction,
  setBusyAction,
  appendLog,
  refreshStatus,
  onNavigate,
}: Props) {
  const [confirmForce, setConfirmForce] = useState(false);
  const [confirmDialog, setConfirmDialog] = useState<ConfirmDialogState | null>(null);
  const [gpuHolderDialog, setGpuHolderDialog] = useState<GpuHolderDialogState | null>(null);

  useEffect(() => {
    if (!confirmForce) return;
    const t = setTimeout(() => setConfirmForce(false), 4000);
    return () => clearTimeout(t);
  }, [confirmForce]);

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
      if (cancelledByUser && dialog && dialog.mode !== "inspect" && !dialog.hasCritical) {
        appendLog("err", "已取消强制结束占卡进程，独显仍被其他进程占用，操作已失败中止。");
        if (dialog.restoreEbpfOff) {
          invoke("run_vfio_action", { action: "ebpf_off" })
            .catch(() => {})
            .finally(() => refreshStatus());
        }
      }
    },
    [appendLog, gpuHolderDialog, refreshStatus]
  );

  const handleStartOrBind = async (mode: "start" | "start_no_lg" | "bind_vfio") => {
    if (status?.gpuDriver === "vfio-pci") {
      await runAction(mode);
      return;
    }
    const wasEbpfActive = Boolean(status?.ebpfActive);
    setBusyAction(mode);
    appendLog("info", "正在开启 eBPF 屏蔽并释放常规独显占用...");
    try {
      const holders = await invoke<GpuHolder[]>("check_gpu_holders", { prepare: true });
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
        appendLog("err", `操作失败：关键桌面/系统进程占用独显，禁止强制结束：${critNames}`);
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
      const holders = await invoke<GpuHolder[]>("check_gpu_holders", { prepare: false });
      if (holders.length === 0) {
        appendLog("ok", "当前无任何进程占用独显（可随时秒切 VFIO）");
        return;
      }
      setGpuHolderDialog({
        mode: "inspect",
        holders,
        hasCritical: holders.some((h) => h.critical),
      });
    } catch (e) {
      appendLog("err", `检测独显占用失败: ${String(e)}`);
    }
  };

  const handleOpenShare = async () => {
    try {
      await invoke("open_share_folder");
      appendLog("ok", `已打开共享文件夹: ${config.shareDir}`);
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
  const needsSetup = status && (!status.vfioVmInstalled || !status.kvmfrReady);

  return (
    <div className="page-stack">
      {needsSetup && (
        <div className="setup-banner">
          <div className="setup-banner-left">
            <Sparkles size={18} className="text-cyan" />
            <div>
              <div className="setup-banner-title">尚未完成全流程 VFIO 环境部署</div>
              <div className="setup-banner-desc">
                {!status.vfioVmInstalled
                  ? "未检测到 /usr/local/bin/vfio-vm 主控脚本。"
                  : ""}
                {!status.kvmfrReady ? " /dev/kvmfr0 尚未就绪。" : ""}
                前往「一键配置向导」进行硬件体检、自动推荐参数并分步部署。
              </div>
            </div>
          </div>
          <button className="tool-btn primary-solid" onClick={() => onNavigate("wizard")}>
            打开配置向导
          </button>
        </div>
      )}

      {/* Primary Action Cards */}
      <section className="actions-grid">
        <button
          className="action-card start"
          disabled={isBusy || vmRunning}
          onClick={() => handleStartOrBind("start")}
        >
          <div className="action-icon">
            {busyAction === "start" ? <Loader2 size={21} className="spin" /> : <Play size={21} />}
          </div>
          <div>
            <div className="action-title">启动 {config.vmName}</div>
            <div className="action-desc">
              热切独显 ({config.gpuPci}) · {config.vmMemoryGib}GiB · 弹出画面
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
                ? `画面窗口运行中 (${config.lgEscapeKey} 切换捕获)`
                : `${config.displayWidth}×${config.displayHeight} @ ${config.displayRefreshHz}Hz 低延迟画面`}
            </div>
          </div>
        </button>

        <button
          className="action-card stop"
          disabled={isBusy || !vmRunning}
          onClick={() => runAction("stop")}
        >
          <div className="action-icon">
            {busyAction === "stop" ? <Loader2 size={21} className="spin" /> : <Square size={20} />}
          </div>
          <div>
            <div className="action-title">停止 Windows VM</div>
            <div className="action-desc">优雅关机 · 归还独显与磁盘 · 恢复全部 CPU</div>
          </div>
        </button>
      </section>

      {/* Telemetry Cards */}
      <section className="telemetry-grid">
        <div className="stat-card">
          <div className="stat-top">
            <span className="stat-label">
              <Zap size={13} /> 独显 ({status?.gpuPci ?? config.gpuPci})
            </span>
            <span
              className={`badge ${
                status?.gpuDriver === "vfio-pci"
                  ? "ok"
                  : status?.gpuDriver === "nvidia" || status?.gpuDriver === "amdgpu"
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
              : status?.gpuDriver && status.gpuDriver !== "none"
              ? `已绑定宿主机 (${status.gpuDriver})`
              : "未绑定驱动 / 未检测到"}
          </div>
          <div className="stat-sub">
            电源: {status?.gpuPower ?? "?"} · 音频: {status?.audDriver ?? "?"} · ACPI:{" "}
            {status?.ssdtInstalled ? "SSDT1 就绪" : "未生成"}
          </div>
          <div className="stat-actions">
            {status?.gpuDriver === "vfio-pci" ? (
              <button
                className="mini-btn warn"
                disabled={isBusy || vmRunning}
                onClick={() =>
                  setConfirmDialog({
                    action: "bind_nvidia",
                    title: "归还独显给宿主机驱动？",
                    description:
                      "将把独显与伴生音频从 vfio-pci 解绑并重新加载宿主机显卡驱动。仅在 VM 已停止时使用。",
                    risk: "high",
                    confirmLabel: "确认归还宿主机",
                  })
                }
              >
                归还宿主机
              </button>
            ) : (
              <button
                className="mini-btn warn"
                disabled={isBusy || vmRunning}
                onClick={() =>
                  setConfirmDialog({
                    action: "bind_vfio_check",
                    title: "切换独显至 VFIO 直通态？",
                    description:
                      "将卸载宿主机显卡内核模块并绑定 vfio-pci。若检测到占卡进程将提示是否强制清理。",
                    risk: "high",
                    confirmLabel: "确认切至 VFIO",
                  })
                }
              >
                切至 VFIO
              </button>
            )}
            {status?.gpuDriver !== "vfio-pci" && (
              <button className="mini-btn" disabled={isBusy} onClick={handleInspectGpuHolders}>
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
            {config.enableEbpfShield ? "启动 VM 自动屏蔽 · 停止自动归还" : "已在参数配置中禁用"}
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
            {status?.kvmfrReady ? `/dev/kvmfr0 就绪 (${config.kvmfrSizeMb}MB)` : "/dev/kvmfr0 缺失"}
          </div>
          <div className="stat-sub">
            热键: {config.lgEscapeKey} 捕获 · {config.lgFractionScale ? "1:1物理缩放" : "默认缩放"}
          </div>
          <div className="stat-actions">
            {status?.lgRunning ? (
              <button className="mini-btn danger" onClick={() => runAction("lg_stop")}>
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
              <Cpu size={13} /> 内存大页 &amp; CPU 隔离
            </span>
            <span className={`badge ${(status?.hugepagesPages ?? 0) > 0 ? "info" : "muted"}`}>
              {status?.hugepagesMib ?? 0} MiB
            </span>
          </div>
          <div className="stat-value">
            {(status?.hugepagesPages ?? 0) > 0
              ? `已分配 ${status?.hugepagesPages} 页`
              : `按需分配 ${config.vmMemoryGib} GiB`}
          </div>
          <div className="stat-sub">
            VM核: {config.vmCpuRange} · 稳频:{" "}
            {config.pcoreFreqCapMhz > 0 ? `${config.pcoreFreqCapMhz}MHz` : "不限"} · libvirtd:{" "}
            {status?.libvirtdActive ? "运行中" : "已停"}
          </div>
          <div className="stat-actions">
            {(status?.hugepagesPages ?? 0) > 0 ? (
              <button
                className="mini-btn danger"
                disabled={isBusy || vmRunning}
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
                    title: `手动分配 ${config.vmMemoryGib} GiB 内存大页？`,
                    description: `将整理内存并申请 ${config.vmMemoryGib * 512} 个 2MB 大页。`,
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
              onClick={() => runAction(status?.libvirtdActive ? "libvirtd_off" : "libvirtd_on")}
            >
              {status?.libvirtdActive ? "停 libvirtd" : "启 libvirtd"}
            </button>
          </div>
        </div>

        <div className="stat-card">
          <div className="stat-top">
            <span className="stat-label">
              <HardDrive size={13} /> 游戏盘 ({config.enableGameDisk ? config.dataMountPoint : "未启用"})
            </span>
            <span className={`badge ${!config.enableGameDisk ? "muted" : status?.dataMounted ? "info" : "ok"}`}>
              {!config.enableGameDisk ? "仅系统盘" : status?.dataMounted ? "Linux 挂载" : "VM 可独占"}
            </span>
          </div>
          <div className="stat-value">
            {!config.enableGameDisk
              ? "未配置独立直通游戏盘"
              : status?.dataMounted
              ? "当前由 Linux 宿主机使用"
              : "已安全卸载"}
          </div>
          <div className="stat-sub">
            {!config.enableGameDisk
              ? "可在「参数配置」中选择独立磁盘安全直通"
              : status?.dataMounted
              ? status.dataSource
              : "启动 VM 自动直通，关机自动挂回"}
          </div>
          {config.enableGameDisk && (
            <div className="stat-actions">
              {status?.dataMounted ? (
                <button
                  className="mini-btn warn"
                  disabled={isBusy}
                  onClick={() =>
                    setConfirmDialog({
                      action: "data_umount",
                      title: `卸载游戏盘 (${config.dataMountPoint})？`,
                      description: "将安全卸载该目录以便 VM 独占。若存在占用进程将自动中止。",
                      risk: "high",
                      confirmLabel: "确认卸载",
                    })
                  }
                >
                  卸载 {config.dataMountPoint}
                </button>
              ) : (
                <button
                  className="mini-btn warn"
                  disabled={isBusy || vmRunning}
                  onClick={() =>
                    setConfirmDialog({
                      action: "data_mount",
                      title: `将游戏盘 (${config.dataMountPoint}) 挂回 Linux？`,
                      description: "仅在 Windows VM 完全关闭后允许挂载，防止双端读写损坏文件系统。",
                      risk: "high",
                      confirmLabel: "确认挂回",
                    })
                  }
                >
                  挂回 Linux
                </button>
              )}
            </div>
          )}
        </div>

        <div className="stat-card">
          <div className="stat-top">
            <span className="stat-label">
              <Network size={13} /> 虚拟网络 &amp; dae 分流
            </span>
            <span
              className={`badge ${
                status?.daeVirbr0Attached ? "ok" : status?.virbr0Active ? "warn" : "muted"
              }`}
            >
              {status?.daeVirbr0Attached ? "已接入 dae" : status?.virbr0Active ? "仅 NAT" : "已关闭"}
            </span>
          </div>
          <div className="stat-value">
            {status?.virbr0Active ? "virbr0 活动中" : "virbr0 未启动"}
          </div>
          <div className="stat-sub">dae 服务: {status?.daeActive ? "运行中" : "未运行"}</div>
          <div className="stat-actions">
            <button
              className={`mini-btn ${status?.virbr0Active ? "danger" : "ok"}`}
              disabled={isBusy}
              onClick={() => runAction(status?.virbr0Active ? "net_off" : "net_on")}
            >
              {status?.virbr0Active ? "关虚拟网络" : "开虚拟网络"}
            </button>
            <button
              className={`mini-btn ${status?.daeVirbr0Attached ? "danger" : "ok"}`}
              disabled={
                isBusy ||
                (!status?.daeVirbr0Attached && (!status?.virbr0Active || !status?.daeActive))
              }
              onClick={() => runAction(status?.daeVirbr0Attached ? "dae_off" : "dae_on")}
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
            <FolderOpen size={14} /> 打开共享目录
          </button>
          <button
            className="tool-btn"
            disabled={isBusy || !vmRunning}
            onClick={handleAttachToolsIso}
            title="打包已下载的 Windows 驱动/工具并热插到光驱 (sdb)"
          >
            <Disc size={14} /> 一键热插工具光盘
          </button>
          <button className="tool-btn" onClick={() => onNavigate("guest")}>
            <Disc size={14} /> 管理工具光盘下载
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
                if (!confirmForce) setConfirmForce(true);
                else runAction("stop_force");
              }}
            >
              <Power size={14} />
              {confirmForce ? "再次点击确认强制断电" : "强制断电"}
            </button>
          )}
        </div>
      </section>

      {/* Confirmation Modal */}
      {confirmDialog && (
        <div className="modal-backdrop" onClick={() => setConfirmDialog(null)}>
          <div className={`modal-card ${confirmDialog.risk}`} onClick={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <div className="modal-title-row">
                <AlertTriangle
                  size={17}
                  className={confirmDialog.risk === "high" ? "text-rose" : "text-amber"}
                />
                <span className="modal-title">{confirmDialog.title}</span>
              </div>
              <button className="modal-close" onClick={() => setConfirmDialog(null)}>
                <X size={15} />
              </button>
            </div>
            <p className="modal-desc">{confirmDialog.description}</p>
            <div className="modal-actions">
              <button className="tool-btn" onClick={() => setConfirmDialog(null)}>
                取消
              </button>
              <button
                className={`tool-btn ${
                  confirmDialog.risk === "high" ? "danger-solid" : "warn-solid"
                }`}
                onClick={() => {
                  const act = confirmDialog.action;
                  setConfirmDialog(null);
                  if (act === "bind_vfio_check") handleStartOrBind("bind_vfio");
                  else runAction(act);
                }}
              >
                {confirmDialog.confirmLabel}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* GPU Holders Modal */}
      {gpuHolderDialog && (
        <div className="modal-backdrop" onClick={() => closeGpuHolderDialog(true)}>
          <div
            className={`modal-card wide ${gpuHolderDialog.hasCritical ? "high" : "warn"}`}
            onClick={(e) => e.stopPropagation()}
          >
            <div className="modal-header">
              <div className="modal-title-row">
                <AlertTriangle
                  size={17}
                  className={gpuHolderDialog.hasCritical ? "text-rose" : "text-amber"}
                />
                <span className="modal-title">
                  {gpuHolderDialog.hasCritical
                    ? "无法独占独显：关键系统/桌面进程占卡"
                    : "检测到其他进程占用独显"}
                </span>
              </div>
              <button className="modal-close" onClick={() => closeGpuHolderDialog(true)}>
                <X size={15} />
              </button>
            </div>
            <p className="modal-desc">
              {gpuHolderDialog.hasCritical
                ? "包含桌面合成器或核心系统进程，禁止强制结束。请先注销/重启桌面会话后再试。"
                : "是否开启 eBPF 屏蔽并强制结束以下非关键占卡进程以释放独显？"}
            </p>
            <div className="holder-list">
              {gpuHolderDialog.holders.map((h) => (
                <div key={h.pid} className={`holder-item ${h.critical ? "critical" : ""}`}>
                  <div className="holder-top">
                    <span className="holder-name">
                      {h.comm} <span className="holder-pid">PID {h.pid}</span>
                    </span>
                    <span className={`badge ${h.critical ? "danger" : "warn"}`}>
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
                  我知道了
                </button>
              ) : (
                <>
                  <button className="tool-btn" onClick={() => closeGpuHolderDialog(true)}>
                    取消
                  </button>
                  <button
                    className="tool-btn danger-solid"
                    onClick={() => {
                      const next =
                        gpuHolderDialog.mode === "inspect"
                          ? "kill_gpu_holders"
                          : `${gpuHolderDialog.mode}_kill`;
                      runAction(next);
                    }}
                  >
                    强制清理并继续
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
