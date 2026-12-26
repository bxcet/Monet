//! CPU and memory load. No thread: the UI timer calls [`StatsSampler::sample`].

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// 0..1 over the last interval.
    pub cpu: f32,
    /// 0..1 used.
    pub memory: f32,
    pub memory_used: u64,
    pub memory_total: u64,
}

pub struct StatsSampler {
    /// (idle, total) in 100 ns ticks across all processors.
    last: (u64, u64),
}

impl StatsSampler {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self { last: times().unwrap_or_default() }
    }

    pub fn sample(&mut self) -> Stats {
        let mut stats = Stats::default();
        if let Some(now) = times() {
            stats.cpu = load(self.last, now);
            self.last = now;
        }
        let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut memory) }.is_ok() && memory.ullTotalPhys > 0 {
            stats.memory_total = memory.ullTotalPhys;
            stats.memory_used = memory.ullTotalPhys.saturating_sub(memory.ullAvailPhys);
            stats.memory = (stats.memory_used as f64 / stats.memory_total as f64) as f32;
        }
        stats
    }
}

fn times() -> Option<(u64, u64)> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // Kernel time includes idle time.
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

fn load(last: (u64, u64), now: (u64, u64)) -> f32 {
    let total = now.1.saturating_sub(last.1);
    if total == 0 {
        return 0.0;
    }
    let busy = total.saturating_sub(now.0.saturating_sub(last.0));
    (busy as f64 / total as f64) as f32
}

#[cfg(test)]
mod tests {
    #[test]
    fn load_is_busy_share_of_interval() {
        assert_eq!(super::load((100, 1000), (175, 1100)), 0.25);
        assert_eq!(super::load((5, 5), (5, 5)), 0.0);
    }
}
