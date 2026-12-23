use crate::config::VfioDeckConfig;
use crate::rollback::shell_quote;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::process::Command;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct NvpcfExtractedData {
    pub source_table: String,
    pub found_nvda0820: bool,
    pub acbt_eighth_w: u32,
    pub amat_eighth_w: u32,
    pub atpp_raw: u32,
    pub case1_hex: String,
    pub case3_hex: String,
    pub case4_hex: String,
    pub notes: String,
}

impl Default for NvpcfExtractedData {
    fn default() -> Self {
        // Safe ROG/NVIDIA RTX Mobile static fallback buffers (from guide SSDT1_nvpcf.asl)
        Self {
            source_table: "内置通用 NVIDIA NVPCF 静态模板 (建议点击「从本机提取」)".to_string(),
            found_nvda0820: false,
            acbt_eighth_w: 0x0190, // +50W
            amat_eighth_w: 0x00C8, // +25W
            atpp_raw: 0x0168,
            case1_hex: "0x20, 0x03, 0x01, 0x00, 0x25, 0x04, 0x05, 0x01, 0x01, 0x03, 0x00, 0x00, 0x00, 0xA9".to_string(),
            case3_hex: "0x11, 0x04, 0x13, 0x03, 0x00, 0xFF, 0x00, 0x28, 0x2D, 0x2D, 0x33, 0x33, 0x39, 0x39, 0x3F, 0x3F, 0x45, 0x42, 0x4B, 0x46, 0x50, 0xFF, 0xFF, 0x05, 0xFF, 0x00, 0x3C, 0x41, 0x41, 0x46, 0x46, 0x4B, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x30, 0x34, 0x34, 0x3A".to_string(),
            case4_hex: "0x11, 0x04, 0x2E, 0x01, 0x05, 0x00, 0x01, 0x02, 0x03, 0x04, 0x03, 0x01, 0x02, 0x03, 0x00, 0x02, 0x03, 0x04, 0x00, 0x02, 0x03, 0x04, 0x00, 0x02, 0x03, 0x04, 0x00, 0x02, 0x03, 0x04, 0x00, 0x02, 0x03, 0x04, 0x01, 0x02, 0x03, 0x04, 0x02, 0x02, 0x03, 0x04, 0x03, 0x03, 0x03, 0x04, 0x04, 0x04, 0x04, 0x04".to_string(),
            notes: "尚未扫描本机主板 SSDT；点击「扫描本机 ACPI 表」将通过 pkexec 自动读取 /sys/firmware/acpi/tables/SSDT* 并反编译提取本机真实参数。".to_string(),
        }
    }
}

