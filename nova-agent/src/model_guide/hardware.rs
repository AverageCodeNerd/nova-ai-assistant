//! What this computer has: memory, processor, graphics cards and free disk.
//!
//! Everything is read locally and only answered over NOVA's own API. Anything
//! that can't be read is reported as unknown rather than guessed.

use serde::Serialize;
use std::path::PathBuf;
use std::time::Duration;
use tokio::process::Command;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
/// Graphics chips with this little memory of their own are built into the
/// processor and share normal RAM.
const INTEGRATED_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Gpu {
    pub name: String,
    /// `nvidia`, `amd`, `intel` or `other`.
    pub vendor: &'static str,
    /// `None` when the driver doesn't say.
    pub memory_bytes: Option<u64>,
    pub integrated: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Hardware {
    pub cpu: Option<String>,
    pub ram_bytes: Option<u64>,
    /// Apple silicon: the graphics chip uses normal memory.
    pub unified_memory: bool,
    pub gpus: Vec<Gpu>,
}

/// Run a fixed system command and return its output, or `None` if it is
/// missing, fails or hangs.
async fn output(program: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let result = tokio::time::timeout(COMMAND_TIMEOUT, command.output())
        .await
        .ok()?
        .ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).into_owned())
}

fn vendor_from_name(name: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    if name.contains("nvidia") || name.contains("geforce") || name.contains("quadro") {
        "nvidia"
    } else if name.contains("amd") || name.contains("radeon") {
        "amd"
    } else if name.contains("intel") {
        "intel"
    } else {
        "other"
    }
}

/// `nvidia-smi --query-gpu=name,memory.total --format=csv,noheader,nounits`
fn parse_nvidia_smi(text: &str) -> Vec<Gpu> {
    text.lines()
        .filter_map(|line| {
            let (name, mib) = line.rsplit_once(',')?;
            Some(Gpu {
                name: name.trim().to_string(),
                vendor: "nvidia",
                memory_bytes: mib.trim().parse::<u64>().ok().map(|m| m * 1024 * 1024),
                integrated: false,
            })
        })
        .collect()
}

async fn nvidia_gpus() -> Vec<Gpu> {
    output(
        "nvidia-smi",
        &[
            "--query-gpu=name,memory.total",
            "--format=csv,noheader,nounits",
        ],
    )
    .await
    .map(|text| parse_nvidia_smi(&text))
    .unwrap_or_default()
}

