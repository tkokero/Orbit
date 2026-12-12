use serde_json::{Value, json};
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::ERROR_SUCCESS,
    Graphics::Gdi::{DISPLAY_DEVICE_MIRRORING_DRIVER, DISPLAY_DEVICEW, EnumDisplayDevicesW},
    System::{
        Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
    },
};

fn cpu_name() -> Option<String> {
    let key: Vec<_> = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"
        .encode_utf16()
        .chain([0])
        .collect();
    let mut buffer = [0u16; 256];
    let mut length = size_of::<[u16; 256]>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            windows_sys::w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut length,
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let text = String::from_utf16_lossy(&buffer[..length as usize / 2]);
    let name = text.trim_end_matches('\0').trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn graphics() -> Vec<String> {
    let mut adapters = Vec::new();
    for index in 0..32 {
        let mut device: DISPLAY_DEVICEW = unsafe { zeroed() };
        device.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), index, &mut device, 0) } == 0 {
            break;
        }
        if device.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER != 0 {
            continue;
        }
        let end = device
            .DeviceString
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(device.DeviceString.len());
        let name = String::from_utf16_lossy(&device.DeviceString[..end])
            .trim()
            .to_owned();
        if !name.is_empty() && !adapters.contains(&name) {
            adapters.push(name);
        }
    }
    adapters
}

pub fn snapshot(smoke: bool, drives: Option<&[Value]>) -> Value {
    if smoke {
        return json!({"cpu":"Fixture processor","gpu":["Fixture graphics"],"logicalCores":4,"ramGB":8,"os":"Windows"});
    }
    let mut memory: MEMORYSTATUSEX = unsafe { zeroed() };
    memory.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    let ram = (unsafe { GlobalMemoryStatusEx(&mut memory) } != 0)
        .then_some(memory.ullTotalPhys as f64 / 1024_f64.powi(3));
    let drive = std::env::var("SystemDrive").unwrap_or_default();
    let free = drives
        .and_then(|rows| {
            rows.iter().find(|row| {
                row["id"]
                    .as_str()
                    .is_some_and(|id| id.eq_ignore_ascii_case(&drive))
            })
        })
        .and_then(|row| row["free"].as_u64())
        .map(|bytes| bytes as f64 / 1024_f64.powi(3));
    let gpu = graphics();
    json!({
        "cpu":cpu_name(),
        "gpu":(!gpu.is_empty()).then_some(gpu),
        "logicalCores":std::thread::available_parallelism().ok().map(|value| value.get()),
        "ramGB":ram,"os":"Windows","freeGB":free,"drive":drive,
    })
}
