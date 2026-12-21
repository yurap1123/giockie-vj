// PC の負荷（CPU・RAM・GPU・VRAM）を 0.5 秒ごとに測る
//
// 測るのは別スレッド（GPU の値を取る PDH は数 ms かかることがあるので、描画を止めない）。
// UI は latest() で最新の値を読むだけ。FPS と遅延は描画側で数える（app.rs の PerfMeter）。
//   CPU / RAM … sysinfo（PC 全体。タスクマネージャーと同じ見方）
//   GPU / VRAM … Windows だけ（platform.rs の has_gpu_stats）。描画に使っている GPU の値
//     GPU  … PDH の「GPU Engine」：エンジン（3D・コピー・動画デコードなど）ごとに全プロセスを足し、一番忙しいエンジンの値
//     VRAM … PDH の「GPU Adapter Memory」の専用メモリ使用量 ／ DXGI の専用ビデオメモリ

use crate::function::platform::Os;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, Default)]
pub struct SysStats {
    pub cpu: f32,       // PC 全体の CPU 使用率 0〜100
    pub ram_used: u64,  // PC 全体の使用中メモリ（バイト）
    pub ram_total: u64, // 搭載メモリ（バイト）
    pub gpu: Option<f32>,        // GPU 使用率 0〜100（取れない OS・GPU では None）
    pub vram_used: Option<u64>,  // 専用ビデオメモリの使用量（バイト）
    pub vram_total: Option<u64>, // 専用ビデオメモリの量（バイト）
    pub gpu_name: Option<String>, // 測っている GPU の名前
}

