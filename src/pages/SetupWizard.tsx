import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Cpu,
  Disc,
  Download,
  FileCode2,
  HardDrive,
  Loader2,
  Package,
  RefreshCw,
  Shield,
  Sparkles,
  Wrench,
  Zap,
} from "lucide-react";
import type {
  ActionResult,
  HardwareProfile,
  NvpcfExtractedData,
  ProvisionPreview,
  SystemStatus,
  VfioDeckConfig,
  VmXmlPreview,
} from "../types";
import GuestPackager from "./GuestPackager";

interface Props {
  status: SystemStatus | null;
  config: VfioDeckConfig;
  profile: HardwareProfile | null;
  onScanHardware: () => Promise<HardwareProfile | null>;
  onSaveConfig: (cfg: VfioDeckConfig) => Promise<void>;
  appendLog: (level: string, line: string) => void;
  refreshStatus: () => void;
}

const STEPS = [
  { id: 1, title: "1. 硬件体检与推荐", icon: Sparkles },
  { id: 2, title: "2. 宿主机依赖与 KVMFR", icon: Package },
  { id: 3, title: "3. eBPF 屏蔽与主控脚本", icon: Shield },
  { id: 4, title: "4. ACPI 满血功耗解锁", icon: Zap },
  { id: 5, title: "5. 虚拟机磁盘与 XML", icon: FileCode2 },
  { id: 6, title: "6. Windows 工具下载打包", icon: Disc },
];

