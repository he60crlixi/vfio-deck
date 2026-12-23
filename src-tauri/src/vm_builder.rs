use crate::config::VfioDeckConfig;
use crate::probe::expand_cpu_list;
use serde::Serialize;
use std::process::Command;
use uuid::Uuid;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct VmLiveSummary {
    pub vm_name: String,
    pub vm_defined: bool,
    pub memory_gib: Option<u32>,
    pub vcpus: Option<u32>,
    pub has_hugepages: bool,
    pub max_phys_addr_bits: Option<u32>,
}

fn parse_pci_addr(pci: &str) -> Option<(String, String, String, String)> {
    // e.g. "0000:02:00.0"
    let mut parts = pci.split(':');
    let domain = parts.next()?;
    let bus = parts.next()?;
    let slot_fn = parts.next()?;
    let (slot, func) = slot_fn.split_once('.')?;
    Some((
        format!("0x{}", domain),
        format!("0x{}", bus),
        format!("0x{}", slot),
        format!("0x{}", func),
    ))
}

fn detect_uid(user: &str) -> String {
    Command::new("id")
        .args(["-u", user])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "1000".to_string())
}

fn detect_qemu_machine() -> String {
    if let Ok(out) = Command::new("qemu-system-x86_64")
        .args(["-machine", "help"])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("pc-q35-") && trimmed.contains("default") {
                if let Some(m) = trimmed.split_whitespace().next() {
                    return m.to_string();
                }
            }
        }
    }
    "q35".to_string()
}

fn random_mac() -> String {
    let b = Uuid::new_v4();
    let bytes = b.as_bytes();
    format!("52:54:00:{:02x}:{:02x}:{:02x}", bytes[0], bytes[1], bytes[2])
}