/// Extract NVDA0820 parameters from host `/sys/firmware/acpi/tables/SSDT*` using pkexec + iasl -d.
pub fn extract_host_nvpcf() -> Result<NvpcfExtractedData, String> {
    let tmp_dir = std::env::temp_dir().join(format!("vfio-deck-acpi-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).map_err(|e| format!("创建临时目录失败: {}", e))?;

    let tmp_q = shell_quote(&tmp_dir.to_string_lossy());
    let script = format!(
        r#"set -e
FOUND=""
for f in /sys/firmware/acpi/tables/SSDT*; do
  if grep -aq "NVDA0820" "$f" 2>/dev/null; then
    FOUND="$f"
    break
  fi
done
if [[ -z "$FOUND" ]]; then
  echo "NOT_FOUND"
  exit 0
fi
cp "$FOUND" {tmp}/host_nvpcf.aml
chmod 644 {tmp}/host_nvpcf.aml
echo "FOUND:$FOUND"
"#,
        tmp = tmp_q
    );

    let out = Command::new("pkexec")
        .args(["bash", "-c", &script])
        .output()
        .map_err(|e| format!("无法调用 pkexec 读取 ACPI 表: {}", e))?;

    if !out.status.success() {
        let _ = fs::remove_dir_all(&tmp_dir);
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "读取宿主机 ACPI 表被取消或失败".to_string()
        } else {
            err
        });
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let found_line = stdout.lines().find(|l| l.starts_with("FOUND:"));
    let Some(found_line) = found_line else {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Ok(NvpcfExtractedData {
            source_table: "未在主板 SSDT 中发现 NVDA0820".to_string(),
            found_nvda0820: false,
            notes: "本机固件未包含 NVIDIA NVPCF (NVDA0820)，若为非 NVIDIA 笔记本或台式机，建议选择「仅虚拟电池 (ADP1+BAT0)」或「不注入」。".to_string(),
            ..NvpcfExtractedData::default()
        });
    };

    let source_table = found_line.trim_start_matches("FOUND:").trim().to_string();
    let aml_path = tmp_dir.join("host_nvpcf.aml");

    let decomp = Command::new("iasl")
        .args(["-d", &aml_path.to_string_lossy()])
        .current_dir(&tmp_dir)
        .output()
        .map_err(|e| format!("运行 iasl 反编译失败（请确认已安装 acpica）: {}", e))?;

    if !decomp.status.success() {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(format!(
            "iasl 反编译失败: {}",
            String::from_utf8_lossy(&decomp.stderr)
        ));
    }

    let dsl_path = tmp_dir.join("host_nvpcf.dsl");
    let dsl = fs::read_to_string(&dsl_path)
        .map_err(|e| format!("读取反编译 DSL 文件失败: {}", e))?;
    let _ = fs::remove_dir_all(&tmp_dir);

    let mut data = NvpcfExtractedData::default();
    data.source_table = source_table.clone();
    data.found_nvda0820 = true;

    if let Some(v) = parse_asl_named_int(&dsl, "ACBT") {
        data.acbt_eighth_w = v;
    }
    if let Some(v) = parse_asl_named_int(&dsl, "AMAT") {
        data.amat_eighth_w = v;
    }
    if let Some(v) = parse_asl_named_int(&dsl, "ATPP") {
        data.atpp_raw = v;
    }
    if let Some(buf) = parse_case_buffer(&dsl, "Case (One)") {
        data.case1_hex = buf;
    }
    if let Some(buf) = parse_case_buffer(&dsl, "Case (0x03)") {
        data.case3_hex = buf;
    }
    if let Some(buf) = parse_case_buffer(&dsl, "Case (0x04)") {
        data.case4_hex = buf;
    }

    data.notes = format!(
        "已成功从本机 {} 反编译提取真实 NVDA0820 参数：Base TGP 增量 +{:.1}W (ACBT=0x{:X})，Dynamic Boost +{:.1}W (AMAT=0x{:X})。",
        source_table,
        data.acbt_eighth_w as f64 / 8.0,
        data.acbt_eighth_w,
        data.amat_eighth_w as f64 / 8.0,
        data.amat_eighth_w
    );

    Ok(data)
}

fn parse_asl_named_int(dsl: &str, name: &str) -> Option<u32> {
    let needle = format!("Name ({},", name);
    for line in dsl.lines() {
        if let Some(pos) = line.find(&needle) {
            let after = &line[pos + needle.len()..];
            let token = after.split(')').next()?.trim();
            if let Some(hex) = token.strip_prefix("0x").or_else(|| token.strip_prefix("0X")) {
                if let Ok(v) = u32::from_str_radix(hex.trim(), 16) {
                    return Some(v);
                }
            } else if token == "Zero" {
                return Some(0);
            } else if token == "One" {
                return Some(1);
            } else if let Ok(v) = token.parse::<u32>() {
                return Some(v);
            }
        }
    }
    None
}

fn parse_case_buffer(dsl: &str, case_marker: &str) -> Option<String> {
    let pos = dsl.find(case_marker)?;
    let slice = &dsl[pos..];
    let buf_pos = slice.find("Buffer (")?;
    let after_buf = &slice[buf_pos..];
    let open = after_buf.find('{')?;
    let close = after_buf[open..].find('}')?;
    let inner = &after_buf[open + 1..open + close];
    let bytes: Vec<&str> = inner
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| t.starts_with("0x") || t.starts_with("0X"))
        .collect();
    if bytes.is_empty() {
        None
    } else {
        Some(bytes.join(", "))
    }
}

fn format_hex_buffer(hex_csv: &str) -> (usize, String) {
    let tokens: Vec<&str> = hex_csv
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .collect();
    let count = tokens.len();
    let mut lines = Vec::new();
    for chunk in tokens.chunks(8) {
        lines.push(format!("                                {}", chunk.join(", ")));
    }
    (count, lines.join(",\n"))
}