pub struct SysMonitor {
    latest: Arc<Mutex<Option<SysStats>>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl SysMonitor {
    // gpu_id = 描画に使っている GPU の (ベンダーID, デバイスID)。wgpu の AdapterInfo から。分からなければ None
    pub fn start(gpu_id: Option<(u32, u32)>) -> Self {
        let latest = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (out, quit) = (latest.clone(), stop.clone());
        let worker = thread::Builder::new()
            .name("sysmon".to_owned())
            .spawn(move || run(gpu_id, &out, &quit))
            .ok();
        Self { latest, stop, worker }
    }

    // 最新の値（最初の 0.5 秒はまだ None）
    pub fn latest(&self) -> Option<SysStats> {
        self.latest.lock().ok()?.clone()
    }
}

impl Drop for SysMonitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

fn run(gpu_id: Option<(u32, u32)>, out: &Mutex<Option<SysStats>>, quit: &AtomicBool) {
    let Ok(mut sys) = sysinfo::System::new() else {
        return;
    };
    #[cfg(windows)]
    let mut gpu = Os::current().has_gpu_stats().then(|| win_gpu::GpuMonitor::new(gpu_id)).flatten();
    #[cfg(not(windows))]
    let _ = gpu_id;
    loop {
        sys.refresh_cpu_usage(); // CPU は前回からの差で出る（1回目は 0）
        sys.refresh_memory();
        let mut stats = SysStats {
            cpu: sys.global_cpu_usage(),
            ram_used: sys.used_memory(),
            ram_total: sys.total_memory(),
            ..Default::default()
        };
        #[cfg(windows)]
        if let Some(g) = &mut gpu {
            let (usage, vram) = g.sample();
            stats.gpu = usage;
            stats.vram_used = vram;
            stats.vram_total = Some(g.vram_total);
            stats.gpu_name = Some(g.name.clone());
        }
        if let Ok(mut o) = out.lock() {
            *o = Some(stats);
        }
        // 0.5 秒待つ（止める時にすぐ抜けられるよう細かく待つ）
        let until = Instant::now() + INTERVAL;
        while Instant::now() < until {
            if quit.load(Ordering::Relaxed) {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

// "1.2/16.0GB"
pub fn gb_pair(used: u64, total: u64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    format!("{:.1}/{:.1}GB", used as f64 / GB, total as f64 / GB)
}

#[cfg(windows)]
mod win_gpu {
    use std::collections::HashMap;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
    use windows_sys::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW,
        PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    };

    pub struct GpuMonitor {
        query: PDH_HQUERY,
        engine: PDH_HCOUNTER, // \GPU Engine(*)\Utilization Percentage
        memory: PDH_HCOUNTER, // \GPU Adapter Memory(*)\Dedicated Usage
        luid: String,         // PDH のインスタンス名で GPU を見分ける "luid_0x00000000_0x0000d2a8"
        pub vram_total: u64,
        pub name: String,
    }

    impl GpuMonitor {
        pub fn new(gpu_id: Option<(u32, u32)>) -> Option<Self> {
            // 1. DXGI で GPU を探す（描画に使っている GPU。見つからなければ専用メモリが一番多い GPU）
            let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
            let mut adapters = Vec::new();
            for i in 0.. {
                let Ok(adapter) = (unsafe { factory.EnumAdapters1(i) }) else { break };
                if let Ok(desc) = unsafe { adapter.GetDesc1() }
                    && desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0
                {
                    adapters.push(desc);
                }
            }
            let desc = adapters
                .iter()
                .find(|d| gpu_id == Some((d.VendorId, d.DeviceId)))
                .or_else(|| adapters.iter().max_by_key(|d| d.DedicatedVideoMemory))?;
            let name_len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            let luid = format!(
                "luid_0x{:08x}_0x{:08x}",
                desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart
            );

            // 2. PDH（パフォーマンスカウンター）を用意する
            let mut query: PDH_HQUERY = std::ptr::null_mut();
            if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) } != 0 {
                return None;
            }
            let add = |path: &str| -> Option<PDH_HCOUNTER> {
                let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
                let mut c: PDH_HCOUNTER = std::ptr::null_mut();
                (unsafe { PdhAddEnglishCounterW(query, wide.as_ptr(), 0, &mut c) } == 0).then_some(c)
            };
            let (Some(engine), Some(memory)) = (
                add(r"\GPU Engine(*)\Utilization Percentage"),
                add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            ) else {
                unsafe { PdhCloseQuery(query) };
                return None;
            };
            unsafe { PdhCollectQueryData(query) }; // 使用率は2回の差で出るので1回目を取っておく
            Some(Self {
                query,
                engine,
                memory,
                luid,
                vram_total: desc.DedicatedVideoMemory as u64,
                name: String::from_utf16_lossy(&desc.Description[..name_len]),
            })
        }

        // (GPU 使用率, 専用ビデオメモリの使用量)
        pub fn sample(&mut self) -> (Option<f32>, Option<u64>) {
            if unsafe { PdhCollectQueryData(self.query) } != 0 {
                return (None, None);
            }
            // インスタンス名の例：pid_1234_luid_0x00000000_0x0000d2a8_phys_0_eng_3_engtype_3D
            //   同じエンジン（phys_0_eng_3…）ごとに全プロセスを足し、一番大きいエンジンを GPU 使用率にする
            let mut per_engine: HashMap<String, f64> = HashMap::new();
            let mut any = false;
            for (name, v) in read_array(self.engine) {
                let name = name.to_ascii_lowercase();
                if let Some(pos) = name.find(&self.luid) {
                    any = true;
                    let key = name[pos..].to_owned();
                    *per_engine.entry(key).or_default() += v;
                }
            }
            let usage = any.then(|| per_engine.values().copied().fold(0.0, f64::max).min(100.0) as f32);
            let vram: Vec<f64> = read_array(self.memory)
                .into_iter()
                .filter(|(n, _)| n.to_ascii_lowercase().contains(&self.luid))
                .map(|(_, v)| v)
                .collect();
            let vram = (!vram.is_empty()).then(|| vram.iter().sum::<f64>() as u64);
            (usage, vram)
        }
    }

    impl Drop for GpuMonitor {
        fn drop(&mut self) {
            unsafe { PdhCloseQuery(self.query) };
        }
    }

    // ワイルドカード (*) のカウンターの全インスタンスを (名前, 値) で読む
    fn read_array(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
        let (mut size, mut count) = (0u32, 0u32);
        let r = unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, std::ptr::null_mut()) };
        if r != PDH_MORE_DATA || size == 0 {
            return Vec::new();
        }
        // 先頭に PDH_FMT_COUNTERVALUE_ITEM_W の並び、後ろに名前の文字列が入る（8 バイト境界にそろえて確保）
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, items) } != 0 {
            return Vec::new();
        }
        let items = unsafe { std::slice::from_raw_parts(items, count as usize) };
        items
            .iter()
            .filter(|it| it.FmtValue.CStatus <= 1) // PDH_CSTATUS_VALID_DATA / NEW_DATA
            .map(|it| {
                let name = unsafe { wide_to_string(it.szName) };
                (name, unsafe { it.FmtValue.Anonymous.doubleValue })
            })
            .collect()
    }

    unsafe fn wide_to_string(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        let mut len = 0;
        while unsafe { *p.add(len) } != 0 {
            len += 1;
        }
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gb_format() {
        assert_eq!(gb_pair(1024 * 1024 * 1024, 16 * 1024 * 1024 * 1024), "1.0/16.0GB");
    }

    // 実機で値が取れる（Windows なら GPU・VRAM も）
    #[test]
    fn samples_this_pc() {
        let mon = SysMonitor::start(None);
        let until = Instant::now() + Duration::from_secs(3);
        let stats = loop {
            if let Some(s) = mon.latest() {
                break s;
            }
            assert!(Instant::now() < until, "0.5 秒たっても値が来ない");
            thread::sleep(Duration::from_millis(50));
        };
        assert!(stats.ram_total > 0 && stats.ram_used > 0 && stats.ram_used <= stats.ram_total);
        if Os::current().has_gpu_stats() {
            assert!(stats.vram_total.is_some_and(|v| v > 0), "VRAM の量が取れない: {stats:?}");
            assert!(stats.gpu.is_some(), "GPU 使用率が取れない: {stats:?}");
        }
    }
}