/// Product name from the system's `pci.ids` list, e.g. "Radeon RX 9070".
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn pci_name(ids: &str, vendor: &str, device: &str) -> Option<String> {
    let mut in_vendor = false;
    for line in ids.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            if in_vendor {
                return None;
            }
            in_vendor = line.starts_with(vendor);
        } else if in_vendor && !line.starts_with("\t\t") {
            if let Some(name) = line.trim_start().strip_prefix(device) {
                let name = name.trim();
                let product = name
                    .rsplit_once('[')
                    .and_then(|(_, rest)| rest.strip_suffix(']'));
                return Some(product.unwrap_or(name).to_string());
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
mod system {
    use super::*;
    use std::fs;

    fn field(text: &str, key: &str) -> Option<String> {
        text.lines()
            .find(|line| line.starts_with(key))
            .and_then(|line| line.split_once(':'))
            .map(|(_, value)| value.trim().to_string())
    }

    fn read_trimmed(path: PathBuf) -> Option<String> {
        fs::read_to_string(path).ok().map(|s| s.trim().to_string())
    }

    pub async fn detect() -> Hardware {
        let ram_bytes = fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|text| field(&text, "MemTotal"))
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .map(|kib| kib * 1024);
        let cpu = fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|text| field(&text, "model name"));

        let ids = ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids"]
            .iter()
            .find_map(|path| fs::read(path).ok())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default();
        let mut gpus = Vec::new();
        let mut nvidia_cards = Vec::new();
        let mut cards: Vec<PathBuf> = fs::read_dir("/sys/class/drm")
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            // `card1`, not its connectors such as `card1-DP-1`.
            .filter(|path| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_prefix("card"))
                    .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            })
            .collect();
        cards.sort();
        for card in cards {
            let device_dir = card.join("device");
            let (Some(vendor_id), Some(device_id)) = (
                read_trimmed(device_dir.join("vendor")),
                read_trimmed(device_dir.join("device")),
            ) else {
                continue;
            };
            let (vendor, brand) = match vendor_id.as_str() {
                "0x10de" => ("nvidia", "NVIDIA"),
                "0x1002" => ("amd", "AMD"),
                "0x8086" => ("intel", "Intel"),
                // Virtual machine displays and server consoles can't run models.
                _ => continue,
            };
            let name = pci_name(
                &ids,
                vendor_id.trim_start_matches("0x"),
                device_id.trim_start_matches("0x"),
            )
            .map(|name| format!("{brand} {name}"))
            .unwrap_or_else(|| format!("{brand} graphics"));
            let memory_bytes = read_trimmed(device_dir.join("mem_info_vram_total"))
                .and_then(|v| v.parse::<u64>().ok());
            // Graphics built into an Intel processor sit on PCI bus 0.
            let on_bus_zero = fs::canonicalize(&device_dir)
                .ok()
                .and_then(|p| p.file_name()?.to_str().map(|n| n.starts_with("0000:00:")))
                .unwrap_or(false);
            let gpu = Gpu {
                name,
                vendor,
                integrated: match vendor {
                    "intel" => on_bus_zero,
                    "amd" => memory_bytes.is_some_and(|m| m <= INTEGRATED_MAX_BYTES),
                    _ => false,
                },
                memory_bytes,
            };
            if vendor == "nvidia" {
                nvidia_cards.push(gpu);
            } else {
                gpus.push(gpu);
            }
        }
        if !nvidia_cards.is_empty() {
            let measured = nvidia_gpus().await;
            gpus.extend(if measured.is_empty() {
                nvidia_cards
            } else {
                measured
            });
        }
        Hardware {
            cpu,
            ram_bytes,
            unified_memory: false,
            gpus,
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;

    async fn sysctl(name: &str) -> Option<String> {
        output("/usr/sbin/sysctl", &["-n", name])
            .await
            .map(|s| s.trim().to_string())
    }

    pub async fn detect() -> Hardware {
        Hardware {
            cpu: sysctl("machdep.cpu.brand_string").await,
            ram_bytes: sysctl("hw.memsize").await.and_then(|v| v.parse().ok()),
            unified_memory: cfg!(target_arch = "aarch64"),
            gpus: Vec::new(),
        }
    }
}

/// Lines written by the Windows script: `RAM|bytes`, `CPU|name` and
/// `GPU|bytes or empty|name`.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_windows(text: &str) -> Hardware {
    let mut hardware = Hardware::default();
    for line in text.lines().map(str::trim) {
        if let Some(value) = line.strip_prefix("RAM|") {
            hardware.ram_bytes = value.parse().ok();
        } else if let Some(value) = line.strip_prefix("CPU|") {
            hardware.cpu = Some(value.trim().to_string()).filter(|v| !v.is_empty());
        } else if let Some((bytes, name)) =
            line.strip_prefix("GPU|").and_then(|v| v.split_once('|'))
        {
            let vendor = vendor_from_name(name);
            // Remote desktop and virtual displays can't run models.
            if vendor == "other" {
                continue;
            }
            let memory_bytes = bytes.parse::<u64>().ok().filter(|b| *b > 0);
            hardware.gpus.push(Gpu {
                name: name.trim().to_string(),
                vendor,
                integrated: vendor != "nvidia"
                    && memory_bytes.is_some_and(|m| m <= INTEGRATED_MAX_BYTES),
                memory_bytes,
            });
        }
    }
    hardware
}

#[cfg(windows)]
mod system {
    use super::*;

