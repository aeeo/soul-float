//! 单实例：常驻 App 只允许一份。
//!
//! 没有这一层时，双击两次就有两条条、两套全局鼠标监听互相收窄窗口；
//! Windows 上还会向系统重复登记同一个 AppBar。
//!
//! 锁是一个文件（配置目录里的 `instance.lock`）：进程活着锁就在，进程退出由系统释放，
//! 不会留下需要手工清理的「僵尸锁」。CLI 子命令不走这里——它们必须能在 App 运行时执行。

use std::fs::File;

/// 拿住的实例锁。丢掉它锁就释放，所以调用方必须在整个进程生命周期内持有。
pub struct Instance(#[allow(dead_code)] Option<File>);

/// 尝试成为唯一实例。
/// - `Some(_)`：本进程是唯一实例。里面的 `None` 表示锁文件不可用（目录只读等）——
///   这时宁可放行，也不要让 App 因为拿不到锁而完全起不来。
/// - `None`：已有实例在跑，调用方应直接退出。
pub fn acquire() -> Option<Instance> {
    let dir = crate::config::config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("instance.lock");
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
    {
        Ok(f) => f,
        Err(e) => {
            eprintln!("[soul-float] 单实例锁不可用（{e}），按未加锁继续启动");
            return Some(Instance(None));
        }
    };
    if lock_exclusive(&file) {
        Some(Instance(Some(file)))
    } else {
        None
    }
}

#[cfg(unix)]
pub(crate) fn lock_exclusive(f: &File) -> bool {
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn flock(fd: i32, op: i32) -> i32;
    }
    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;
    unsafe { flock(f.as_raw_fd(), LOCK_EX | LOCK_NB) == 0 }
}

#[cfg(windows)]
pub(crate) fn lock_exclusive(f: &File) -> bool {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: *mut c_void,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LockFileEx(
            h: *mut c_void,
            flags: u32,
            reserved: u32,
            low: u32,
            high: u32,
            ov: *mut Overlapped,
        ) -> i32;
    }

    const LOCKFILE_FAIL_IMMEDIATELY: u32 = 1;
    const LOCKFILE_EXCLUSIVE_LOCK: u32 = 2;
    let mut ov = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: std::ptr::null_mut(),
    };
    unsafe {
        LockFileEx(
            f.as_raw_handle(),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut ov,
        ) != 0
    }
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn lock_exclusive(_f: &File) -> bool {
    true
}
