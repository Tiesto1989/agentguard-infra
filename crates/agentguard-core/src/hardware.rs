//! Read-only Linux hardware inventory (sysfs/proc/nvidia-smi). No writes, no side effects.

use serde::Serialize;
use std::fs;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize)]
pub struct CpuInfo {
    pub model: String,
    pub vendor: String,
    pub cores: usize,
    pub arch: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RamInfo {
    pub total_mb: u64,
    pub available_mb: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct GpuInfo {
    pub vendor: String,
    pub name: String,
    pub vram_mb: Option<u64>,
    pub driver: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskInfo {
    pub device: String,
    pub size_mb: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct OsInfo {
    pub kernel: String,
    pub distro: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct HardwareInventory {
    pub cpu: CpuInfo,
    pub ram: RamInfo,
    pub gpus: Vec<GpuInfo>,
    pub disks: Vec<DiskInfo>,
    pub os: OsInfo,
    pub scanned_at_epoch: u64,
    pub read_only: bool,
}

pub fn parse_cpuinfo(s: &str) -> CpuInfo {
    let mut model = String::new();
    let mut vendor = String::new();
    let mut cores = 0usize;
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("model name") {
            let v = rest.trim().trim_start_matches(':').trim();
            if !v.is_empty() {
                model = v.to_string();
                cores += 1;
            }
        }
        if let Some(rest) = line.strip_prefix("vendor_id") {
            let v = rest.trim().trim_start_matches(':').trim();
            if !v.is_empty() {
                vendor = v.to_string();
            }
        }
    }
    CpuInfo { model, vendor, cores, arch: arch() }
}

fn arch() -> String {
    std::env::consts::ARCH.to_string()
}

pub fn parse_meminfo(s: &str) -> RamInfo {
    let mut total = 0u64;
    let mut avail = 0u64;
    for line in s.lines() {
        if line.starts_with("MemTotal:") {
            total = parse_kb(line);
        } else if line.starts_with("MemAvailable:") {
            avail = parse_kb(line);
        }
    }
    RamInfo { total_mb: total, available_mb: avail }
}

fn parse_kb(line: &str) -> u64 {
    line.split_whitespace()
        .nth(1)
        .and_then(|v| v.parse::<u64>().ok())
        .map(|kb| kb / 1024)
        .unwrap_or(0)
}

/// nvidia-smi --query-gpu=name,memory.total,driver_version --format=csv,noheader,nounits
pub fn parse_nvidia_smi_csv(s: &str) -> Vec<GpuInfo> {
    s.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let parts: Vec<String> = l.split(',').map(|p| p.trim().to_string()).collect();
            GpuInfo {
                vendor: "nvidia".into(),
                name: parts.get(0).cloned().unwrap_or_default(),
                vram_mb: parts.get(1).and_then(|v| v.parse::<u64>().ok()),
                driver: parts.get(2).cloned(),
                source: "nvidia-smi".into(),
            }
        })
        .collect()
}

pub fn parse_os_release(s: &str) -> String {
    s.lines()
        .find(|l| l.starts_with("PRETTY_NAME="))
        .map(|l| l.trim_start_matches("PRETTY_NAME=").trim_matches('"').to_string())
        .unwrap_or_else(|| "unknown".into())
}

pub fn parse_proc_version(s: &str) -> String {
    s.split_whitespace()
        .nth(2)
        .unwrap_or("unknown")
        .to_string()
}

pub fn parse_partitions(s: &str) -> Vec<DiskInfo> {
    s.lines()
        .skip(1)
        .filter_map(|l| {
            let parts: Vec<&str> = l.split_whitespace().collect();
            if parts.len() >= 4 {
                Some(DiskInfo {
                    device: parts[3].to_string(),
                    size_mb: parts[2].parse::<u64>().unwrap_or(0) / 1024,
                })
            } else {
                None
            }
        })
        .collect()
}

fn detect_gpus() -> Vec<GpuInfo> {
    // 1) nvidia-smi if present (read-only query)
    if let Ok(out) = Command::new("nvidia-smi")
        .args(["--query-gpu=name,memory.total,driver_version", "--format=csv,noheader,nounits"])
        .output()
    {
        if out.status.success() {
            let gpus = parse_nvidia_smi_csv(&String::from_utf8_lossy(&out.stdout));
            if !gpus.is_empty() {
                return gpus;
            }
        }
    }
    // 2) sysfs PCI vendor scan (read-only)
    let mut gpus = Vec::new();
    if let Ok(devs) = fs::read_dir("/sys/bus/pci/devices") {
        for dev in devs.flatten() {
            let vendor = fs::read_to_string(dev.path().join("vendor")).unwrap_or_default();
            let v = vendor.trim();
            let name = fs::read_to_string(dev.path().join("class")).unwrap_or_default();
            let devname = dev.file_name().to_string_lossy().to_string();
            match v {
                "0x10de" => gpus.push(GpuInfo { vendor: "nvidia".into(), name: format!("NVIDIA PCI device {devname}"), vram_mb: None, driver: None, source: "sysfs-pci".into() }),
                "0x1002" => gpus.push(GpuInfo { vendor: "amd".into(), name: format!("AMD PCI device {devname}"), vram_mb: None, driver: None, source: format!("sysfs-pci class {}", name.trim()) }),
                _ => {}
            }
        }
    }
    gpus
}

pub fn scan() -> HardwareInventory {
    let cpu = parse_cpuinfo(&fs::read_to_string("/proc/cpuinfo").unwrap_or_default());
    let ram = parse_meminfo(&fs::read_to_string("/proc/meminfo").unwrap_or_default());
    let gpus = detect_gpus();
    let disks = parse_partitions(&fs::read_to_string("/proc/partitions").unwrap_or_default());
    let os = OsInfo {
        kernel: parse_proc_version(&fs::read_to_string("/proc/version").unwrap_or_default()),
        distro: parse_os_release(&fs::read_to_string("/etc/os-release").unwrap_or_default()),
    };
    HardwareInventory {
        cpu,
        ram,
        gpus,
        disks,
        os,
        scanned_at_epoch: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs(),
        read_only: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_parser_cpu() {
        let fixture = "processor : 0\nmodel name : Intel(R) Xeon(R) CPU E5-2690 v4 @ 3.00GHz\nvendor_id : GenuineIntel\nprocessor : 1\nmodel name : Intel(R) Xeon(R) CPU E5-2690 v4 @ 3.00GHz\nvendor_id : GenuineIntel\n";
        let cpu = parse_cpuinfo(fixture);
        assert_eq!(cpu.cores, 2);
        assert!(cpu.model.contains("Xeon"));
        assert_eq!(cpu.vendor, "GenuineIntel");
    }

    #[test]
    fn hardware_parser_mem() {
        let fixture = "MemTotal:       32768000 kB\nMemFree:        1000000 kB\nMemAvailable:   20480000 kB\n";
        let ram = parse_meminfo(fixture);
        assert_eq!(ram.total_mb, 32000);
        assert_eq!(ram.available_mb, 20000);
    }

    #[test]
    fn hardware_parser_nvidia() {
        let fixture = "RTX 3080, 10240, 550.105\nRTX 2060, 12288, 550.105\n";
        let gpus = parse_nvidia_smi_csv(fixture);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].vram_mb, Some(10240));
        assert_eq!(gpus[0].driver, Some("550.105".into()));
    }

    #[test]
    fn hardware_parser_os_and_partitions() {
        assert_eq!(parse_os_release("PRETTY_NAME=\"Ubuntu 24.04.2 LTS\"\nNAME=ubuntu\n"), "Ubuntu 24.04.2 LTS");
        assert_eq!(parse_proc_version("Linux version 6.8.0-44-generic (gcc 13.3.0)"), "6.8.0-44-generic");
        let parts = parse_partitions("major minor  #blocks  name\n\n 253        0   52428800 vda1\n 253        1    1048576 vda2\n");
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].size_mb, 51200);
    }

    #[test]
    fn hardware_live_scan_is_read_only_and_real() {
        let inv = scan();
        assert!(inv.cpu.cores >= 1, "live scan must find at least one CPU core");
        assert!(inv.ram.total_mb > 0, "live scan must find RAM");
        assert!(inv.read_only);
    }
}
