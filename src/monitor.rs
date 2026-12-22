//! 系統資源監控：整機 CPU 使用率與本程式的私有記憶體。

use std::mem;
use std::ptr;

use windows_sys::core::w;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
};
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

pub struct SystemMonitor {
    cpu: Option<CpuCounter>,
}

impl SystemMonitor {
    pub fn new() -> Self {
        Self {
            cpu: CpuCounter::open(),
        }
    }

    /// 控制面板上顯示的文字。
    pub fn summary(&self) -> String {
        let cpu = self.cpu.as_ref().and_then(CpuCounter::sample);
        format_summary(cpu.unwrap_or(0.0), private_bytes())
    }
}

struct CpuCounter {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl CpuCounter {
    fn open() -> Option<Self> {
        unsafe {
            let mut query = ptr::null_mut();
            if PdhOpenQueryW(ptr::null(), 0, &mut query) != ERROR_SUCCESS {
                return None;
            }
            // 先建立 Self，之後提早返回時由 Drop 關閉 query。
            let mut this = Self {
                query,
                counter: ptr::null_mut(),
            };
            let path = w!("\\Processor(_Total)\\% Processor Time");
            if PdhAddEnglishCounterW(query, path, 0, &mut this.counter) != ERROR_SUCCESS {
                return None;
            }
            // 使用率是兩次取樣的差值，這裡先取第一次。
            PdhCollectQueryData(query);
            Some(this)
        }
    }

    fn sample(&self) -> Option<f64> {
        unsafe {
            if PdhCollectQueryData(self.query) != ERROR_SUCCESS {
                return None;
            }
            let mut value = PDH_FMT_COUNTERVALUE::default();
            let status = PdhGetFormattedCounterValue(
                self.counter,
                PDH_FMT_DOUBLE,
                ptr::null_mut(),
                &mut value,
            );
            (status == ERROR_SUCCESS).then_some(value.Anonymous.doubleValue)
        }
    }
}

impl Drop for CpuCounter {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

fn private_bytes() -> usize {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            ptr::from_mut(&mut counters).cast(),
            mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        )
    };
    if ok != 0 {
        counters.PrivateUsage
    } else {
        0
    }
}

fn format_summary(cpu_percent: f64, memory_bytes: usize) -> String {
    format!(
        "PC CPU {cpu_percent:.0}%  ·  App {:.1} MB",
        memory_bytes as f64 / (1024.0 * 1024.0)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_rounds_for_display() {
        assert_eq!(format_summary(0.0, 0), "PC CPU 0%  ·  App 0.0 MB");
        assert_eq!(format_summary(12.6, 5 << 19), "PC CPU 13%  ·  App 2.5 MB");
    }
}