/// Generate clean self-contained ASL source based on user config and optional extracted host NVPCF data.
pub fn generate_asl_source(cfg: &VfioDeckConfig, extracted: Option<&NvpcfExtractedData>) -> String {
    let base_battery = r#"/*
 * Generated by VFIO Deck — Virtual AC Adapter + Battery (+ optional NVIDIA NVPCF)
 * 编译方法: iasl -p SSDT1 SSDT1.asl
 */
DefinitionBlock ("", "SSDT", 1, "BOCHS ", "BXPCSSDT", 0x00000001)
{
    External (\_SB.PCI0, DeviceObj)

    Scope (\_SB.PCI0)
    {
        Device (ADP1)
        {
            Name (_HID, "ACPI0003")
            Name (_UID, Zero)
            Method (_STA, 0, NotSerialized) { Return (0x0F) }
            Method (_PSR, 0, NotSerialized) { Return (One) }
            Name (_PCL, Package (0x01) { \_SB })
        }

        Device (BAT0)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Name (_UID, Zero)
            Method (_STA, 0, NotSerialized) { Return (0x1F) }
            Method (_BIF, 0, NotSerialized)
            {
                Return (Package (0x0D)
                {
                    0x00000001, 0x00001770, 0x00001770, 0x00000001,
                    0x000039D0, 0x00000258, 0x0000012C, 0x0000003C,
                    0x0000003C, "", "", "LION", ""
                })
            }
            Method (_BST, 0, NotSerialized)
            {
                Return (Package (0x04)
                {
                    0x00000000, 0x00000000, 0x00001770, 0x000039D0
                })
            }
        }
    }
"#;

    if cfg.acpi_mode != "nvpcf" {
        return format!("{}\n}}\n", base_battery);
    }

    let fallback = NvpcfExtractedData::default();
    let nv = extracted.unwrap_or(&fallback);
    let acbt = cfg.nvpcf_acbt_eighth_w;
    let amat = cfg.nvpcf_amat_eighth_w;
    let dbac = if cfg.nvpcf_dynamic_boost { "Zero" } else { "One" };
    let (c1_len, c1_body) = format_hex_buffer(&nv.case1_hex);
    let (c3_len, c3_body) = format_hex_buffer(&nv.case3_hex);
    let (c4_len, c4_body) = format_hex_buffer(&nv.case4_hex);

    format!(
        r#"{base}
    Scope (\_SB)
    {{
        Device (NPCF)
        {{
            Name (_HID, "NVDA0820")
            Name (_UID, "NPCF")

            // 单位：1/8 W。ACBT=0x{acbt:04X} (+{acbt_w:.1}W), AMAT=0x{amat:04X} (+{amat_w:.1}W Dynamic Boost)
            Name (ACBT, 0x{acbt:04X})
            Name (DCBT, Zero)
            Name (DBAC, {dbac})
            Name (DBDC, One)
            Name (AMAT, 0x{amat:04X})
            Name (AMIT, 0xFFB0)
            Name (ATPP, 0x{atpp:04X})
            Name (DTPP, Zero)
            Name (DROS, Zero)

            Method (_STA, 0, NotSerialized) {{ Return (0x0F) }}

            Method (_DSM, 4, Serialized)
            {{
                If ((Arg0 == ToUUID ("36b49710-2483-11e7-9598-0800200c9a66")))
                {{
                    If ((ToInteger (Arg1) != 0x0200))
                    {{
                        Return (0x80000001)
                    }}

                    Switch (ToInteger (Arg2))
                    {{
                        Case (Zero)
                        {{
                            Return (Buffer (0x04) {{ 0x1F, 0x00, 0x00, 0x00 }})
                        }}
                        Case (One)
                        {{
                            Return (Buffer (0x{c1_len:02X})
                            {{
{c1_body}
                            }})
                        }}
                        Case (0x02)
                        {{
                            Name (PBD2, Buffer (0x31) {{ 0x00 }})
                            CreateByteField (PBD2, Zero, PTV2)
                            CreateByteField (PBD2, One, PHB2)
                            CreateByteField (PBD2, 0x02, GSB2)
                            CreateByteField (PBD2, 0x03, CTB2)
                            CreateByteField (PBD2, 0x04, NCE2)
                            PTV2 = 0x25
                            PHB2 = 0x05
                            GSB2 = 0x10
                            CTB2 = 0x1C
                            NCE2 = One
                            CreateWordField (PBD2, 0x05, TGPA)
                            CreateWordField (PBD2, 0x07, TGPD)
                            CreateByteField (PBD2, 0x15, PC01)
                            CreateByteField (PBD2, 0x16, PC02)
                            CreateWordField (PBD2, 0x19, TPPA)
                            CreateWordField (PBD2, 0x1B, TPPD)
                            CreateWordField (PBD2, 0x1D, MAGA)
                            CreateWordField (PBD2, 0x1F, MAGD)
                            CreateWordField (PBD2, 0x21, MIGA)
                            CreateWordField (PBD2, 0x23, MIGD)
                            CreateDWordField (PBD2, 0x25, DROP)
                            CreateField (Arg3, 0x28, 0x02, NIGS)

                            If ((ToInteger (NIGS) == Zero))
                            {{
                                TGPA = ACBT
                                TGPD = DCBT
                                PC01 = Zero
                                PC02 = (DBAC | (DBDC << One))
                                TPPA = ATPP
                                TPPD = DTPP
                                MAGA = AMAT
                                MIGA = AMIT
                                DROP = DROS
                            }}
                            Else
                            {{
                                TGPA = Zero
                                TGPD = Zero
                                PC01 = Zero
                                PC02 = Zero
                                TPPA = Zero
                                TPPD = Zero
                                MAGA = Zero
                                MIGA = Zero
                                MAGD = Zero
                                MIGD = Zero
                            }}
                            Return (PBD2)
                        }}
                        Case (0x03)
                        {{
                            Return (Buffer (0x{c3_len:02X})
                            {{
{c3_body}
                            }})
                        }}
                        Case (0x04)
                        {{
                            Return (Buffer (0x{c4_len:02X})
                            {{
{c4_body}
                            }})
                        }}
                    }}
                    Return (0x80000002)
                }}
                Return (Buffer (One) {{ 0x00 }})
            }}
        }}
    }}
}}
"#,
        base = base_battery,
        acbt = acbt,
        acbt_w = acbt as f64 / 8.0,
        amat = amat,
        amat_w = amat as f64 / 8.0,
        dbac = dbac,
        atpp = nv.atpp_raw,
        c1_len = c1_len,
        c1_body = c1_body,
        c3_len = c3_len,
        c3_body = c3_body,
        c4_len = c4_len,
        c4_body = c4_body,
    )
}