/// Generate production-ready or install-mode Libvirt Q35+OVMF+TPM2 XML from `VfioDeckConfig`.
pub fn generate_vm_xml(cfg: &VfioDeckConfig) -> Result<String, String> {
    let is_install = cfg.vm_xml_mode == "install";
    let mem_kib = (cfg.vm_memory_gib as u64) * 1024 * 1024;
    let uid = detect_uid(&cfg.host_user);
    let machine = detect_qemu_machine();
    let vm_uuid = Uuid::new_v4().to_string();
    let mac = random_mac();

    let pinned_cpus = expand_cpu_list(&cfg.vm_cpu_range);
    let vcpu_count = cfg.vm_vcpus.max(1);

    // Build <cputune>
    let mut cputune = String::new();
    if !pinned_cpus.is_empty() {
        cputune.push_str("  <cputune>\n");
        for i in 0..vcpu_count {
            let host_cpu = pinned_cpus[(i as usize) % pinned_cpus.len()];
            cputune.push_str(&format!(
                "    <vcpupin vcpu='{}' cpuset='{}'/>\n",
                i, host_cpu
            ));
        }
        if !cfg.emulator_cpu_range.trim().is_empty() {
            cputune.push_str(&format!(
                "    <emulatorpin cpuset='{}'/>\n",
                cfg.emulator_cpu_range.trim()
            ));
        }
        if !cfg.iothread1_cpu_range.trim().is_empty() {
            cputune.push_str(&format!(
                "    <iothreadpin iothread='1' cpuset='{}'/>\n",
                cfg.iothread1_cpu_range.trim()
            ));
        }
        if !cfg.iothread2_cpu_range.trim().is_empty() {
            cputune.push_str(&format!(
                "    <iothreadpin iothread='2' cpuset='{}'/>\n",
                cfg.iothread2_cpu_range.trim()
            ));
        }
        cputune.push_str("  </cputune>\n");
    }

    // Memory backing (hugepages + shared memfd if virtiofs enabled)
    let memory_backing = match (cfg.enable_hugepages, cfg.enable_virtiofs) {
        (true, true) => {
            "  <memoryBacking>\n    <hugepages/>\n    <source type='memfd'/>\n    <access mode='shared'/>\n  </memoryBacking>\n"
        }
        (true, false) => "  <memoryBacking>\n    <hugepages/>\n  </memoryBacking>\n",
        (false, true) => {
            "  <memoryBacking>\n    <source type='memfd'/>\n    <access mode='shared'/>\n  </memoryBacking>\n"
        }
        (false, false) => "",
    };

    let smbios_xml = if cfg.enable_smbios_host {
        "    <smbios mode='host'/>\n"
    } else {
        ""
    };

    let maxphysaddr_xml = if cfg.max_phys_addr_bits > 0 {
        format!(
            "    <maxphysaddr mode='passthrough' limit='{}'/>\n",
            cfg.max_phys_addr_bits
        )
    } else {
        String::new()
    };

    // Game disk XML
    let game_disk_xml = if cfg.enable_game_disk && !cfg.game_disk_by_id.trim().is_empty() {
        format!(
            r#"    <disk type='block' device='disk'>
      <driver name='qemu' type='raw' cache='none' io='io_uring' discard='unmap' iothread='2'/>
      <source dev='{}'/>
      <target dev='vdb' bus='virtio'/>
      <address type='pci' domain='0x0000' bus='0x05' slot='0x00' function='0x0'/>
    </disk>
"#,
            xml_escape(cfg.game_disk_by_id.trim())
        )
    } else {
        String::new()
    };

    // Windows Installer ISO (Install mode)
    let win_iso_xml = if is_install && !cfg.windows_iso_path.trim().is_empty() {
        format!(
            r#"    <disk type='file' device='cdrom'>
      <driver name='qemu' type='raw'/>
      <source file='{}'/>
      <target dev='sda' bus='sata'/>
      <readonly/>
      <boot order='1'/>
      <address type='drive' controller='0' bus='0' target='0' unit='0'/>
    </disk>
"#,
            xml_escape(cfg.windows_iso_path.trim())
        )
    } else {
        String::new()
    };

    // Tools / VirtIO CD-ROM (sdb, kept present so virsh change-media hot-plug always works!)
    let cdrom_source = if !cfg.virtio_iso_path.trim().is_empty()
        && std::path::Path::new(cfg.virtio_iso_path.trim()).exists()
    {
        format!(
            "      <source file='{}'/>\n",
            xml_escape(cfg.virtio_iso_path.trim())
        )
    } else {
        String::new()
    };
    let tools_cdrom_xml = format!(
        r#"    <disk type='file' device='cdrom'>
      <driver name='qemu' type='raw'/>
{src}      <target dev='sdb' bus='sata'/>
      <readonly/>
      <address type='drive' controller='0' bus='0' target='0' unit='1'/>
    </disk>
"#,
        src = cdrom_source
    );

    // Virtio-FS shared directory
    let virtiofs_xml = if cfg.enable_virtiofs && !cfg.share_dir.trim().is_empty() {
        format!(
            r#"    <filesystem type='mount' accessmode='passthrough'>
      <driver type='virtiofs'/>
      <source dir='{}'/>
      <target dir='VMShare'/>
      <address type='pci' domain='0x0000' bus='0x07' slot='0x00' function='0x0'/>
    </filesystem>
"#,
            xml_escape(cfg.share_dir.trim())
        )
    } else {
        String::new()
    };

    // Audio
    let audio_xml = if cfg.enable_pipewire_audio {
        format!(
            r#"    <sound model='ich9'>
      <audio id='1'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x1b' function='0x0'/>
    </sound>
    <audio id='1' type='pipewire' runtimeDir='/run/user/{uid}'>
      <input name='{vm}-in'/>
      <output name='{vm}-out'/>
    </audio>
"#,
            uid = uid,
            vm = xml_escape(&cfg.vm_name)
        )
    } else {
        String::new()
    };

    // Video & PCI GPU Passthrough
    let (video_xml, hostdev_xml) = if is_install {
        (
            r#"    <video>
      <model type='qxl' ram='65536' vram='65536' vgamem='16384' heads='1' primary='yes'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x01' function='0x0'/>
    </video>
"#
            .to_string(),
            String::new(),
        )
    } else {
        let mut hdev = String::new();
        if let Some((dom, bus, slot, func)) = parse_pci_addr(cfg.gpu_pci.trim()) {
            hdev.push_str(&format!(
                r#"    <hostdev mode='subsystem' type='pci' managed='no'>
      <source>
        <address domain='{dom}' bus='{bus}' slot='{slot}' function='{func}'/>
      </source>
      <address type='pci' domain='0x0000' bus='0x06' slot='0x00' function='0x0' multifunction='on'/>
    </hostdev>
"#,
                dom = dom,
                bus = bus,
                slot = slot,
                func = func
            ));
        }
        if let Some((dom, bus, slot, func)) = parse_pci_addr(cfg.aud_pci.trim()) {
            hdev.push_str(&format!(
                r#"    <hostdev mode='subsystem' type='pci' managed='no'>
      <source>
        <address domain='{dom}' bus='{bus}' slot='{slot}' function='{func}'/>
      </source>
      <address type='pci' domain='0x0000' bus='0x06' slot='0x00' function='0x1'/>
    </hostdev>
"#,
                dom = dom,
                bus = bus,
                slot = slot,
                func = func
            ));
        }
        (
            "    <video>\n      <model type='none'/>\n    </video>\n".to_string(),
            hdev,
        )
    };

    // QEMU commandline args: KVMFR + ACPI SSDT
    let mut qemu_args = String::new();
    let kvmfr_bytes = (cfg.kvmfr_size_mb as u64) * 1024 * 1024;
    if !is_install {
        qemu_args.push_str(&format!(
            r#"    <qemu:arg value='-device'/>
    <qemu:arg value='{{&quot;driver&quot;:&quot;ivshmem-plain&quot;,&quot;id&quot;:&quot;shmem0&quot;,&quot;memdev&quot;:&quot;looking-glass&quot;}}'/>
    <qemu:arg value='-object'/>
    <qemu:arg value='{{&quot;qom-type&quot;:&quot;memory-backend-file&quot;,&quot;id&quot;:&quot;looking-glass&quot;,&quot;mem-path&quot;:&quot;/dev/kvmfr0&quot;,&quot;size&quot;:{size},&quot;share&quot;:true}}'/>
"#,
            size = kvmfr_bytes
        ));
    }
    if cfg.acpi_mode != "none" && !cfg.acpi_ssdt_path.trim().is_empty() {
        qemu_args.push_str(&format!(
            "    <qemu:arg value='-acpitable'/>\n    <qemu:arg value='file={}'/>\n",
            xml_escape(cfg.acpi_ssdt_path.trim())
        ));
    }
    let qemu_cmdline_xml = if qemu_args.is_empty() {
        String::new()
    } else {
        format!("  <qemu:commandline>\n{}  </qemu:commandline>\n", qemu_args)
    };

    let vendor_id = if cfg.hyperv_vendor_id.trim().is_empty() {
        "1234567890ab"
    } else {
        cfg.hyperv_vendor_id.trim()
    };

    let boot_order_hd = if is_install && !cfg.windows_iso_path.trim().is_empty() {
        "      <boot order='2'/>\n"
    } else {
        "      <boot order='1'/>\n"
    };

    let xml = format!(
        r#"<domain type='kvm' xmlns:qemu='http://libvirt.org/schemas/domain/qemu/1.0'>
  <name>{vm_name}</name>
  <uuid>{vm_uuid}</uuid>
  <memory unit='KiB'>{mem_kib}</memory>
  <currentMemory unit='KiB'>{mem_kib}</currentMemory>
{memory_backing}  <vcpu placement='static'>{vcpu_count}</vcpu>
  <iothreads>2</iothreads>
{cputune}  <os firmware='efi'>
    <type arch='x86_64' machine='{machine}'>hvm</type>
    <firmware>
      <feature enabled='no' name='enrolled-keys'/>
      <feature enabled='no' name='secure-boot'/>
    </firmware>
    <loader readonly='yes' type='pflash' format='raw'>{ovmf_code}</loader>
    <nvram template='{ovmf_vars}' templateFormat='raw' format='raw'>/var/lib/libvirt/qemu/nvram/{vm_name}_VARS.fd</nvram>
{smbios_xml}  </os>
  <features>
    <acpi/>
    <apic/>
    <hyperv mode='custom'>
      <relaxed state='on'/>
      <vapic state='on'/>
      <spinlocks state='on' retries='8191'/>
      <vpindex state='on'/>
      <runtime state='on'/>
      <synic state='on'/>
      <stimer state='on'/>
      <reset state='on'/>
      <vendor_id state='on' value='{vendor_id}'/>
      <frequencies state='on'/>
      <tlbflush state='on'/>
      <ipi state='on'/>
    </hyperv>
    <kvm>
      <hidden state='on'/>
    </kvm>
    <vmport state='off'/>
    <ioapic driver='kvm'/>
  </features>
  <cpu mode='host-passthrough' check='none' migratable='off'>
    <topology sockets='1' dies='1' clusters='1' cores='{vcpu_count}' threads='1'/>
    <cache mode='passthrough'/>
{maxphysaddr_xml}    <feature policy='require' name='invtsc'/>
    <feature policy='disable' name='hypervisor'/>
  </cpu>
  <clock offset='localtime'>
    <timer name='rtc' tickpolicy='catchup'/>
    <timer name='pit' tickpolicy='delay'/>
    <timer name='hpet' present='no'/>
    <timer name='hypervclock' present='yes'/>
    <timer name='tsc' present='yes' mode='native'/>
  </clock>
  <on_poweroff>destroy</on_poweroff>
  <on_reboot>restart</on_reboot>
  <on_crash>destroy</on_crash>
  <pm>
    <suspend-to-mem enabled='no'/>
    <suspend-to-disk enabled='no'/>
  </pm>
  <devices>
    <emulator>/usr/bin/qemu-system-x86_64</emulator>
    <disk type='file' device='disk'>
      <driver name='qemu' type='qcow2' cache='none' io='io_uring' discard='unmap' iothread='1'/>
      <source file='{vm_disk}'/>
      <target dev='vda' bus='virtio'/>
{boot_order_hd}      <address type='pci' domain='0x0000' bus='0x04' slot='0x00' function='0x0'/>
    </disk>
{game_disk_xml}{win_iso_xml}{tools_cdrom_xml}{virtiofs_xml}    <controller type='usb' index='0' model='qemu-xhci' ports='15'>
      <address type='pci' domain='0x0000' bus='0x02' slot='0x00' function='0x0'/>
    </controller>
    <controller type='pci' index='0' model='pcie-root'/>
    <controller type='pci' index='1' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='1' port='0x10'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x0' multifunction='on'/>
    </controller>
    <controller type='pci' index='2' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='2' port='0x11'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x1'/>
    </controller>
    <controller type='pci' index='3' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='3' port='0x12'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x2'/>
    </controller>
    <controller type='pci' index='4' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='4' port='0x13'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x3'/>
    </controller>
    <controller type='pci' index='5' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='5' port='0x14'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x4'/>
    </controller>
    <controller type='pci' index='6' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='6' port='0x15'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x5'/>
    </controller>
    <controller type='pci' index='7' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='7' port='0x16'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x6'/>
    </controller>
    <controller type='pci' index='8' model='pcie-root-port'>
      <model name='pcie-root-port'/>
      <target chassis='8' port='0x17'/>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x02' function='0x7'/>
    </controller>
    <controller type='sata' index='0'>
      <address type='pci' domain='0x0000' bus='0x00' slot='0x1f' function='0x2'/>
    </controller>
    <controller type='virtio-serial' index='0'>
      <address type='pci' domain='0x0000' bus='0x03' slot='0x00' function='0x0'/>
    </controller>
    <interface type='network'>
      <mac address='{mac}'/>
      <source network='default'/>
      <model type='virtio'/>
      <address type='pci' domain='0x0000' bus='0x01' slot='0x00' function='0x0'/>
    </interface>
    <channel type='unix'>
      <target type='virtio' name='org.qemu.guest_agent.0'/>
      <address type='virtio-serial' controller='0' bus='0' port='2'/>
    </channel>
    <channel type='spicevmc'>
      <target type='virtio' name='com.redhat.spice.0'/>
      <address type='virtio-serial' controller='0' bus='0' port='1'/>
    </channel>
    <input type='keyboard' bus='usb'>
      <address type='usb' bus='0' port='2'/>
    </input>
    <input type='tablet' bus='usb'>
      <address type='usb' bus='0' port='1'/>
    </input>
    <input type='mouse' bus='ps2'/>
    <input type='keyboard' bus='ps2'/>
    <tpm model='tpm-crb'>
      <backend type='emulator' version='2.0'/>
    </tpm>
    <graphics type='spice' port='5900' autoport='no' listen='127.0.0.1'>
      <listen type='address' address='127.0.0.1'/>
      <image compression='off'/>
    </graphics>
{audio_xml}{video_xml}{hostdev_xml}    <watchdog model='itco' action='reset'/>
    <memballoon model='none'/>
  </devices>
{qemu_cmdline_xml}</domain>
"#,
        vm_name = xml_escape(&cfg.vm_name),
        vm_uuid = vm_uuid,
        mem_kib = mem_kib,
        memory_backing = memory_backing,
        vcpu_count = vcpu_count,
        cputune = cputune,
        machine = machine,
        ovmf_code = xml_escape(&cfg.ovmf_code_path),
        ovmf_vars = xml_escape(&cfg.ovmf_vars_template),
        smbios_xml = smbios_xml,
        vendor_id = xml_escape(vendor_id),
        maxphysaddr_xml = maxphysaddr_xml,
        vm_disk = xml_escape(cfg.vm_disk_path.trim()),
        boot_order_hd = boot_order_hd,
        game_disk_xml = game_disk_xml,
        win_iso_xml = win_iso_xml,
        tools_cdrom_xml = tools_cdrom_xml,
        virtiofs_xml = virtiofs_xml,
        mac = mac,
        audio_xml = audio_xml,
        video_xml = video_xml,
        hostdev_xml = hostdev_xml,
        qemu_cmdline_xml = qemu_cmdline_xml,
    );

    Ok(xml)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\'', "&apos;")
        .replace('"', "&quot;")
}

