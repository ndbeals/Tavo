//! The same set-up as oldproject's switcher, so a button press reaches the mouse's settings and the
//! keyboard quickly even at 100% CPU. There is no window, so nothing here is about the GPU.
#![allow(unsafe_code)]

use tracing::{debug, warn};
use windows::Win32::System::Memory::{
    QUOTA_LIMITS_HARDWS_MAX_DISABLE, QUOTA_LIMITS_HARDWS_MIN_ENABLE, SetProcessWorkingSetSizeEx,
};
use windows::Win32::System::Threading::{
    AVRT_PRIORITY_CRITICAL, AvSetMmThreadCharacteristicsW, AvSetMmThreadPriority,
    GetCurrentProcess, GetCurrentThread, HIGH_PRIORITY_CLASS,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetPriorityClass,
    SetProcessInformation, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::core::w;

/// Memory Windows never takes back from an idle daemon, so the first press after a long idle
/// doesn't wait for the disk.
// shortcut: a guess at the idle working set; check it against the running daemon's.
const LOCKED_MEMORY: usize = 16 << 20;

/// Raises the whole process and the calling thread, so call it on the main thread, once, after
/// logging is up. Failures are logged and ignored: a slower daemon still works.
pub fn raise_process() {
    // SAFETY: a pseudo-handle for our own process, which needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // Not REALTIME: without admin rights Windows quietly gives HIGH anyway, and with them a busy
    // loop would sit above the mouse and keyboard input thread.
    // SAFETY: changes only our own process's priority.
    if let Err(error) = unsafe { SetPriorityClass(process, HIGH_PRIORITY_CLASS) } {
        warn!(%error, "couldn't raise the process priority");
    }
    // Windows slows background apps (EcoQoS) on battery or power-saving plans, and the daemon is
    // always in the background. The mask clears the bit, which opts out.
    let throttling = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: the struct and its size are valid, and it changes only our own process.
    if let Err(error) = unsafe {
        SetProcessInformation(
            process,
            ProcessPowerThrottling,
            (&raw const throttling).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    } {
        warn!(%error, "couldn't opt out of power throttling");
    }
    // The main thread runs the async runtime's driver. Within HIGH, so 15.
    // SAFETY: changes only the current thread's priority.
    if let Err(error) = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) } {
        warn!(%error, "couldn't raise the main thread's priority");
    }
    // A floor, not a cap: the max is soft, so the daemon can grow past it.
    // SAFETY: changes only our own process. Users have the right it needs by default.
    if let Err(error) = unsafe {
        SetProcessWorkingSetSizeEx(
            process,
            LOCKED_MEMORY,
            LOCKED_MEMORY * 4,
            QUOTA_LIMITS_HARDWS_MIN_ENABLE | QUOTA_LIMITS_HARDWS_MAX_DISABLE,
        )
    } {
        warn!(%error, "couldn't lock the minimum memory");
    }
}

/// Runs the current thread ahead of almost everything else, for threads that must react in time
/// even at 100% CPU. MMCSS puts it in the real-time range without admin rights, and throttles it
/// if it ever spins. If MMCSS refuses, it gets the top priority of the process's class.
pub fn make_thread_urgent(name: &str) {
    let mut task = 0;
    // SAFETY: a valid task name and out pointer. The registration lasts until the thread ends.
    match unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) } {
        Ok(handle) => {
            // SAFETY: the handle was just returned for this thread.
            let _ = unsafe { AvSetMmThreadPriority(handle, AVRT_PRIORITY_CRITICAL) };
            debug!("{name} thread priority: MMCSS");
        }
        Err(error) => {
            warn!(%error, "{name} thread: MMCSS refused, using TIME_CRITICAL");
            // SAFETY: changes only the current thread's priority.
            if let Err(error) =
                unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) }
            {
                warn!(%error, "couldn't raise the {name} thread's priority");
            }
        }
    }
}
