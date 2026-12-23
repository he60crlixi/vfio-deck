import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  AlertTriangle,
  CheckCircle2,
  Cpu,
  HardDrive,
  Loader2,
  Monitor,
  RotateCcw,
  Save,
  Sliders,
  Sparkles,
  Zap,
} from "lucide-react";
import type { ActionResult, HardwareProfile, VfioDeckConfig, VmLiveSummary } from "../types";

interface Props {
  config: VfioDeckConfig;
  profile: HardwareProfile | null;
  onSaveConfig: (cfg: VfioDeckConfig) => Promise<void>;
  onScanHardware: () => Promise<HardwareProfile | null>;
  appendLog: (level: string, line: string) => void;
}

export default function Settings({
  config,
  profile,
  onSaveConfig,
  onScanHardware,
  appendLog,
}: Props) {
  const [draft, setDraft] = useState<VfioDeckConfig>(config);
  const [liveVm, setLiveVm] = useState<VmLiveSummary | null>(null);
  const [knownVms, setKnownVms] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);
  const [scanning, setScanning] = useState(false);

  useEffect(() => {
    setDraft(config);
  }, [config]);

  const refreshLiveVm = useCallback(async (targetName?: string) => {
    try {
      const [info, vms] = await Promise.all([
        invoke<VmLiveSummary>("inspect_live_vm_cmd", {
          vmName: targetName ?? draft.vmName,
        }),
        invoke<string[]>("list_libvirt_vms_cmd").catch(() => [] as string[]),
      ]);
      setLiveVm(info);
      setKnownVms(vms);
    } catch {
      setLiveVm(null);
    }
  }, [draft.vmName]);

  useEffect(() => {
    refreshLiveVm(draft.vmName);
  }, [refreshLiveVm, draft.vmName]);

  const update = <K extends keyof VfioDeckConfig>(key: K, val: VfioDeckConfig[K]) => {
    setDraft((prev) => ({ ...prev, [key]: val }));
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      await onSaveConfig(draft);
      await refreshLiveVm();
    } catch (e) {
      appendLog("err", `保存配置失败: ${String(e)}`);
    } finally {
      setSaving(false);
    }
  };

  const handleScanAndRecommend = async () => {
    setScanning(true);
    try {
      const p = await onScanHardware();
      if (p) {
        setDraft(p.recommendedConfig);
        appendLog("ok", "已根据最新硬件扫描结果填充智能推荐参数，你可以继续微调后点击「保存并同步到系统与 VM」！ ");
      }
    } finally {
      setScanning(false);
    }
  };

  const handleApplyCurrentProfile = () => {
    if (!profile) return;
    setDraft(profile.recommendedConfig);
    appendLog("info", "已将扫描推荐配置载入表单，请核对后点击「保存并同步到系统与 VM」");
  };

  const handleSyncAll = async () => {
    setSaving(true);
    try {
      const res = await invoke<ActionResult>("sync_all_config_cmd", { cfg: draft });
      await onSaveConfig(draft);
      await refreshLiveVm();
      if (res.ok) {
        appendLog("ok", "已同步保存至系统脚本 (/etc/vfio-deck/config.env)、Looking Glass 与 Libvirt 虚拟机 XML！");
      }
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setSaving(false);
    }
  };

  const safeDisks = profile?.disks.filter((d) => d.safeForPassthrough) ?? [];
  const xmlOutOfSync =
    liveVm?.vmDefined &&
    (liveVm.memoryGib !== draft.vmMemoryGib ||
      liveVm.vcpus !== draft.vmVcpus ||
      liveVm.hasHugepages !== draft.enableHugepages);
  const hostMemGib = profile?.totalMemoryGib ?? 32;
  const highHugepageRisk = draft.enableHugepages && draft.vmMemoryGib > Math.max(8, hostMemGib - 6);

  return (
    <div className="page-stack">
      <div className="panel-card">
        <div className="panel-head">
          <div>
            <div className="panel-title">
              <Sliders size={16} className="text-cyan" /> 自主参数调优与硬件配置
            </div>
            <div className="panel-sub">
              所有参数均支持先按本机硬件扫描自动推荐，再由用户完全自主微调；保存后可同步写入{" "}
              <code>/etc/vfio-deck/config.env</code> 并即时生效。
            </div>
          </div>
          <div className="btn-row">
            <button className="tool-btn" onClick={handleScanAndRecommend} disabled={scanning}>
              {scanning ? <Loader2 size={14} className="spin" /> : <Sparkles size={14} />}
              扫描并智能推荐
            </button>
            {profile && (
              <button className="tool-btn" onClick={handleApplyCurrentProfile}>
                <RotateCcw size={14} /> 重置为推荐值
              </button>
            )}
            <button className="tool-btn" onClick={handleSave} disabled={saving}>
              {saving ? <Loader2 size={14} className="spin" /> : <Save size={14} />}
              仅保存草稿
            </button>
            <button
              className="tool-btn primary-solid"
              onClick={handleSyncAll}
              disabled={saving}
              title="保存配置、更新 /etc/vfio-deck/config.env + Looking Glass，并无损同步内存/CPU/大页到 Libvirt 虚拟机 XML"
            >
              {saving ? <Loader2 size={14} className="spin" /> : <CheckCircle2 size={14} />}
              保存并同步到系统与 VM
            </button>
          </div>
        </div>

        {/* Live Libvirt XML Sync Status */}
        {liveVm?.vmDefined && (
          <div className={`alert-box ${xmlOutOfSync ? "warn" : "ok"}`}>
            {xmlOutOfSync ? <AlertTriangle size={17} /> : <CheckCircle2 size={17} />}
            <div className="alert-body">
              <strong>
                Libvirt 虚拟机 ({liveVm.vmName}) 当前实际配置：内存 {liveVm.memoryGib ?? "?"} GiB ·{" "}
                {liveVm.vcpus ?? "?"} vCPU · 2MB 大页：{liveVm.hasHugepages ? "已开启" : "未开启 (memfd)"}
              </strong>
              <div>
                {xmlOutOfSync
                  ? `检测到下方表单（${draft.vmMemoryGib} GiB / ${draft.vmVcpus} vCPU / 大页:${
                      draft.enableHugepages ? "开" : "关"
                    }）尚未写入虚拟机 XML！请点击右上角「保存并同步到系统与 VM」（需在 VM 关机状态执行，不会覆盖你原有的磁盘与安全启动配置）。`
                  : "当前参数与 Libvirt 虚拟机实际 XML 完全一致，下次启动 VM 即按此配置运行。"}
              </div>
            </div>
          </div>
        )}

        {highHugepageRisk && (
          <div className="alert-box warn">
            <AlertTriangle size={17} />
            <div className="alert-body">
              <strong>大页内存提醒（宿主机约 {hostMemGib} GiB）：</strong>
              分配 {draft.vmMemoryGib} GiB 连续 2MB 静态大页后，宿主机 Linux 仅剩约{" "}
              {Math.max(0, hostMemGib - draft.vmMemoryGib)} GiB 内存，容易因内存碎片导致启动分配失败。若要给
              VM 分配 {draft.vmMemoryGib} GiB，建议取消勾选下方的「开启 2MB 动态大页内存」（改用{" "}
              <code>memfd</code> 动态按需占用，实测更稳且不卡宿主机）。
            </div>
          </div>
        )}

        {/* Section 1: Identity & GPU */}
        <div className="form-section">
          <div className="form-section-title">
            <Zap size={14} className="text-cyan" /> 基础环境、发行版与双显卡 PCI 拓扑
          </div>
          <div className="form-grid">
            <label className="field">
              <span>虚拟机名称 (Libvirt Domain)</span>
              <input
                className="text-input"
                value={draft.vmName}
                onChange={(e) => update("vmName", e.target.value)}
              />
              {knownVms.length > 0 && (
                <div className="btn-row" style={{ marginTop: 2 }}>
                  {knownVms.map((vm) => (
                    <button
                      key={vm}
                      type="button"
                      className={`mini-btn ${draft.vmName === vm ? "ok" : ""}`}
                      onClick={() => update("vmName", vm)}
                    >
                      已有: {vm}
                    </button>
                  ))}
                </div>
              )}
            </label>
            <label className="field">
              <span>目标发行版适配策略</span>
              <select
                className="text-input"
                value={draft.distroOverride}
                onChange={(e) => update("distroOverride", e.target.value)}
              >
                <option value="auto">自动检测（当前推荐）</option>
                <option value="arch">Arch Linux / CachyOS / EndeavourOS (Tier 1)</option>
                <option value="fedora">Fedora / Nobara (Tier 2)</option>
                <option value="debian">Debian / Ubuntu / Pop!_OS (Tier 2)</option>
                <option value="opensuse">openSUSE (Tier 2)</option>
              </select>
            </label>
            <label className="field">
              <span>宿主机桌面用户名</span>
              <input
                className="text-input"
                value={draft.hostUser}
                onChange={(e) => update("hostUser", e.target.value)}
              />
            </label>
            <label className="field">
              <span>独显 PCI 地址 (dGPU)</span>
              <input
                className="text-input mono"
                value={draft.gpuPci}
                onChange={(e) => update("gpuPci", e.target.value)}
              />
            </label>
            <label className="field">
              <span>独显伴生音频 PCI 地址</span>
              <input
                className="text-input mono"
                value={draft.audPci}
                onChange={(e) => update("audPci", e.target.value)}
                placeholder="无伴生音频可留空"
              />
            </label>
            <label className="field">
              <span>核显 PCI 地址 (iGPU)</span>
              <input
                className="text-input mono"
                value={draft.igpuPci}
                onChange={(e) => update("igpuPci", e.target.value)}
              />
            </label>
            <label className="field">
              <span>独显厂商</span>
              <select
                className="text-input"
                value={draft.gpuVendor}
                onChange={(e) => update("gpuVendor", e.target.value)}
              >
                <option value="nvidia">NVIDIA (RTX / GTX)</option>
                <option value="amd">AMD (Radeon)</option>
                <option value="intel">Intel (Arc)</option>
              </select>
            </label>
            <label className="field">
              <span>eBPF 屏蔽助手路径 (gpu-helper)</span>
              <input
                className="text-input mono"
                value={draft.gpuHelperBin}
                onChange={(e) => update("gpuHelperBin", e.target.value)}
              />
            </label>
          </div>
          <div className="toggle-row">
            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.enableEbpfShield}
                onChange={(e) => update("enableEbpfShield", e.target.checked)}
              />
              启用内核层 eBPF 独显防占卡屏蔽（推荐 KDE Wayland 双显卡热切开启）
            </label>
            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.enableDaeIntegration}
                onChange={(e) => update("enableDaeIntegration", e.target.checked)}
              />
              启用 dae 透明分流（VM 启动时自动热挂载 virbr0）
            </label>
          </div>
        </div>

        {/* Section 2: CPU, Memory & Thermal */}
        <div className="form-section">
          <div className="form-section-title">
            <Cpu size={14} className="text-emerald" /> 内存大页、CPU 大小核独占与热管稳频调优
          </div>
          <div className="form-grid">
            <label className="field">
              <span>虚拟机内存 (GiB) — 2MB 大页数: {draft.vmMemoryGib * 512}</span>
              <input
                type="number"
                min={4}
                max={256}
                step={2}
                className="text-input"
                value={draft.vmMemoryGib}
                onChange={(e) => update("vmMemoryGib", Number(e.target.value) || 8)}
              />
            </label>
            <label className="field">
              <span>虚拟机 vCPU 数量</span>
              <input
                type="number"
                min={1}
                max={128}
                className="text-input"
                value={draft.vmVcpus}
                onChange={(e) => update("vmVcpus", Number(e.target.value) || 4)}
              />
            </label>
            <label className="field">
              <span>VM 独占 CPU 列表 (如 P-Core: 0-7)</span>
              <input
                className="text-input mono"
                value={draft.vmCpuRange}
                onChange={(e) => update("vmCpuRange", e.target.value)}
              />
            </label>
            <label className="field">
              <span>宿主机隔离保留 CPU (如 E-Core: 8-23)</span>
              <input
                className="text-input mono"
                value={draft.hostCpuRange}
                onChange={(e) => update("hostCpuRange", e.target.value)}
              />
            </label>
            <label className="field">
              <span>P-Core 稳频上限 (MHz，0=不封顶，游戏本推荐 4600)</span>
              <input
                type="number"
                min={0}
                max={6500}
                step={100}
                className="text-input"
                value={draft.pcoreFreqCapMhz}
                onChange={(e) => update("pcoreFreqCapMhz", Number(e.target.value) || 0)}
              />
            </label>
            <label className="field">
              <span>物理地址位宽上限 maxphysaddr (0=不限，Intel 推荐 39)</span>
              <input
                type="number"
                min={0}
                max={48}
                className="text-input"
                value={draft.maxPhysAddrBits}
                onChange={(e) => update("maxPhysAddrBits", Number(e.target.value) || 0)}
              />
            </label>
            <label className="field">
              <span>QEMU Emulator 绑核范围</span>
              <input
                className="text-input mono"
                value={draft.emulatorCpuRange}
                onChange={(e) => update("emulatorCpuRange", e.target.value)}
              />
            </label>
            <label className="field">
              <span>IOThread 1 / 2 绑核范围</span>
              <div className="split-inputs">
                <input
                  className="text-input mono"
                  value={draft.iothread1CpuRange}
                  onChange={(e) => update("iothread1CpuRange", e.target.value)}
                />
                <input
                  className="text-input mono"
                  value={draft.iothread2CpuRange}
                  onChange={(e) => update("iothread2CpuRange", e.target.value)}
                />
              </div>
            </label>
          </div>
          <div className="toggle-row">
            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.enableHugepages}
                onChange={(e) => update("enableHugepages", e.target.checked)}
              />
              开启 2MB 动态大页内存（启动按需分配，关机完全释放）
            </label>
            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.enableCpuIsolation}
                onChange={(e) => update("enableCpuIsolation", e.target.checked)}
              />
              运行时将宿主机 systemd slices 动态隔离至保留核心
            </label>
          </div>
        </div>

        {/* Section 3: Looking Glass & Display */}
        <div className="form-section">
          <div className="form-section-title">
            <Monitor size={14} className="text-cyan" /> Looking Glass &amp; KVMFR 零拷贝画面参数
          </div>
          <div className="form-grid">
            <label className="field">
              <span>KVMFR 共享内存大小 (MiB)</span>
              <select
                className="text-input"
                value={draft.kvmfrSizeMb}
                onChange={(e) => update("kvmfrSizeMb", Number(e.target.value))}
              >
                <option value={32}>32 MiB (1080p SDR)</option>
                <option value={64}>64 MiB (1080p HDR / 1440p SDR)</option>
                <option value={128}>128 MiB (2K / 2.5K 240Hz HDR 推荐)</option>
                <option value={256}>256 MiB (4K HDR 推荐)</option>
              </select>
            </label>
            <label className="field">
              <span>目标分辨率 &amp; 刷新率</span>
              <div className="split-inputs-3">
                <input
                  type="number"
                  className="text-input"
                  value={draft.displayWidth}
                  onChange={(e) => update("displayWidth", Number(e.target.value) || 1920)}
                />
                <input
                  type="number"
                  className="text-input"
                  value={draft.displayHeight}
                  onChange={(e) => update("displayHeight", Number(e.target.value) || 1080)}
                />
                <input
                  type="number"
                  className="text-input"
                  value={draft.displayRefreshHz}
                  onChange={(e) => update("displayRefreshHz", Number(e.target.value) || 60)}
                />
              </div>
            </label>
            <label className="field">
              <span>Looking Glass 捕获切换热键 (escapeKey)</span>
              <select
                className="text-input"
                value={draft.lgEscapeKey}
                onChange={(e) => update("lgEscapeKey", e.target.value)}
              >
                <option value="KEY_F12">KEY_F12 (推荐)</option>
                <option value="KEY_SCROLLLOCK">KEY_SCROLLLOCK</option>
                <option value="KEY_RIGHTCTRL">KEY_RIGHTCTRL</option>
                <option value="KEY_PAUSE">KEY_PAUSE</option>
              </select>
            </label>
            <label className="field">
              <span>looking-glass-client 路径</span>
              <input
                className="text-input mono"
                value={draft.lgClientBin}
                onChange={(e) => update("lgClientBin", e.target.value)}
              />
            </label>
          </div>
          <div className="toggle-row">
            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.lgFractionScale}
                onChange={(e) => update("lgFractionScale", e.target.checked)}
              />
              Wayland 点对点小数缩放 (fractionScale=yes，消除 KDE/GNOME 缩放发糊)
            </label>
            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.lgDoubleBuffer}
                onChange={(e) => update("lgDoubleBuffer", e.target.checked)}
              />
              EGL 双缓冲同步 (doubleBuffer=yes + jitRender=no，高刷更平顺)
            </label>
            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.lgFullscreen}
                onChange={(e) => update("lgFullscreen", e.target.checked)}
              />
              启动即全屏
            </label>
            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.lgShowFps}
                onChange={(e) => update("lgShowFps", e.target.checked)}
              />
              显示 FPS 浮窗
            </label>
          </div>
        </div>

        {/* Section 4: Storage & ACPI */}
        <div className="form-section">
          <div className="form-section-title">
            <HardDrive size={14} className="text-amber" /> 磁盘、共享目录与 ACPI 功耗策略
          </div>
          <div className="form-grid">
            <label className="field">
              <span>系统 qcow2 镜像路径</span>
              <input
                className="text-input mono"
                value={draft.vmDiskPath}
                onChange={(e) => update("vmDiskPath", e.target.value)}
              />
            </label>
            <label className="field">
              <span>新建系统盘容量 (GiB)</span>
              <input
                type="number"
                min={32}
                max={2000}
                className="text-input"
                value={draft.vmDiskSizeGib}
                onChange={(e) => update("vmDiskSizeGib", Number(e.target.value) || 64)}
              />
            </label>
            <label className="field">
              <span>Virtio-FS 共享目录 (宿主机)</span>
              <input
                className="text-input mono"
                value={draft.shareDir}
                onChange={(e) => update("shareDir", e.target.value)}
              />
            </label>
            <label className="field">
              <span>ACPI 注入模式</span>
              <select
                className="text-input"
                value={draft.acpiMode}
                onChange={(e) => update("acpiMode", e.target.value)}
              >
                <option value="nvpcf">完整满血功耗 (ADP1 + BAT0 + NVDA0820)</option>
                <option value="battery_only">仅虚拟电池防 Code 43 (ADP1 + BAT0)</option>
                <option value="none">不注入 ACPI (台式机)</option>
              </select>
            </label>
            <label className="field">
              <span>独立直通游戏盘 by-id（仅允许非系统盘）</span>
              {safeDisks.length > 0 ? (
                <select
                  className="text-input mono"
                  value={draft.gameDiskById}
                  onChange={(e) => update("gameDiskById", e.target.value)}
                >
                  <option value="">-- 不直通物理磁盘 --</option>
                  {safeDisks.map((d) => (
                    <option key={d.path} value={d.byId ?? d.path}>
                      {d.model} ({d.sizeGb} GB) — {d.byId ?? d.path}
                    </option>
                  ))}
                </select>
              ) : (
                <input
                  className="text-input mono"
                  value={draft.gameDiskById}
                  onChange={(e) => update("gameDiskById", e.target.value)}
                  placeholder="/dev/disk/by-id/nvme-..."
                />
              )}
            </label>
            <label className="field">
              <span>游戏盘宿主机挂载点（严禁填 / 或 /boot）</span>
              <input
                className="text-input mono"
                value={draft.dataMountPoint}
                onChange={(e) => update("dataMountPoint", e.target.value)}
              />
            </label>
          </div>
          <div className="toggle-row">
            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.enableGameDisk}
                onChange={(e) => update("enableGameDisk", e.target.checked)}
              />
              启用独立游戏盘直通（启动前自动安全卸载，关机自动挂回）
            </label>
            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.enableVirtiofs}
                onChange={(e) => update("enableVirtiofs", e.target.checked)}
              />
              启用 Virtio-FS 原生高速共享目录
            </label>
            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.enablePipewireAudio}
                onChange={(e) => update("enablePipewireAudio", e.target.checked)}
              />
              启用 PipeWire 低延迟宿主机音频桥接
            </label>
            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.enableSmbiosHost}
                onChange={(e) => update("enableSmbiosHost", e.target.checked)}
              />
              透传宿主机 SMBIOS (smbios mode=&apos;host&apos;)
            </label>
          </div>
        </div>
      </div>
    </div>
  );
}
