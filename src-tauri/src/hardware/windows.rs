//! The Windows hardware probe: memory, processor, graphics, disk and battery,
//! all without WMI.

use super::{cpu_has_avx2, FreeMemory, HardwareInfo, HardwareProbe};
use std::path::Path;

pub struct WindowsProbe;

const MB: u64 = 1024 * 1024;

fn memory_status() -> Option<windows::Win32::System::SystemInformation::MEMORYSTATUSEX> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is a valid MEMORYSTATUSEX with its length set.
    unsafe { GlobalMemoryStatusEx(&mut status) }
        .is_ok()
        .then_some(status)
}

fn cpu_name() -> String {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", KEY_READ)
        .and_then(|k| k.get_value::<String, _>("ProcessorNameString"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// The adapter with the most dedicated memory, skipping software ones.
fn largest_gpu() -> Option<(String, u64)> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    };
    // SAFETY: plain COM calls; every interface is released when dropped.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut best: Option<(String, u64)> = None;
        let mut index = 0;
        while let Ok(adapter) = factory.EnumAdapters1(index) {
            index += 1;
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let dedicated = desc.DedicatedVideoMemory as u64 / MB;
            let len = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len])
                .trim()
                .to_string();
            if best.as_ref().is_none_or(|(_, mb)| dedicated > *mb) {
                best = Some((name, dedicated));
            }
        }
        best
    }
}

fn disk_free_mb(dir: &Path) -> u64 {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    // The folder may not exist yet on a first run: ask about the nearest
    // one that does.
    let mut target = dir;
    while !target.exists() {
        match target.parent() {
            Some(parent) => target = parent,
            None => return 0,
        }
    }
    let mut free = 0u64;
    // SAFETY: the path is a valid wide string; `free` outlives the call.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(target.as_os_str()),
            Some(&mut free),
            None,
            None,
        )
    };
    if ok.is_ok() {
        free / MB
    } else {
        0
    }
}

/// (has a battery, running on it).
fn battery() -> (bool, bool) {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid struct for the call to fill.
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return (false, false);
    }
    // 128: no system battery; 255: unknown.
    let has = status.BatteryFlag != 128 && status.BatteryFlag != 255;
    (has, has && status.ACLineStatus == 0)
}

impl HardwareProbe for WindowsProbe {
    fn read(&self, models_dir: &Path) -> HardwareInfo {
        let status = memory_status();
        let free = self.free_memory();
        let (gpu_name, gpu_dedicated_mb) = match largest_gpu() {
            Some((name, mb)) => (Some(name), mb),
            None => (None, 0),
        };
        let (battery, on_battery) = battery();
        HardwareInfo {
            ram_total_mb: status.map(|s| s.ullTotalPhys / MB).unwrap_or(0),
            ram_free_mb: free.ram_free_mb,
            commit_free_mb: free.commit_free_mb,
            threads: std::thread::available_parallelism()
                .map(|n| n.get() as u32)
                .unwrap_or(1),
            avx2: cpu_has_avx2(),
            cpu_name: cpu_name(),
            gpu_name,
            gpu_dedicated_mb,
            gpu_usable: false,
            disk_free_mb: disk_free_mb(models_dir),
            battery,
            on_battery,
            simulated: false,
        }
    }

    fn free_memory(&self) -> FreeMemory {
        match memory_status() {
            Some(s) => FreeMemory {
                ram_free_mb: s.ullAvailPhys / MB,
                commit_free_mb: s.ullAvailPageFile / MB,
            },
            // Unknown counts as nothing free: the local AI won't load blind.
            None => FreeMemory {
                ram_free_mb: 0,
                commit_free_mb: 0,
            },
        }
    }
}