fn replace_tag_block(xml: &str, open_prefix: &str, close_tag: &str, replacement: &str) -> Option<String> {
    let start = xml.find(open_prefix)?;
    let end_rel = xml[start..].find(close_tag)?;
    let end = start + end_rel + close_tag.len();
    Some(format!("{}{}{}", &xml[..start], replacement, &xml[end..]))
}

fn extract_tag_inner<'a>(xml: &'a str, open_prefix: &str, close_tag: &str) -> Option<(&'a str, &'a str)> {
    let start = xml.find(open_prefix)?;
    let open_end_rel = xml[start..].find('>')?;
    let open_tag = &xml[start..start + open_end_rel + 1];
    let after_open = start + open_end_rel + 1;
    let close_rel = xml[after_open..].find(close_tag)?;
    let inner = xml[after_open..after_open + close_rel].trim();
    Some((open_tag, inner))
}

fn extract_xml_attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    for quote in ['\'', '"'] {
        let needle = format!("{}={}", attr, quote);
        if let Some(pos) = tag.find(&needle) {
            let rest = &tag[pos + needle.len()..];
            if let Some(end) = rest.find(quote) {
                return Some(&rest[..end]);
            }
        }
    }
    None
}

/// Inspect an existing Libvirt domain's inactive XML for live RAM / vCPU / hugepages / maxphysaddr.
pub fn inspect_existing_vm(vm_name: &str) -> (VmLiveSummary, Option<String>) {
    let xml = Command::new("virsh")
        .args(["-c", "qemu:///system", "dumpxml", "--inactive", vm_name])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string());

    let Some(xml_str) = xml else {
        return (
            VmLiveSummary {
                vm_name: vm_name.to_string(),
                vm_defined: false,
                memory_gib: None,
                vcpus: None,
                has_hugepages: false,
                max_phys_addr_bits: None,
            },
            None,
        );
    };

    let memory_gib = extract_tag_inner(&xml_str, "<memory", "</memory>").and_then(|(open, val)| {
        let num = val.parse::<u64>().ok()?;
        let unit = extract_xml_attr(open, "unit").unwrap_or("KiB");
        let gib = match unit {
            "GiB" | "G" => num,
            "MiB" | "M" => (num + 512) / 1024,
            "KiB" | "K" => (num + 524_288) / 1_048_576,
            "b" | "bytes" => (num + 536_870_912) / 1_073_741_824,
            _ => (num + 524_288) / 1_048_576,
        };
        Some(gib as u32)
    });

    let vcpus = extract_tag_inner(&xml_str, "<vcpu", "</vcpu>")
        .and_then(|(_, val)| val.parse::<u32>().ok());

    let has_hugepages = xml_str.contains("<hugepages");

    let max_phys_addr_bits = xml_str.find("<maxphysaddr").and_then(|pos| {
        let end = xml_str[pos..].find('>')?;
        let tag = &xml_str[pos..pos + end + 1];
        extract_xml_attr(tag, "limit")?.parse::<u32>().ok()
    });

    (
        VmLiveSummary {
            vm_name: vm_name.to_string(),
            vm_defined: true,
            memory_gib,
            vcpus,
            has_hugepages,
            max_phys_addr_bits,
        },
        Some(xml_str),
    )
}

