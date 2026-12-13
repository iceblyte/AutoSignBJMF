//! 单实例唤醒：第二次双击 exe 时，把已经常驻的实例叫出来。
//!
//! 之前的做法是「按窗口标题 `FindWindow`，找不到就弹一个 MessageBox 让用户自己去
//! 托盘里翻」。问题在于：主窗口收进托盘后是**销毁**状态（这正是低内存的前提），
//! 进程里根本没有那个标题的窗口 —— 于是用户双击 exe 只会看到一个提示框，主界面
//! 永远出不来，只能去任务栏右下角一个个图标试。
//!
//! 现在改用一个命名事件（`Local\...` 只在当前登录会话可见，不需要权限）：
//!
//! - 已在运行的实例：创建事件，开一个线程 `WaitForSingleObject(INFINITE)`，等到就
//!   往托盘命令通道塞一条 `Open`。托盘模式（`--tray`，一个窗口都没有）也能收到，
//!   由启动逻辑负责建窗；正常模式由界面负责显示 / 重建主窗口。
//! - 第二次启动：`OpenEventW` + `SetEvent` 后直接退出，不弹框、不抢锁。
//!
//! 事件没建出来（极少数被安全软件拦的情况）才退回原来的「找窗口 / 弹提示框」。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
};

/// 唤醒事件名。改了它就等于换了协议：老实例收不到新实例的唤醒。
pub const EVENT_NAME: &str = r"Local\AutoSignBJMF_ShowWindow";

/// 事件句柄。`OwnedHandle` 自带 Drop（关句柄）且是 Send，能交给等待线程。
pub struct WakeHandle(OwnedHandle);

fn wide(name: &str) -> Vec<u16> {
    OsStr::new(name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// 创建（或打开已存在的）自动重置事件。`None` = 系统调用失败。
///
/// 自动重置：一次 `SetEvent` 只放行一次等待，连点两下不会留下「多出来的唤醒」。
pub fn create(name: &str) -> Option<WakeHandle> {
    let name = wide(name);
    unsafe {
        let handle = CreateEventW(std::ptr::null(), 0, 0, name.as_ptr());
        if handle.is_null() {
            return None;
        }
        Some(WakeHandle(OwnedHandle::from_raw_handle(handle as _)))
    }
}

/// 打开并置位事件。没有这个事件（老版本、或首实例还没建好）时返回 false。
pub fn signal(name: &str) -> bool {
    let name = wide(name);
    unsafe {
        let handle = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if handle.is_null() {
            return false;
        }
        let ok = SetEvent(handle) != 0;
        CloseHandle(handle);
        ok
    }
}

/// 等一次唤醒；`timeout_ms` 用 `u32::MAX` 表示一直等。
pub fn wait(handle: &WakeHandle, timeout_ms: u32) -> bool {
    let raw = handle.0.as_raw_handle() as _;
    unsafe { WaitForSingleObject(raw, timeout_ms) == WAIT_OBJECT_0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试用独立名字：真实事件可能被正在运行的实例占着。
    fn test_name(tag: &str) -> String {
        format!("Local\\bjmf-test-wake-{}-{tag}", std::process::id())
    }

    #[test]
    fn 事件名与约定一致() {
        // 两个进程靠这个名字碰头，改常量等于换协议（老实例收不到新实例的唤醒）
        assert_eq!(EVENT_NAME, r"Local\AutoSignBJMF_ShowWindow");
    }

    #[test]
    fn 创建后能被另一个线程唤醒() {
        let name = test_name("signal");
        let handle = create(&name).expect("创建事件失败");
        let signaller = std::thread::spawn({
            let name = name.clone();
            move || signal(&name)
        });
        assert!(wait(&handle, 3000), "应当被唤醒");
        assert!(signaller.join().unwrap(), "signal 应当成功");
    }

    #[test]
    fn 没有唤醒时按超时返回() {
        let name = test_name("timeout");
        let handle = create(&name).expect("创建事件失败");
        assert!(!wait(&handle, 30), "没人置位时不能返回 true");
    }

    #[test]
    fn 对不存在的事件置位返回_false() {
        // 第二个实例在老版本上启动时会走到这里：必须安全返回，不能 panic
        assert!(!signal(&test_name("missing")));
    }
}