    /// The display driver writes the real memory size to the registry.
    /// `Win32_VideoController.AdapterRAM` can't go above 4 GB.
    const SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
'RAM|' + (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
'CPU|' + (Get-CimInstance Win32_Processor | Select-Object -First 1).Name
$drivers = Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0*'
foreach ($gpu in Get-CimInstance Win32_VideoController) {
  $driver = $drivers | Where-Object { $_.DriverDesc -eq $gpu.Name } | Select-Object -First 1
  'GPU|' + $driver.'HardwareInformation.qwMemorySize' + '|' + $gpu.Name
}
"#;

    pub async fn detect() -> Hardware {
        let mut hardware = output(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", SCRIPT],
        )
        .await
        .map(|text| parse_windows(&text))
        .unwrap_or_default();
        if hardware
            .gpus
            .iter()
            .any(|g| g.vendor == "nvidia" && g.memory_bytes.is_none())
        {
            let measured = nvidia_gpus().await;
            if !measured.is_empty() {
                hardware.gpus.retain(|g| g.vendor != "nvidia");
                hardware.gpus.extend(measured);
            }
        }
        hardware
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod system {
    pub async fn detect() -> super::Hardware {
        super::Hardware::default()
    }
}

pub use system::detect;

/// Free space where Ollama most likely keeps its models. Ollama's API doesn't
/// say where that is, so this checks its setting and its usual folders.
pub fn model_disk_free() -> Option<u64> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let candidates = [
        std::env::var_os("OLLAMA_MODELS").map(PathBuf::from),
        cfg!(target_os = "linux").then(|| PathBuf::from("/var/lib/ollama")),
        cfg!(target_os = "linux").then(|| PathBuf::from("/usr/share/ollama")),
        home.as_ref().map(|h| h.join(".ollama")),
        home,
    ];
    candidates
        .into_iter()
        .flatten()
        .filter(|path| path.is_absolute())
        .find_map(|path| fs2::available_space(path).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn this_computer_reports_its_memory_and_disk() {
        let hardware = detect().await;
        assert!(hardware.ram_bytes.unwrap() > 512 * 1024 * 1024);
        assert!(model_disk_free().unwrap() > 0);
    }

    #[test]
    fn reads_nvidia_and_windows_output() {
        let gpus = parse_nvidia_smi("NVIDIA GeForce RTX 4070, 12282\nTesla, [N/A]\n");
        assert_eq!(gpus[0].memory_bytes, Some(12282 * 1024 * 1024));
        assert_eq!(gpus[1].memory_bytes, None);

        let hardware = parse_windows(
            "RAM|34276589568\r\nCPU|AMD Ryzen 7\r\nGPU|17163091968|AMD Radeon RX 9070\r\n\
             GPU|134217728|Intel(R) UHD Graphics\r\nGPU||NVIDIA GeForce RTX 4070\r\n\
             GPU||Microsoft Remote Display Adapter\r\n",
        );
        assert_eq!(hardware.ram_bytes, Some(34_276_589_568));
        assert_eq!(hardware.gpus.len(), 3);
        assert_eq!(hardware.gpus[0].memory_bytes, Some(17_163_091_968));
        assert!(!hardware.gpus[0].integrated);
        assert!(hardware.gpus[1].integrated);
        assert_eq!(hardware.gpus[2].memory_bytes, None);
    }

    #[test]
    fn finds_card_names_in_the_pci_list() {
        let ids = "# list\n1002  AMD\n\t7550  Navi 48 [Radeon RX 9070]\n\t\t1002 7550  Sub\n\
                   10de  NVIDIA\n\t0001  Plain name\n";
        assert_eq!(pci_name(ids, "1002", "7550").unwrap(), "Radeon RX 9070");
        assert_eq!(pci_name(ids, "10de", "0001").unwrap(), "Plain name");
        assert_eq!(pci_name(ids, "1002", "0001"), None);
    }
}