/// Surgically patch an existing Libvirt XML with user-tuned memory, hugepages, vCPU/pinning,
/// maxphysaddr, and KVMFR size while preserving UUID, OVMF/SecureBoot, disks, PCI/USB hostdevs, etc.
pub fn patch_existing_vm_xml(existing_xml: &str, cfg: &VfioDeckConfig) -> Result<String, String> {
    let mut xml = existing_xml.to_string();
    let mem_kib = (cfg.vm_memory_gib as u64) * 1024 * 1024;

    // 1. Update <memory> and <currentMemory>
    let new_mem = format!("<memory unit='KiB'>{}</memory>", mem_kib);
    xml = replace_tag_block(&xml, "<memory ", "</memory>", &new_mem)
        .or_else(|| replace_tag_block(&xml, "<memory>", "</memory>", &new_mem))
        .ok_or_else(|| "无法在现有虚拟机 XML 中定位 <memory> 标签".to_string())?;

    let new_cur_mem = format!("<currentMemory unit='KiB'>{}</currentMemory>", mem_kib);
    if let Some(updated) = replace_tag_block(&xml, "<currentMemory ", "</currentMemory>", &new_cur_mem)
        .or_else(|| replace_tag_block(&xml, "<currentMemory>", "</currentMemory>", &new_cur_mem))
    {
        xml = updated;
    }

    // 2. Sync <hugepages/> inside <memoryBacking> without losing <source type='memfd'/> or <access mode='shared'/>
    if let Some(mb_start) = xml.find("<memoryBacking>") {
        if let Some(mb_end_rel) = xml[mb_start..].find("</memoryBacking>") {
            let mb_end = mb_start + mb_end_rel + "</memoryBacking>".len();
            let mb_block = &xml[mb_start..mb_end];
            let has_hp = mb_block.contains("<hugepages");
            if cfg.enable_hugepages && !has_hp {
                let updated_mb = mb_block.replacen(
                    "<memoryBacking>",
                    "<memoryBacking>\n    <hugepages/>",
                    1,
                );
                xml = format!("{}{}{}", &xml[..mb_start], updated_mb, &xml[mb_end..]);
            } else if !cfg.enable_hugepages && has_hp {
                let filtered: Vec<&str> = mb_block
                    .lines()
                    .filter(|l| !l.trim().starts_with("<hugepages"))
                    .collect();
                let updated_mb = filtered.join("\n");
                xml = format!("{}{}{}", &xml[..mb_start], updated_mb, &xml[mb_end..]);
            }
        }
    } else if cfg.enable_hugepages {
        if let Some(pos) = xml.find("</currentMemory>") {
            let ins = pos + "</currentMemory>".len();
            xml.insert_str(ins, "\n  <memoryBacking>\n    <hugepages/>\n  </memoryBacking>");
        }
    }

    // 3. Update <vcpu>, <topology cores='...'>, and <cputune>
    let vcpu_count = cfg.vm_vcpus.max(1);
    let new_vcpu = format!("<vcpu placement='static'>{}</vcpu>", vcpu_count);
    if let Some(updated) = replace_tag_block(&xml, "<vcpu", "</vcpu>", &new_vcpu) {
        xml = updated;
    }

    if let Some(topo_start) = xml.find("<topology ") {
        if let Some(topo_end_rel) = xml[topo_start..].find("/>") {
            let topo_end = topo_start + topo_end_rel + 2;
            let topo_tag = &xml[topo_start..topo_end];
            if let Some(old_cores) = extract_xml_attr(topo_tag, "cores") {
                let updated_topo = topo_tag
                    .replacen(&format!("cores='{}'", old_cores), &format!("cores='{}'", vcpu_count), 1)
                    .replacen(&format!("cores=\"{}\"", old_cores), &format!("cores=\"{}\"", vcpu_count), 1);
                xml = format!("{}{}{}", &xml[..topo_start], updated_topo, &xml[topo_end..]);
            }
        }
    }

    let pinned_cpus = expand_cpu_list(&cfg.vm_cpu_range);
    if !pinned_cpus.is_empty() {
        let mut cputune = String::from("<cputune>\n");
        for i in 0..vcpu_count {
            let host_cpu = pinned_cpus[(i as usize) % pinned_cpus.len()];
            cputune.push_str(&format!("    <vcpupin vcpu='{}' cpuset='{}'/>\n", i, host_cpu));
        }
        if !cfg.emulator_cpu_range.trim().is_empty() {
            cputune.push_str(&format!(
                "    <emulatorpin cpuset='{}'/>\n",
                cfg.emulator_cpu_range.trim()
            ));
        }
        if !cfg.iothread1_cpu_range.trim().is_empty() {
            cputune.push_str(&format!(
                "    <iothreadpin iothread='1' cpuset='{}'/>\n",
                cfg.iothread1_cpu_range.trim()
            ));
        }
        if !cfg.iothread2_cpu_range.trim().is_empty() {
            cputune.push_str(&format!(
                "    <iothreadpin iothread='2' cpuset='{}'/>\n",
                cfg.iothread2_cpu_range.trim()
            ));
        }
        cputune.push_str("  </cputune>");
        if let Some(updated) = replace_tag_block(&xml, "<cputune>", "</cputune>", &cputune) {
            xml = updated;
        }
    }

    // 4. Update <maxphysaddr limit='...'/> if configured
    if cfg.max_phys_addr_bits > 0 {
        let new_mpa = format!(
            "<maxphysaddr mode='passthrough' limit='{}'/>",
            cfg.max_phys_addr_bits
        );
        if let Some(pos) = xml.find("<maxphysaddr") {
            if let Some(end_rel) = xml[pos..].find("/>") {
                xml = format!("{}{}{}", &xml[..pos], new_mpa, &xml[pos + end_rel + 2..]);
            }
        }
    }

    // 5. Update KVMFR memory-backend-file size if present
    let kvmfr_bytes = (cfg.kvmfr_size_mb as u64) * 1024 * 1024;
    if let Some(kvmfr_pos) = xml.find("/dev/kvmfr0") {
        let tail = &xml[kvmfr_pos..];
        if let Some(sz_rel) = tail.find("&quot;size&quot;:") {
            let num_start = kvmfr_pos + sz_rel + "&quot;size&quot;:".len();
            let num_len = xml[num_start..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .count();
            if num_len > 0 {
                xml = format!(
                    "{}{}{}",
                    &xml[..num_start],
                    kvmfr_bytes,
                    &xml[num_start + num_len..]
                );
            }
        }
    }

    Ok(xml)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_production_xml() {
        let cfg = VfioDeckConfig::default();
        let xml = generate_vm_xml(&cfg).unwrap();
        assert!(xml.contains("multifunction='on'"));
        assert!(xml.contains("<model type='none'/>"));
        assert!(xml.contains("ivshmem-plain"));
        assert!(xml.contains("SSDT1.dat"));
        assert!(xml.contains("maxphysaddr mode='passthrough' limit='39'"));
    }

    #[test]
    fn test_generate_install_xml() {
        let mut cfg = VfioDeckConfig::default();
        cfg.vm_xml_mode = "install".to_string();
        cfg.windows_iso_path = "/tmp/win11.iso".to_string();
        let xml = generate_vm_xml(&cfg).unwrap();
        assert!(xml.contains("model type='qxl'"));
        assert!(xml.contains("/tmp/win11.iso"));
        assert!(!xml.contains("ivshmem-plain"));
    }

    #[test]
    fn test_patch_existing_xml_preserves_custom_fields_and_updates_ram() {
        let existing = r#"<domain type='kvm' xmlns:qemu='http://libvirt.org/schemas/domain/qemu/1.0'>
  <name>win11-xlite</name>
  <uuid>acef78b3-23b8-4f92-b31c-0d90499eeb8d</uuid>
  <memory unit='KiB'>16777216</memory>
  <currentMemory unit='KiB'>16777216</currentMemory>
  <memoryBacking>
    <source type='memfd'/>
    <access mode='shared'/>
  </memoryBacking>
  <vcpu placement='static'>8</vcpu>
  <cputune>
    <vcpupin vcpu='0' cpuset='0'/>
  </cputune>
  <os firmware='efi'>
    <loader readonly='yes' secure='yes' type='pflash' format='raw'>/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd</loader>
  </os>
  <features>
    <hyperv mode='custom'>
      <vendor_id state='on' value='B4nX8qL2mT9v'/>
    </hyperv>
  </features>
  <cpu mode='host-passthrough'>
    <topology sockets='1' dies='1' clusters='1' cores='8' threads='1'/>
    <maxphysaddr mode='passthrough' limit='39'/>
  </cpu>
  <qemu:commandline>
    <qemu:arg value='{&quot;qom-type&quot;:&quot;memory-backend-file&quot;,&quot;id&quot;:&quot;looking-glass&quot;,&quot;mem-path&quot;:&quot;/dev/kvmfr0&quot;,&quot;size&quot;:134217728,&quot;share&quot;:true}'/>
  </qemu:commandline>
</domain>"#;

        let mut cfg = VfioDeckConfig::default();
        cfg.vm_memory_gib = 24;
        cfg.enable_hugepages = false;
        cfg.vm_vcpus = 8;
        cfg.kvmfr_size_mb = 128;

        let patched = patch_existing_vm_xml(existing, &cfg).unwrap();
        assert!(patched.contains("<memory unit='KiB'>25165824</memory>"));
        assert!(patched.contains("<currentMemory unit='KiB'>25165824</currentMemory>"));
        assert!(patched.contains("acef78b3-23b8-4f92-b31c-0d90499eeb8d"));
        assert!(patched.contains("OVMF_CODE.secboot.4m.fd"));
        assert!(patched.contains("B4nX8qL2mT9v"));
        assert!(patched.contains("<source type='memfd'/>"));
        assert!(!patched.contains("<hugepages/>"));

        cfg.enable_hugepages = true;
        let patched_hp = patch_existing_vm_xml(existing, &cfg).unwrap();
        assert!(patched_hp.contains("<hugepages/>"));
        assert!(patched_hp.contains("<source type='memfd'/>"));
    }
}