export default function SetupWizard({
  status,
  config,
  profile,
  onScanHardware,
  onSaveConfig,
  appendLog,
  refreshStatus,
}: Props) {
  const [step, setStep] = useState(1);
  const [busy, setBusy] = useState<string | null>(null);
  const [iommuGuide, setIommuGuide] = useState("");
  const [hostPreview, setHostPreview] = useState<ProvisionPreview | null>(null);
  const [scriptsPreview, setScriptsPreview] = useState<ProvisionPreview | null>(null);
  const [nvpcfData, setNvpcfData] = useState<NvpcfExtractedData | null>(null);
  const [aslSource, setAslSource] = useState("");
  const [vmPreview, setVmPreview] = useState<VmXmlPreview | null>(null);
  const [customXml, setCustomXml] = useState("");
  const [showXmlDiff, setShowXmlDiff] = useState(false);

  // Auto-scan hardware when first opening Step 1 if not scanned yet
  useEffect(() => {
    if (!profile) {
      onScanHardware();
    }
  }, [profile, onScanHardware]);

  useEffect(() => {
    if (profile) {
      invoke<string>("get_iommu_guide", { cpuVendor: profile.cpu.vendor })
        .then(setIommuGuide)
        .catch(() => {});
    }
  }, [profile]);

  const loadProvisionPreview = async (stage: "host_env" | "scripts_ebpf") => {
    try {
      const p = await invoke<ProvisionPreview>("preview_provision_stage", { stage });
      if (stage === "host_env") setHostPreview(p);
      else setScriptsPreview(p);
    } catch (e) {
      appendLog("err", String(e));
    }
  };

  const loadAslPreview = async (data?: NvpcfExtractedData | null) => {
    try {
      const src = await invoke<string>("preview_acpi_asl", {
        extracted: data ?? nvpcfData ?? null,
      });
      setAslSource(src);
    } catch (e) {
      appendLog("err", String(e));
    }
  };

  const loadVmPreview = async () => {
    try {
      const res = await invoke<VmXmlPreview>("preview_vm_xml");
      setVmPreview(res);
      setCustomXml(res.xml);
    } catch (e) {
      appendLog("err", String(e));
    }
  };

  useEffect(() => {
    if (step === 2) loadProvisionPreview("host_env");
    if (step === 3) loadProvisionPreview("scripts_ebpf");
    if (step === 4) loadAslPreview();
    if (step === 5) loadVmPreview();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [step, config]);

  const handleApplyRecommended = async () => {
    if (!profile) return;
    setBusy("apply_rec");
    try {
      await onSaveConfig(profile.recommendedConfig);
      appendLog("ok", "已应用硬件扫描推荐的最优参数配置！");
    } finally {
      setBusy(null);
    }
  };

  const handleRescanEcoDgpu = async () => {
    setBusy("rescan_pci");
    try {
      await invoke<ActionResult>("rescan_pci_dgpu");
      await onScanHardware();
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const handleInstallPackages = async (packages: string[], useAur: boolean) => {
    setBusy(useAur ? "install_aur" : "install_repo");
    try {
      await invoke<ActionResult>("install_host_packages", { packages, useAur });
      await onScanHardware();
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const handleApplyStage = async (stage: "host_env" | "scripts_ebpf") => {
    setBusy(stage);
    try {
      await invoke<ActionResult>("apply_provision_stage", { stage });
      await loadProvisionPreview(stage);
      refreshStatus();
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const handleExtractNvpcf = async () => {
    setBusy("extract_acpi");
    try {
      const data = await invoke<NvpcfExtractedData>("extract_host_nvpcf_cmd");
      setNvpcfData(data);
      if (data.foundNvda0820) {
        const updated: VfioDeckConfig = {
          ...config,
          acpiMode: "nvpcf",
          nvpcfAcbtEighthW: data.acbtEighthW,
          nvpcfAmatEighthW: data.amatEighthW,
        };
        await onSaveConfig(updated);
      }
      await loadAslPreview(data);
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const handleCompileSsdt = async () => {
    setBusy("compile_ssdt");
    try {
      await invoke<ActionResult>("compile_and_install_ssdt", { aslSource });
      refreshStatus();
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const handleCreateDisk = async () => {
    setBusy("create_disk");
    try {
      await invoke<ActionResult>("create_vm_disk_cmd");
      await loadVmPreview();
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const handleDefineVm = async () => {
    setBusy("define_vm");
    try {
      await invoke<ActionResult>("define_vm_xml_cmd", { xml: customXml });
      await loadVmPreview();
      refreshStatus();
    } catch (e) {
      appendLog("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const handlePickIso = async (field: "windowsIsoPath" | "virtioIsoPath", title: string) => {
    try {
      const p = await invoke<string | null>("pick_local_file", {
        title,
        filter: "*.iso",
      });
      if (p) {
        await onSaveConfig({ ...config, [field]: p });
      }
    } catch (e) {
      appendLog("warn", String(e));
    }
  };

  const missingCore =
    profile?.distro.corePackages.filter((p) => !p.installed && p.source === "repo") ?? [];
  const missingAur =
    profile?.distro.optionalPackages.filter((p) => !p.installed && p.source === "aur") ?? [];

  return (
    <div className="page-stack">
      {/* Stepper Bar */}
      <div className="stepper">
        {STEPS.map((s) => {
          const Icon = s.icon;
          const active = step === s.id;
          const done = step > s.id;
          return (
            <button
              key={s.id}
              className={`step-pill ${active ? "active" : done ? "done" : ""}`}
              onClick={() => setStep(s.id)}
            >
              <Icon size={14} />
              <span>{s.title}</span>
            </button>
          );
        })}
      </div>

      {/* ================= STAGE 1: HARDWARE PROBE & RECOMMENDATIONS ================= */}
      {step === 1 && (
        <div className="panel-card">
          <div className="panel-head">
            <div>
              <div className="panel-title">
                <Sparkles size={16} className="text-cyan" /> 阶段一：宿主机全自动硬件体检 &amp; 智能参数推荐
              </div>
              <div className="panel-sub">
                自动扫描 CPU 大小核拓扑、物理地址位宽、双显卡 IOMMU 分组、MUX/Eco 模式、Wayland
                缩放比例与磁盘分区（强安全拦截系统盘/ESP 分区）。
              </div>
            </div>
            <div className="btn-row">
              <button
                className="tool-btn"
                onClick={() => onScanHardware()}
                disabled={busy !== null}
              >
                <RefreshCw size={14} className={busy ? "spin" : ""} /> 重新扫描硬件
              </button>
              {profile && (
                <button
                  className="tool-btn primary-solid"
                  onClick={handleApplyRecommended}
                  disabled={busy !== null}
                >
                  <Sparkles size={14} /> 一键采纳推荐参数
                </button>
              )}
            </div>
          </div>

          {!profile ? (
            <div className="empty-box">
              <Loader2 size={26} className="spin text-cyan" />
              <div>正在扫描本机硬件与内核拓扑...</div>
            </div>
          ) : (
            <>
              {/* Summary Strip */}
              <div className="info-strip">
                <div>
                  <span className="strip-label">发行版</span>
                  <strong>
                    {profile.distro.prettyName}{" "}
                    <span className="badge ok">
                      {profile.distro.supportTier === "tier1" ? "Tier 1 原生支持" : "Tier 2 适配"}
                    </span>
                  </strong>
                </div>
                <div>
                  <span className="strip-label">机型 &amp; 内核</span>
                  <strong>
                    {profile.productName || "Linux Host"} · {profile.kernelRelease}
                  </strong>
                </div>
                <div>
                  <span className="strip-label">CPU &amp; 内存</span>
                  <strong>
                    {profile.cpu.totalLogical} 核 (
                    {profile.cpu.isHybrid
                      ? `${profile.cpu.pCores.length}P + ${profile.cpu.eCores.length}E`
                      : "均质"}
                    ) · {profile.totalMemoryGib} GiB
                  </strong>
                </div>
                <div>
                  <span className="strip-label">显示器 &amp; 缩放</span>
                  <strong>
                    {profile.display.width}×{profile.display.height}@{profile.display.refreshHz}Hz ·{" "}
                    {profile.display.scaleFactor.toFixed(2)}×
                  </strong>
                </div>
              </div>

              {/* Eco Mode Warning */}
              {profile.asusDgpuDisabled && (
                <div className="alert-box danger">
                  <AlertTriangle size={18} />
                  <div className="alert-body">
                    <strong>检测到 ASUS Eco 断电模式 (dgpu_disable=1)！</strong>
                    <div>
                      当前独显已被固件从 PCI 总线断电移除，无法进行直通。请先切回 Standard/Hybrid
                      模式（并关闭 G-Helper 持久 Eco），或点击右侧按钮立即尝试唤醒并重新扫描 PCI 总线。
                    </div>
                  </div>
                  <button
                    className="tool-btn danger-solid"
                    disabled={busy !== null}
                    onClick={handleRescanEcoDgpu}
                  >
                    {busy === "rescan_pci" ? <Loader2 size={14} className="spin" /> : <Zap size={14} />}
                    立即唤醒独显并重扫
                  </button>
                </div>
              )}

              {/* Diagnostics Checklist */}
              <div className="diag-grid">
                {profile.diagnostics.map((d) => (
                  <div key={d.id} className={`diag-card ${d.status}`}>
                    <div className="diag-head">
                      <span className="diag-title">{d.title}</span>
                      <span
                        className={`badge ${
                          d.status === "ok"
                            ? "ok"
                            : d.status === "error"
                            ? "danger"
                            : "warn"
                        }`}
                      >
                        {d.summary}
                      </span>
                    </div>
                    <div className="diag-detail">{d.detail}</div>
                  </div>
                ))}
              </div>

              {/* Detected GPUs */}
              <div className="sub-section">
                <div className="sub-title">
                  <Cpu size={14} /> 显卡与 IOMMU 分组探测 ({profile.gpus.length} 块)
                </div>
                <div className="gpu-list">
                  {profile.gpus.map((g) => (
                    <div key={g.pci} className="gpu-row">
                      <div>
                        <div className="gpu-row-title">
                          <span className={`badge ${g.role === "dgpu" ? "info" : "muted"}`}>
                            {g.role === "dgpu" ? "独显 dGPU" : "核显 iGPU"}
                          </span>
                          <code>{g.pci}</code>
                          <strong>{g.name}</strong>
                          <span className="badge muted">驱动: {g.driver}</span>
                        </div>
                        <div className="gpu-row-sub">
                          IOMMU Group: {g.iommuGroup ?? "未启用"} (
                          {g.iommuIsolated ? "独立隔离 ✅" : `含 ${g.iommuGroupMembers.length} 个设备`})
                          {g.audioPci ? ` · 伴生音频: ${g.audioPci}` : ""}
                          {g.connectedDisplays.length > 0
                            ? ` · 已连显示器: ${g.connectedDisplays.join(", ")}`
                            : ""}
                        </div>
                      </div>
                      {g.role === "dgpu" && (
                        <button
                          className="mini-btn ok"
                          onClick={() =>
                            onSaveConfig({
                              ...config,
                              gpuPci: g.pci,
                              audPci: g.audioPci ?? "",
                              gpuVendor: g.vendor,
                            })
                          }
                        >
                          设为直通卡
                        </button>
                      )}
                    </div>
                  ))}
                </div>
              </div>

              {/* Recommendations Table */}
              <div className="sub-section">
                <div className="sub-title">
                  <Sparkles size={14} /> 根据本机扫描生成的智能推荐配置（可随时在「参数配置」微调）
                </div>
                <div className="rec-list">
                  {profile.recommendations.map((r) => (
                    <div key={r.field} className="rec-item">
                      <div className="rec-head">
                        <strong>{r.label}</strong>
                        <code className="rec-val">{r.value}</code>
                      </div>
                      <div className="rec-reason">{r.reason}</div>
                    </div>
                  ))}
                </div>
              </div>

              {/* Safe Disks Preview */}
              <div className="sub-section">
                <div className="sub-title">
                  <HardDrive size={14} /> 物理磁盘安全评估（强制拦截宿主机系统/引导盘）
                </div>
                <div className="disk-list">
                  {profile.disks.map((d) => (
                    <div key={d.path} className={`disk-row ${d.safeForPassthrough ? "safe" : "blocked"}`}>
                      <div>
                        <strong>
                          {d.model} ({d.sizeGb} GB)
                        </strong>{" "}
                        <code>{d.byId ?? d.path}</code>
                        <div className="pkg-desc">
                          挂载点: {d.mountPoints.length ? d.mountPoints.join(", ") : "未挂载"} ·{" "}
                          {d.blockedReason ?? "未发现宿主机系统分区，可安全作为游戏直通盘"}
                        </div>
                      </div>
                      {d.safeForPassthrough ? (
                        <button
                          className="mini-btn ok"
                          onClick={() =>
                            onSaveConfig({
                              ...config,
                              enableGameDisk: true,
                              gameDiskById: d.byId ?? d.path,
                              dataMountPoint: d.mountPoints[0] ?? config.dataMountPoint,
                            })
                          }
                        >
                          选为游戏盘
                        </button>
                      ) : (
                        <span className="badge danger">禁止直通</span>
                      )}
                    </div>
                  ))}
                </div>
              </div>
            </>
          )}
        </div>
      )}

      {/* ================= STAGE 2: HOST PACKAGES & KVMFR ================= */}
      {step === 2 && (
        <div className="panel-card">
          <div className="panel-head">
            <div>
              <div className="panel-title">
                <Package size={16} className="text-cyan" /> 阶段二：宿主机依赖分步安装 &amp; KVMFR / Libvirt 部署
              </div>
              <div className="panel-sub">
                已自动识别为 <strong>{profile?.distro.prettyName ?? "Arch Linux"}</strong>（包管理器：
                <code>{profile?.distro.pkgManager ?? "pacman"}</code>
                {profile?.distro.aurHelper ? ` + AUR: ${profile.distro.aurHelper}` : ""}）。所有系统文件修改前均提供
                Diff 预览并自动创建回滚快照。
              </div>
            </div>
            <div className="btn-row">
              {missingCore.length > 0 && (
                <button
                  className="tool-btn primary-solid"
                  disabled={busy !== null}
                  onClick={() =>
                    handleInstallPackages(
                      missingCore.map((p) => p.pkgName),
                      false
                    )
                  }
                >
                  {busy === "install_repo" ? <Loader2 size={14} className="spin" /> : <Download size={14} />}
                  一键安装 {missingCore.length} 个缺失官方依赖
                </button>
              )}
              {missingAur.length > 0 && profile?.distro.aurHelper && (
                <button
                  className="tool-btn warn-solid"
                  disabled={busy !== null}
                  onClick={() =>
                    handleInstallPackages(
                      missingAur.map((p) => p.pkgName),
                      true
                    )
                  }
                >
                  {busy === "install_aur" ? <Loader2 size={14} className="spin" /> : <Download size={14} />}
                  通过 {profile.distro.aurHelper} 安装 AUR 组件
                </button>
              )}
            </div>
          </div>

          {/* Core & Optional Package Checklist */}
          <div className="pkg-grid">
            {[...(profile?.distro.corePackages ?? []), ...(profile?.distro.optionalPackages ?? [])].map(
              (pkg) => (
                <div key={pkg.id} className="pkg-chip-card">
                  <div className="pkg-chip-top">
                    <strong>{pkg.label}</strong>
                    <span className={`badge ${pkg.installed ? "ok" : pkg.optional ? "muted" : "warn"}`}>
                      {pkg.installed ? "已安装" : pkg.source.toUpperCase()}
                    </span>
                  </div>
                  <div className="pkg-desc">
                    <code>{pkg.pkgName}</code> · {pkg.purpose}
                  </div>
                  {!pkg.installed && (pkg.source === "repo" || (pkg.source === "aur" && profile?.distro.aurHelper)) && (
                    <button
                      className="mini-btn ok"
                      disabled={busy !== null}
                      onClick={() => handleInstallPackages([pkg.pkgName], pkg.source === "aur")}
                    >
                      单独安装 {pkg.pkgName}
                    </button>
                  )}
                </div>
              )
            )}
          </div>

          {/* IOMMU Bootloader Guide if missing */}
          {profile && !profile.iommuCmdlineOk && iommuGuide && (
            <div className="alert-box warn">
              <AlertTriangle size={18} />
              <div className="alert-body">
                <strong>引导器 IOMMU 内核参数指引（需手动确认以保安全）：</strong>
                <pre className="code-mini">{iommuGuide}</pre>
              </div>
            </div>
          )}

          {/* Diff Preview for KVMFR, udev, qemu.conf, looking-glass client.ini */}
          {hostPreview && (
            <div className="sub-section">
              <div className="sub-title-row">
                <span className="sub-title">
                  <Wrench size={14} /> 即将写入的宿主机配置文件预览（自动备份后应用）
                </span>
                <button
                  className="tool-btn primary-solid"
                  disabled={busy !== null}
                  onClick={() => handleApplyStage("host_env")}
                >
                  {busy === "host_env" ? <Loader2 size={14} className="spin" /> : <CheckCircle2 size={14} />}
                  确认并部署宿主机虚拟化环境
                </button>
              </div>
              <div className="diff-list">
                {hostPreview.files.map((f) => (
                  <details key={f.path} className="diff-card" open={f.path.includes("kvmfr") || f.path.includes("client.ini")}>
                    <summary>
                      <span>
                        <strong>{f.label}</strong> — <code>{f.path}</code>
                      </span>
                      <span className={`badge ${f.requiresRoot ? "warn" : "ok"}`}>
                        {f.requiresRoot ? "pkexec 特权写入" : "用户目录"}
                      </span>
                    </summary>
                    <pre className="diff-pre">{f.diff}</pre>
                  </details>
                ))}
              </div>
            </div>
          )}
        </div>
      )}

      {/* ================= STAGE 3: eBPF SHIELD & PARAMETERIZED VFIO-VM ================= */}
      {step === 3 && (
        <div className="panel-card">
          <div className="panel-head">
            <div>
              <div className="panel-title">
                <Shield size={16} className="text-cyan" /> 阶段三：开机 eBPF 独显防占卡 &amp; 通用热切主控脚本部署
              </div>
              <div className="panel-sub">
                部署读取 <code>/etc/vfio-deck/config.env</code> 的通用参数化 <code>/usr/local/bin/vfio-vm</code>、
                免密 <code>sudoers</code> 规则，以及在 <code>nvidia-modprobe</code> 预建 19 个设备节点后开启的
                eBPF 开机屏蔽服务（彻底避免 KDE Wayland 占卡与黑屏）。
              </div>
            </div>
            <button
              className="tool-btn primary-solid"
              disabled={busy !== null}
              onClick={() => handleApplyStage("scripts_ebpf")}
            >
              {busy === "scripts_ebpf" ? <Loader2 size={14} className="spin" /> : <Shield size={14} />}
              备份并一键部署主控脚本与 eBPF 服务
            </button>
          </div>

          {!profile?.ghelperInstalled && (
            <div className="alert-box warn">
              <AlertTriangle size={18} />
              <div className="alert-body">
                <strong>提示：未检测到 /usr/local/lib/ghelper/gpu-helper</strong>
                <div>
                  如果你使用笔记本双显卡热切，建议先安装 G-Helper Linux 的 eBPF helper 以实现内核级零占卡屏蔽；如果未安装，
                  <code>vfio-vm</code> 仍会自动降级为普通卸载驱动 + 占卡进程扫描模式正常运行。
                </div>
              </div>
            </div>
          )}

          {scriptsPreview && (
            <div className="diff-list">
              {scriptsPreview.files.map((f) => (
                <details
                  key={f.path}
                  className="diff-card"
                  open={f.path.includes("config.env") || f.path.includes("sudoers")}
                >
                  <summary>
                    <span>
                      <strong>{f.label}</strong> — <code>{f.path}</code>
                    </span>
                    <span className="badge warn">pkexec 特权写入</span>
                  </summary>
                  <pre className="diff-pre">{f.diff}</pre>
                </details>
              ))}
            </div>
          )}
        </div>
      )}

      {/* ================= STAGE 4: ACPI VIRTUAL BATTERY & FULL-POWER UNLOCK ================= */}
      {step === 4 && (
        <div className="panel-card">
          <div className="panel-head">
            <div>
              <div className="panel-title">
                <Zap size={16} className="text-amber" /> 阶段四：ACPI 虚拟电池（防 Code 43）&amp; 笔记本满血功耗解锁
              </div>
              <div className="panel-sub">
                自动反编译本机 <code>/sys/firmware/acpi/tables/SSDT*</code> 提取真实{" "}
                <code>NVDA0820 (NVPCF)</code> 功耗表并注入 <code>ADP1 + BAT0</code>，解决笔记本直通
                Code 43 与 VBIOS 保底 65W 锁死问题。
              </div>
            </div>
            <div className="btn-row">
              <button
                className="tool-btn warn-solid"
                disabled={busy !== null}
                onClick={handleExtractNvpcf}
              >
                {busy === "extract_acpi" ? <Loader2 size={14} className="spin" /> : <Sparkles size={14} />}
                从本机主板固件提取 NVDA0820
              </button>
              <button
                className="tool-btn primary-solid"
                disabled={busy !== null || config.acpiMode === "none"}
                onClick={handleCompileSsdt}
              >
                {busy === "compile_ssdt" ? <Loader2 size={14} className="spin" /> : <Zap size={14} />}
                iasl 编译并安装至 {config.acpiSsdtPath}
              </button>
            </div>
          </div>

          {nvpcfData && (
            <div className={`alert-box ${nvpcfData.foundNvda0820 ? "ok" : "warn"}`}>
              <CheckCircle2 size={18} />
              <div className="alert-body">
                <strong>来源：{nvpcfData.sourceTable}</strong>
                <div>{nvpcfData.notes}</div>
              </div>
            </div>
          )}

          {/* Tunable ACPI Controls */}
          <div className="form-grid">
            <label className="field">
              <span>ACPI 注入模式</span>
              <select
                className="text-input"
                value={config.acpiMode}
                onChange={(e) => onSaveConfig({ ...config, acpiMode: e.target.value })}
              >
                <option value="nvpcf">完整满血功耗 (ADP1 + BAT0 + NVDA0820)</option>
                <option value="battery_only">仅虚拟电池安全模板 (ADP1 + BAT0)</option>
                <option value="none">跳过（台式机显卡不需要）</option>
              </select>
            </label>
            {config.acpiMode === "nvpcf" && (
              <>
                <label className="field">
                  <span>Base TGP 增量 ACBT (+{(config.nvpcfAcbtEighthW / 8).toFixed(1)} W)</span>
                  <input
                    type="number"
                    min={0}
                    max={800}
                    step={40}
                    className="text-input"
                    value={config.nvpcfAcbtEighthW}
                    onChange={(e) =>
                      onSaveConfig({
                        ...config,
                        nvpcfAcbtEighthW: Number(e.target.value) || 0,
                      })
                    }
                  />
                </label>
                <label className="field">
                  <span>Dynamic Boost 增量 AMAT (+{(config.nvpcfAmatEighthW / 8).toFixed(1)} W)</span>
                  <input
                    type="number"
                    min={0}
                    max={400}
                    step={40}
                    className="text-input"
                    value={config.nvpcfAmatEighthW}
                    onChange={(e) =>
                      onSaveConfig({
                        ...config,
                        nvpcfAmatEighthW: Number(e.target.value) || 0,
                      })
                    }
                  />
                </label>
                <label className="field">
                  <span>AC Dynamic Boost 开关</span>
                  <select
                    className="text-input"
                    value={config.nvpcfDynamicBoost ? "on" : "off"}
                    onChange={(e) =>
                      onSaveConfig({ ...config, nvpcfDynamicBoost: e.target.value === "on" })
                    }
                  >
                    <option value="on">开启 Dynamic Boost (DBAC=Zero，满血上限)</option>
                    <option value="off">恒定 Base TGP (DBAC=One，温控更稳)</option>
                  </select>
                </label>
              </>
            )}
          </div>

          {config.acpiMode !== "none" && (
            <div className="sub-section">
              <div className="sub-title">
                生成的 ASL 源码预览（可直接编辑，随后点击右上角 iasl 编译安装）
              </div>
              <textarea
                className="code-editor"
                rows={14}
                value={aslSource}
                onChange={(e) => setAslSource(e.target.value)}
              />
            </div>
          )}
        </div>
      )}

      {/* ================= STAGE 5: VM DISK & LIBVIRT XML BUILDER ================= */}
      {step === 5 && (
        <div className="panel-card">
          <div className="panel-head">
            <div>
              <div className="panel-title">
                <FileCode2 size={16} className="text-cyan" /> 阶段五：虚拟磁盘创建 &amp; Libvirt Q35+OVMF+TPM2 XML 构建
              </div>
              <div className="panel-sub">
                一键切换「首次安装模式 (QXL + Windows ISO)」与「正式满血直通模式 (永久移除 QXL +
                独显 multifunction + KVMFR + SSDT1 + Virtio-FS)」。
              </div>
            </div>
            <div className="btn-row">
              {!vmPreview?.diskExists && (
                <button
                  className="tool-btn warn-solid"
                  disabled={busy !== null}
                  onClick={handleCreateDisk}
                >
                  {busy === "create_disk" ? <Loader2 size={14} className="spin" /> : <HardDrive size={14} />}
                  创建 {config.vmDiskSizeGib}G qcow2 系统盘
                </button>
              )}
              <button
                className="tool-btn primary-solid"
                disabled={busy !== null}
                onClick={handleDefineVm}
              >
                {busy === "define_vm" ? <Loader2 size={14} className="spin" /> : <CheckCircle2 size={14} />}
                备份并写入 Libvirt (virsh define)
              </button>
            </div>
          </div>

          <div className="form-grid">
            <label className="field">
              <span>XML 运行模式（支持装完系统后一键切换！）</span>
              <select
                className="text-input"
                value={config.vmXmlMode}
                onChange={(e) => onSaveConfig({ ...config, vmXmlMode: e.target.value })}
              >
                <option value="install">阶段 A：系统安装模式（临时 QXL + Windows ISO，不直通独显）</option>
                <option value="production">阶段 B：正式直通模式（移除 QXL + 独显直通 + KVMFR + SSDT1）</option>
              </select>
            </label>
            <label className="field">
              <span>系统盘镜像状态</span>
              <div className="status-field">
                <code>{config.vmDiskPath}</code>
                <span className={`badge ${vmPreview?.diskExists ? "ok" : "warn"}`}>
                  {vmPreview?.diskExists ? "镜像已存在" : "待创建"}
                </span>
              </div>
            </label>
            {config.vmXmlMode === "install" && (
              <label className="field">
                <span>Windows 11 安装镜像 (.iso)</span>
                <div className="inline-input-row">
                  <input
                    className="text-input mono"
                    value={config.windowsIsoPath}
                    placeholder="/path/to/Win11.iso"
                    onChange={(e) => onSaveConfig({ ...config, windowsIsoPath: e.target.value })}
                  />
                  <button
                    className="mini-btn"
                    onClick={() => handlePickIso("windowsIsoPath", "选择 Windows 11 ISO 镜像")}
                  >
                    浏览
                  </button>
                </div>
              </label>
            )}
            <label className="field">
              <span>VirtIO 驱动光盘路径 (virtio-win.iso，可选)</span>
              <div className="inline-input-row">
                <input
                  className="text-input mono"
                  value={config.virtioIsoPath}
                  onChange={(e) => onSaveConfig({ ...config, virtioIsoPath: e.target.value })}
                />
                <button
                  className="mini-btn"
                  onClick={() => handlePickIso("virtioIsoPath", "选择 virtio-win.iso")}
                >
                  浏览
                </button>
              </div>
            </label>
          </div>

          <div className="sub-section">
            <div className="sub-title-row">
              <span className="sub-title">
                Libvirt Domain XML {vmPreview?.vmDefined ? "（已存在同名 VM，定义将更新配置并自动快照原 XML）" : "（新建）"}
              </span>
              <button className="mini-btn" onClick={() => setShowXmlDiff((v) => !v)}>
                {showXmlDiff ? "切换到完整 XML 编辑" : "查看与现有 XML 差异 Diff"}
              </button>
            </div>
            {showXmlDiff ? (
              <pre className="diff-pre tall">{vmPreview?.diff ?? ""}</pre>
            ) : (
              <textarea
                className="code-editor"
                rows={15}
                value={customXml}
                onChange={(e) => setCustomXml(e.target.value)}
              />
            )}
          </div>
        </div>
      )}

      {/* ================= STAGE 6: WINDOWS GUEST PACKAGER ================= */}
      {step === 6 && <GuestPackager status={status} appendLog={appendLog} embedded />}

      {/* Bottom Wizard Navigation */}
      <div className="wizard-nav">
        <button
          className="tool-btn"
          disabled={step === 1}
          onClick={() => setStep((s) => Math.max(1, s - 1))}
        >
          <ChevronLeft size={15} /> 上一步
        </button>
        <span className="wizard-step-hint">
          第 {step} / {STEPS.length} 阶段 · 随时可点上方步骤栏任意跳转
        </span>
        <button
          className="tool-btn primary-solid"
          disabled={step === STEPS.length}
          onClick={() => setStep((s) => Math.min(STEPS.length, s + 1))}
        >
          下一步 <ChevronRight size={15} />
        </button>
      </div>
    </div>
  );
}