/// Compile ASL source using `iasl` and return the path to compiled `.aml` in a temp directory.
pub fn compile_asl_to_temp(asl_source: &str) -> Result<std::path::PathBuf, String> {
    let tmp_dir = std::env::temp_dir().join(format!("vfio-deck-iasl-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).map_err(|e| format!("创建编译目录失败: {}", e))?;

    let asl_path = tmp_dir.join("SSDT1.asl");
    fs::write(&asl_path, asl_source).map_err(|e| format!("写入 ASL 文件失败: {}", e))?;

    let out = Command::new("iasl")
        .args(["-p", "SSDT1", "SSDT1.asl"])
        .current_dir(&tmp_dir)
        .output()
        .map_err(|e| format!("无法执行 iasl（请先在第 2 步安装 acpica）: {}", e))?;

    let aml_path = tmp_dir.join("SSDT1.aml");
    if !out.status.success() || !aml_path.exists() {
        return Err(format!(
            "iasl 编译失败:\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(aml_path)
}

pub fn ssdt_exists(path: &str) -> bool {
    Path::new(path).exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_asl_contains_expected_devices() {
        let cfg = VfioDeckConfig::default();
        let asl = generate_asl_source(&cfg, None);
        assert!(asl.contains("ACPI0003"));
        assert!(asl.contains("PNP0C0A"));
        assert!(asl.contains("NVDA0820"));
    }

    #[test]
    fn test_generate_asl_battery_only() {
        let mut cfg = VfioDeckConfig::default();
        cfg.acpi_mode = "battery_only".to_string();
        let asl = generate_asl_source(&cfg, None);
        assert!(asl.contains("PNP0C0A"));
        assert!(!asl.contains("NVDA0820"));
    }

    #[test]
    fn test_iasl_compiles_generated_asl() {
        if Command::new("which")
            .arg("iasl")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            let cfg = VfioDeckConfig::default();
            let asl = generate_asl_source(&cfg, None);
            let aml = compile_asl_to_temp(&asl).expect("iasl should compile generated NVPCF ASL");
            assert!(aml.exists());
            if let Some(p) = aml.parent() {
                let _ = fs::remove_dir_all(p);
            }
        }
    }
}
