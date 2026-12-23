export interface SystemStatus {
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
  dataMountPoint: string;
  enableGameDisk: boolean;
  virbr0Active: boolean;
  daeActive: boolean;
  daeVirbr0Attached: boolean;
  shareDir: string;
  shareDirExists: boolean;
  vfioVmInstalled: boolean;
  ssdtInstalled: boolean;
  busy: boolean;
}

export interface LogItem {
  id: number;
  ts: string;
  level: string;
  line: string;
}

export interface ActionResult {
  ok: boolean;
  code: number;
  message: string;
}

export interface GpuHolder {
  pid: number;
  comm: string;
  critical: boolean;
  cmd: string;
}

export interface VfioDeckConfig {
  distroOverride: string;
  vmName: string;
  gpuPci: string;
  audPci: string;
  igpuPci: string;
  gpuVendor: string;
  hostUser: string;
  gpuHelperBin: string;
  enableEbpfShield: boolean;

  vmMemoryGib: number;
  enableHugepages: boolean;

  vmVcpus: number;
  vmCpuRange: string;
  hostCpuRange: string;
  emulatorCpuRange: string;
  iothread1CpuRange: string;
  iothread2CpuRange: string;
  enableCpuIsolation: boolean;
  pcoreFreqCapMhz: number;
  maxPhysAddrBits: number;

  vmDiskPath: string;
  vmDiskSizeGib: number;
  windowsIsoPath: string;
  virtioIsoPath: string;
  enableGameDisk: boolean;
  gameDiskById: string;
  dataMountPoint: string;
  shareDir: string;
  enableVirtiofs: boolean;

  kvmfrSizeMb: number;
  displayWidth: number;
  displayHeight: number;
  displayRefreshHz: number;
  lgFractionScale: boolean;
  lgDoubleBuffer: boolean;
  lgEscapeKey: string;
  lgFullscreen: boolean;
  lgShowFps: boolean;
  lgClientBin: string;

  acpiMode: string; // "nvpcf" | "battery_only" | "none"
  acpiSsdtPath: string;
  nvpcfAcbtEighthW: number;
  nvpcfAmatEighthW: number;
  nvpcfDynamicBoost: boolean;

  enableDaeIntegration: boolean;
  vmXmlMode: string; // "production" | "install"
  enablePipewireAudio: boolean;
  enableSmbiosHost: boolean;
  hypervVendorId: string;
  ovmfCodePath: string;
  ovmfVarsTemplate: string;
}

export interface PackageSpec {
  id: string;
  pkgName: string;
  label: string;
  purpose: string;
  installed: boolean;
  source: string; // "repo" | "aur" | "manual"
  optional: boolean;
}

export interface DistroInfo {
  id: string;
  family: string;
  prettyName: string;
  supportTier: string;
  pkgManager: string;
  aurHelper: string | null;
  ovmfCodePath: string;
  ovmfVarsTemplate: string;
  bootloader: string;
  initramfsTool: string;
  corePackages: PackageSpec[];
  optionalPackages: PackageSpec[];
}

export interface GpuDevice {
  pci: string;
  vendorId: string;
  deviceId: string;
  vendor: string;
  name: string;
  classCode: string;
  driver: string;
  powerState: string;
  iommuGroup: number | null;
  iommuGroupMembers: string[];
  iommuIsolated: boolean;
  audioPci: string | null;
  audioDriver: string | null;
  role: string;
  drmCard: string | null;
  connectedDisplays: string[];
}

export interface CpuTopology {
  modelName: string;
  vendor: string;
  totalLogical: number;
  physicalCores: number;
  hasSmt: boolean;
  isHybrid: boolean;
  pCores: number[];
  eCores: number[];
  pCoreMaxMhz: number;
  eCoreMaxMhz: number;
  physicalAddressBits: number;
  virtualizationSupported: boolean;
}

export interface DisplayProbe {
  desktopEnv: string;
  sessionType: string;
  width: number;
  height: number;
  refreshHz: number;
  scaleFactor: number;
  fractionalScaling: boolean;
}

export interface DiskDevice {
  name: string;
  path: string;
  byId: string | null;
  model: string;
  sizeGb: number;
  tran: string;
  mountPoints: string[];
  fstypes: string[];
  blockedReason: string | null;
  safeForPassthrough: boolean;
}

export interface DiagnosticItem {
  id: string;
  title: string;
  status: string; // "ok" | "warn" | "error" | "info"
  summary: string;
  detail: string;
}

export interface RecommendationNote {
  field: string;
  label: string;
  value: string;
  reason: string;
}

export interface HardwareProfile {
  scannedAt: string;
  distro: DistroInfo;
  chassisIsLaptop: boolean;
  productName: string;
  kernelRelease: string;
  kernelCmdline: string;
  iommuCmdlineOk: boolean;
  iommuGroupsCount: number;
  muxMode: string;
  asusDgpuDisabled: boolean;
  ghelperPersistentMode: string | null;
  ghelperInstalled: boolean;
  kvmfrModuleLoaded: boolean;
  kvmfrDeviceExists: boolean;
  daeInstalled: boolean;
  daeActive: boolean;
  acpiNvpcfDetected: boolean | null;
  acpiSsdtCount: number;
  totalMemoryGib: number;
  cpu: CpuTopology;
  gpus: GpuDevice[];
  display: DisplayProbe;
  disks: DiskDevice[];
  diagnostics: DiagnosticItem[];
  recommendedConfig: VfioDeckConfig;
  recommendations: RecommendationNote[];
}

export interface FileChangePreview {
  path: string;
  label: string;
  requiresRoot: boolean;
  diff: string;
  content: string;
}

export interface ProvisionPreview {
  stage: string;
  summary: string;
  files: FileChangePreview[];
}

export interface NvpcfExtractedData {
  sourceTable: string;
  foundNvda0820: boolean;
  acbtEighthW: number;
  amatEighthW: number;
  atppRaw: number;
  case1Hex: string;
  case3Hex: string;
  case4Hex: string;
  notes: string;
}

export interface VmXmlPreview {
  xml: string;
  diff: string;
  vmDefined: boolean;
  diskExists: boolean;
  ssdtExists: boolean;
}

export interface VmLiveSummary {
  vmName: string;
  vmDefined: boolean;
  memoryGib: number | null;
  vcpus: number | null;
  hasHugepages: boolean;
  maxPhysAddrBits: number | null;
}

export interface GuestPackageItem {
  id: string;
  order: number;
  name: string;
  filename: string;
  description: string;
  sourceUrl: string;
  downloadMode: string;
  optional: boolean;
  cached: boolean;
  cachedPath: string | null;
  sizeBytes: number | null;
  sha256: string | null;
  versionHint: string;
}

export interface DownloadProgressEvent {
  itemId: string;
  percent: number;
  status: string;
  message: string;
}

export interface SnapshotFileEntry {
  originalPath: string;
  backupRelPath: string;
  existed: boolean;
  sha256: string | null;
  requiresRoot: boolean;
}

export interface TransactionSnapshot {
  id: string;
  createdAt: string;
  action: string;
  description: string;
  files: SnapshotFileEntry[];
}

export type PageTab = "dashboard" | "wizard" | "guest" | "settings" | "rollback";
