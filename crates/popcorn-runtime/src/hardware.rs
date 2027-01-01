use popcorn_core::{
    ComputeBackend, ComputeTarget, ComputeTargetId, DISCRETE_MIN_RESERVE_BYTES, MemoryPoolId,
    PhysicalMemoryPool, SharingProfile, UNIFIED_MIN_RESERVE_BYTES,
};
use sysinfo::System;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HardwareSnapshot {
    pub pools: Vec<PhysicalMemoryPool>,
    pub targets: Vec<ComputeTarget>,
    pub cpu_name: String,
    pub total_ram_bytes: u64,
    pub os_name: String,
}

impl HardwareSnapshot {
    fn add(&mut self, backend: ComputeBackend, label: String, pool: PhysicalMemoryPool) {
        let id = &pool.pool_id;
        if self
            .targets
            .iter()
            .any(|t| t.backend == backend && t.memory_pool_id == *id)
        {
            return;
        }
        let reserve_bytes = if pool.is_unified {
            pool.total_bytes.div_ceil(4).max(UNIFIED_MIN_RESERVE_BYTES)
        } else {
            DISCRETE_MIN_RESERVE_BYTES
        };
        self.targets.push(ComputeTarget {
            id: ComputeTargetId::new(format!("{backend:?}-{id}").to_ascii_lowercase()),
            label,
            backend,
            memory_pool_id: id.clone(),
            vram_bytes: pool.total_bytes,
            sharing_profile: SharingProfile::Auto,
            enabled: backend != ComputeBackend::Cpu,
            reserve_bytes,
        });
        if let Some(existing) = self.pools.iter_mut().find(|p| p.pool_id == *id) {
            existing.available_bytes = existing.available_bytes.min(pool.available_bytes);
            existing.total_bytes = existing.total_bytes.min(pool.total_bytes);
        } else {
            self.pools.push(pool)
        }
    }
    fn host(cpu_name: String, total: u64, available: u64, apple: bool) -> Self {
        let mut inventory = Self {
            pools: vec![],
            targets: vec![],
            cpu_name: cpu_name.clone(),
            total_ram_bytes: total,
            os_name: System::long_os_version().unwrap_or_else(|_| std::env::consts::OS.into()),
        };
        let pool = PhysicalMemoryPool {
            pool_id: MemoryPoolId::new(if apple { "apple-unified" } else { "host-ram" }),
            total_bytes: total,
            available_bytes: available.min(total),
            is_unified: apple,
            recommended_max_working_set_bytes: apple.then(|| {
                // Headless Macs and non-Metal hosts fall back to a conservative 75%.
                metal_limit()
                    .unwrap_or(total - total.div_ceil(4))
                    .min(total)
            }),
        };
        if apple {
            inventory.add(
                ComputeBackend::Metal,
                format!("{cpu_name} Metal"),
                pool.clone(),
            )
        }
        inventory.add(ComputeBackend::Cpu, cpu_name, pool);
        inventory
    }
    #[cfg(any(test, not(target_os = "macos")))]
    fn nvidia(&mut self, line: &str) {
        let fields = line.split(',').map(str::trim).collect::<Vec<_>>();
        if let [pci, _uuid, label, total, free] = fields.as_slice()
            && let (Ok(t), Ok(f)) = (total.parse::<u32>(), free.parse::<u32>())
        {
            self.discrete(
                pci.to_string(),
                label.to_string(),
                u64::from(t) << 20,
                u64::from(f) << 20,
                ComputeBackend::Cuda,
            );
        }
    }
    #[cfg(any(test, not(target_os = "macos")))]
    fn discrete(
        &mut self,
        id: String,
        label: String,
        total: u64,
        available: u64,
        backend: ComputeBackend,
    ) {
        let Some(id) = pci_id(&id) else { return };
        if total == 0 {
            return;
        }
        self.add(
            backend,
            label,
            PhysicalMemoryPool {
                pool_id: id.into(),
                total_bytes: total,
                available_bytes: available.min(total),
                is_unified: false,
                recommended_max_working_set_bytes: None,
            },
        )
    }
}
pub struct HardwareProfiler;
impl HardwareProfiler {
    pub fn profile() -> HardwareSnapshot {
        let Ok(mut sys) = System::new() else {
            return HardwareSnapshot::host("Unknown".into(), 0, 0, false);
        };
        sys.refresh_memory();
        sys.refresh_cpu_all();
        let name = sys
            .cpus()
            .first()
            .map(|c| c.brand().to_owned())
            .unwrap_or_else(|| std::env::consts::ARCH.into());
        #[cfg(target_os = "macos")]
        {
            let apple = cfg!(target_arch = "aarch64")
                || crate::probe("sysctl", &["-n", "hw.optional.arm64"]).as_deref() == Some("1");
            let total = crate::probe("sysctl", &["-n", "hw.memsize"])
                .and_then(|s| s.parse().ok())
                .unwrap_or(sys.total_memory());
            HardwareSnapshot::host(name, total, sys.available_memory(), apple)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let mut inventory =
                HardwareSnapshot::host(name, sys.total_memory(), sys.available_memory(), false);
            if let Ok(out) = std::process::Command::new("nvidia-smi")
                .args([
                    "--query-gpu=pci.bus_id,uuid,name,memory.total,memory.free",
                    "--format=csv,noheader,nounits",
                ])
                .output()
                && out.status.success()
            {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    inventory.nvidia(line);
                }
            }
            #[cfg(target_os = "linux")]
            if let Ok(cards) = std::fs::read_dir("/sys/class/drm") {
                for card in cards.flatten() {
                    let Ok(dev) = card.path().join("device").canonicalize() else {
                        continue;
                    };
                    let read = |key: &str| {
                        std::fs::read_to_string(dev.join(key))
                            .ok()?
                            .trim()
                            .parse::<u64>()
                            .ok()
                    };
                    if let (Some(t), Some(u)) =
                        (read("mem_info_vram_total"), read("mem_info_vram_used"))
                    {
                        let id = dev
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        inventory.discrete(
                            id.clone(),
                            format!("Vulkan {id}"),
                            t,
                            t.saturating_sub(u),
                            ComputeBackend::Vulkan,
                        );
                    }
                }
            }
            // Never merge another inventory with unknown device correspondence.
            if inventory.pools.len() == 1
                && let Ok(gpus) = sysinfo::Gpus::new_with_refreshed_list()
            {
                for gpu in gpus.iter() {
                    if let Some(total) = gpu.total_memory() {
                        inventory.discrete(
                            gpu.pci().to_string(),
                            gpu.model().unwrap_or("GPU").into(),
                            total,
                            total.saturating_sub(gpu.used_memory().unwrap_or(total)),
                            ComputeBackend::Vulkan,
                        );
                    }
                }
            }
            inventory
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pci_aliases() {
        let mut s = HardwareSnapshot::host("CPU".into(), 0, 0, false);
        s.nvidia("00000000:AB:00.0, GPU-bb08b9a2-b9c3-4725-bef7-0afe31137023, NVIDIA RTX A6000, 49140, 39000");
        s.discrete(
            "0000:ab:00.0".into(),
            "Vulkan".into(),
            48 << 30,
            40 << 30,
            ComputeBackend::Vulkan,
        );
        assert_eq!(s.pools.len(), 2);
        assert_eq!(s.targets[1].memory_pool_id.as_str(), "pci:0000:ab:00");
        assert_eq!(s.targets[1].memory_pool_id, s.targets[2].memory_pool_id);
    }
    #[test]
    fn shared_pools() {
        let mut s = HardwareSnapshot::host("Apple".into(), 64 << 30, 60 << 30, true);
        assert_eq!(s.pools.len(), 1);
        assert_eq!(
            s.pools[0].recommended_max_working_set_bytes,
            Some(metal_limit().unwrap_or(48 << 30).min(64 << 30))
        );
        assert!(
            s.targets.iter().all(
                |t| t.memory_pool_id.as_str() == "apple-unified" && t.reserve_bytes == 16 << 30
            )
        );
        assert!(!s.targets[1].enabled);
        let gpu = PhysicalMemoryPool {
            pool_id: "gpu".into(),
            is_unified: false,
            ..s.pools[0].clone()
        };
        for b in [
            ComputeBackend::Cuda,
            ComputeBackend::Vulkan,
            ComputeBackend::Vulkan,
        ] {
            s.add(b, "gpu".into(), gpu.clone());
        }
        assert_eq!(s.pools.len(), 2);
        assert_eq!(s.targets.len(), 4);
        assert_eq!(s.targets[2].reserve_bytes, 1 << 30);
    }
}

#[cfg(any(test, not(target_os = "macos")))]
fn pci_id(address: &str) -> Option<String> {
    let mut parts = address.trim().trim_start_matches("pci:").rsplit(':');
    let device = u8::from_str_radix(parts.next()?.split('.').next()?, 16).ok()?;
    let bus = u8::from_str_radix(parts.next()?, 16).ok()?;
    let domain = u32::from_str_radix(parts.next().unwrap_or("0"), 16).ok()?;
    parts
        .next()
        .is_none()
        .then(|| format!("pci:{domain:04x}:{bus:02x}:{device:02x}"))
}

#[cfg(not(target_os = "macos"))]
fn metal_limit() -> Option<u64> {
    None
}

#[cfg(target_os = "macos")]
fn metal_limit() -> Option<u64> {
    use std::ffi::{c_char, c_void};
    type Ptr = *mut c_void;
    #[link(name = "Metal", kind = "framework")]
    unsafe extern "C" {
        fn MTLCreateSystemDefaultDevice() -> Ptr;
    }
    #[link(name = "objc")]
    unsafe extern "C" {
        fn sel_registerName(name: *const c_char) -> Ptr;
        #[link_name = "objc_msgSend"]
        fn working_set(device: Ptr, selector: Ptr) -> u64;
        fn objc_release(device: Ptr);
    }
    // SAFETY: Metal returns an owned device or nil. This no-argument
    // MTLDevice property returns uint64_t on both supported Mac ABIs.
    unsafe {
        let device = MTLCreateSystemDefaultDevice();
        if device.is_null() {
            return None;
        }
        let bytes = working_set(
            device,
            sel_registerName(c"recommendedMaxWorkingSetSize".as_ptr()),
        );
        objc_release(device);
        (bytes > 0).then_some(bytes)
    }
}

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

#[derive(Clone)]
pub(crate) struct Allocation {
    pub pool: MemoryPoolId,
    pub bytes: u64,
    pub budget: u64,
}

/// Process-wide ledger. Keep the tightest active budget when snapshots or
/// per-target reserves differ. A lease lives through process teardown.
#[derive(Default)]
pub struct MemoryPoolCoordinator(Mutex<HashMap<MemoryPoolId, Vec<Allocation>>>);
static POOLS: LazyLock<MemoryPoolCoordinator> = LazyLock::new(Default::default);
pub(crate) struct Lease(Allocation);
impl MemoryPoolCoordinator {
    pub(crate) fn acquire(request: &Allocation) -> crate::Result<Lease> {
        let mut pools = POOLS.0.lock().unwrap();
        let active = pools.entry(request.pool.clone()).or_default();
        let budget = active.iter().fold(request.budget, |b, a| b.min(a.budget));
        let used = active.iter().map(|a| a.bytes).sum::<u64>();
        if request.bytes > budget.saturating_sub(used) {
            return Err(crate::RuntimeError::Invalid("shared memory pool exhausted"));
        }
        active.push(request.clone());
        Ok(Lease(request.clone()))
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut pools = POOLS.0.lock().unwrap();
        let active = pools.get_mut(&self.0.pool).unwrap();
        let index = active
            .iter()
            .position(|a| a.bytes == self.0.bytes && a.budget == self.0.budget)
            .unwrap();
        active.swap_remove(index);
        if active.is_empty() {
            pools.remove(&self.0.pool);
        }
    }
}
