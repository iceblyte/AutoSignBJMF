//! 开机自启：在**当前用户**的开始菜单「启动」文件夹里放一个快捷方式。
//!
//! 路径固定为：
//!
//! ```text
//! %APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\AutoSignBJMF.lnk
//! ```
//!
//! 不写注册表，也不需要管理员权限。快捷方式指向当前 exe，参数 `--tray`：
//! 登录 Windows 后静默进托盘，不建窗口、不初始化 D3D。
//!
//! # 为什么不用注册表
//!
//! 旧版写 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\AutoSignBJMF`。
//! 注册表项与程序位置绑定，便携版换目录、换机器后就会指向一个不存在的路径；
//! 启动文件夹里的 `.lnk` 同样可以重写，但更符合「绿色软件」的直觉，也方便用户
//! 自己在资源管理器里查看 / 删除。
//!
//! 快捷方式通过 Windows 官方 COM 接口创建：`IShellLinkW` + `IPersistFile`。
//! 不调用 PowerShell，也不依赖外部脚本。

use std::path::{Path, PathBuf};

use bjmf_core::paths::scoop_current_exe;
use bjmf_core::update::is_scoop_install;
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, HKEY_CURRENT_USER, KEY_SET_VALUE,
};

/// 快捷方式文件名。
pub const SHORTCUT_NAME: &str = "AutoSignBJMF.lnk";

/// 启动参数：静默进托盘。
pub const LAUNCH_ARGUMENTS: &str = "--tray";

/// 启动文件夹相对 `%APPDATA%` 的路径。
const STARTUP_SUBPATH: &str = r"Microsoft\Windows\Start Menu\Programs\Startup";

/// 1.3.0 之前写注册表启动项用的键与值名。
const LEGACY_RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const LEGACY_RUN_VALUE: &str = "AutoSignBJMF";

/// 删掉旧版本留在 `HKCU\...\Run` 里的启动项；删到了返回 `true`。
///
/// 1.3.0 起自启改成了开始菜单快捷方式，但旧版写下的 Run 项不会自己消失。
/// 登录时它会先把旧副本拉起来（旧副本旁边没有 `data\`，数据会写进用户目录），
/// 而且它能抢先占住单实例锁。启动时顺手清掉，避免升级后出现两套数据。
pub fn remove_legacy_run_entry() -> bool {
    let subkey: Vec<u16> = LEGACY_RUN_KEY.encode_utf16().chain(Some(0)).collect();
    let value: Vec<u16> = LEGACY_RUN_VALUE.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let mut key = std::mem::zeroed();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut key,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let status = RegDeleteValueW(key, value.as_ptr());
        RegCloseKey(key);
        status == ERROR_SUCCESS
    }
}

/// 给定 `%APPDATA%`，算出启动文件夹。抽成纯函数方便测试。
pub fn startup_dir_from(appdata: &Path) -> PathBuf {
    appdata.join(STARTUP_SUBPATH)
}

/// 当前用户的启动文件夹。
pub fn startup_dir() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    if appdata.is_empty() {
        return None;
    }
    Some(startup_dir_from(Path::new(&appdata)))
}

/// 本程序的快捷方式完整路径。
pub fn shortcut_path() -> Option<PathBuf> {
    startup_dir().map(|dir| dir.join(SHORTCUT_NAME))
}

/// 当前 exe 的完整路径。
fn current_exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("AutoSignBJMF.exe"))
}

/// 自启快捷方式应该指向的 exe。
///
/// Scoop 安装要指向 `<root>\apps\<app>\current\...`，而不是具体版本目录：
/// 版本目录会在 `scoop update` 后被删掉，指向它等于下次开机自启失效。
fn desired_exe() -> PathBuf {
    let exe = current_exe();
    scoop_current_exe(&exe).unwrap_or(exe)
}

/// 启动时对齐的四种结果（外加失败）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Synced {
    /// 设置里开着，快捷方式原来是空的或指向别处 —— 已按当前 exe 重写
    Written,
    /// 设置里开着，快捷方式已经指向当前 exe
    UpToDate,
    /// 设置里关着，删掉了快捷方式
    Removed,
    /// 设置里关着，快捷方式本来就没有
    Absent,
    /// 设置里开着，但现有自启项由 Scoop 安装管理，本副本没有覆盖
    Kept,
    /// 创建 / 删除快捷方式失败
    Failed,
}

/// 把「设置里的意愿」落到启动文件夹，返回做了什么。
///
/// 这是升级 / 搬家路径的兜底：
/// - 换机器、换盘符后旧的快捷方式指向失效 → 改成当前 exe；
/// - 设置里关着但快捷方式还在 → 删掉。
///
/// 启动时自动调用不强制覆盖：如果当前跑的是开发/便携副本，而启动项已经指给
/// Scoop 安装，就保持不动，避免「开机启动的是另一份 exe、数据跑进用户目录」。
/// 用户在设置里显式切换时走 `set_enabled`，那是本人意愿，允许覆盖。
pub fn sync(enabled: bool) -> Synced {
    sync_with(enabled, false)
}

fn sync_with(enabled: bool, force: bool) -> Synced {
    let Some(path) = shortcut_path() else {
        return Synced::Failed;
    };
    if enabled {
        if target_is_ours(&path) {
            return Synced::UpToDate;
        }
        if !force && has_foreign_scoop_owner(&path) {
            return Synced::Kept;
        }
        if write_shortcut_to(&path) {
            Synced::Written
        } else {
            Synced::Failed
        }
    } else if path.is_file() {
        if std::fs::remove_file(&path).is_ok() {
            Synced::Removed
        } else {
            Synced::Failed
        }
    } else {
        Synced::Absent
    }
}

/// 启动项指向的是不是另一个 Scoop 安装（而当前进程不是 Scoop 那份）。
fn has_foreign_scoop_owner(shortcut: &Path) -> bool {
    if is_scoop_install(&current_exe()) {
        return false;
    }
    read_shortcut_target(shortcut)
        .map(|target| is_scoop_install(Path::new(&target)))
        .unwrap_or(false)
}

/// 登录后会不会自动启动**这一份**程序。
///
/// 只看快捷方式在不在不够：它可能指向另一份拷贝（换了盘符、挪了位置）。
pub fn is_active() -> bool {
    shortcut_path()
        .map(|path| target_is_ours(&path))
        .unwrap_or(false)
}

/// 开启 / 关闭开机自启；返回是否成功。
///
/// 用户显式切换时允许覆盖别处的启动项（`force = true`）。
pub fn set_enabled(enabled: bool) -> bool {
    match sync_with(enabled, true) {
        Synced::Written | Synced::UpToDate | Synced::Removed | Synced::Absent | Synced::Kept => {
            true
        }
        Synced::Failed => false,
    }
}

fn target_is_ours(shortcut: &Path) -> bool {
    read_shortcut_target(shortcut)
        .map(|target| same_text(Path::new(&target), &desired_exe()))
        .unwrap_or(false)
}

/// 路径比较：大小写不敏感，不解析 junction。
///
/// 故意不做 `canonicalize`：Scoop 的 `current` 和 `1.3.1` 会解析成同一个文件，
/// 但我们要把老的版本目录写法迁移成 `current`，所以必须按字面比较。
fn same_text(left: &Path, right: &Path) -> bool {
    let normalize = |path: &Path| path.to_string_lossy().replace('/', "\\").to_lowercase();
    normalize(left) == normalize(right)
}

/// COM 初始化守卫：只在初始化成功时配对 `CoUninitialize`。
struct ComGuard {
    initialized: bool,
}

impl ComGuard {
    fn new() -> Self {
        // 已经初始化过（例如界面线程是 STA）时会返回 S_FALSE，同样需要配对释放。
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self {
            initialized: hr.is_ok(),
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe { CoUninitialize() };
        }
    }
}

/// 创建快捷方式。成功返回 `true`。
fn write_shortcut_to(path: &Path) -> bool {
    write_shortcut_to_target(path, &desired_exe())
}

/// 按指定目标写快捷方式；测试里用来构造「指向别处」的场景。
fn write_shortcut_to_target(path: &Path, exe: &Path) -> bool {
    let _com = ComGuard::new();

    let Some(parent) = path.parent() else {
        return false;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return false;
    }
    let Some(work_dir) = exe.parent() else {
        return false;
    };

    let link: IShellLinkW = match unsafe {
        CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
    } {
        Ok(link) => link,
        Err(error) => {
            crate::ui_debug(&format!("autostart: CoCreateInstance 失败：{error}"));
            return false;
        }
    };

    let exe_text = HSTRING::from(exe.to_string_lossy().as_ref());
    let work_text = HSTRING::from(work_dir.to_string_lossy().as_ref());
    let args_text = HSTRING::from(LAUNCH_ARGUMENTS);
    let desc_text = HSTRING::from(crate::system::identity::APP_NAME);
    let link_text = HSTRING::from(path.to_string_lossy().as_ref());

    if let Err(error) = unsafe {
        link.SetPath(&exe_text)
            .and_then(|_| link.SetArguments(&args_text))
            .and_then(|_| link.SetWorkingDirectory(&work_text))
            .and_then(|_| link.SetDescription(&desc_text))
            .and_then(|_| link.SetIconLocation(&exe_text, 0))
    } {
        crate::ui_debug(&format!("autostart: 设置快捷方式属性失败：{error}"));
        return false;
    }

    let persist: IPersistFile = match link.cast() {
        Ok(persist) => persist,
        Err(error) => {
            crate::ui_debug(&format!("autostart: 取 IPersistFile 失败：{error}"));
            return false;
        }
    };
    if let Err(error) = unsafe { persist.Save(&link_text, true) } {
        crate::ui_debug(&format!("autostart: 保存快捷方式失败：{error}"));
        return false;
    }
    crate::ui_debug(&format!("autostart: 已写入 {}", path.display()));
    true
}

/// 读取快捷方式指向的目标路径。
fn read_shortcut_target(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let _com = ComGuard::new();
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let persist: IPersistFile = link.cast().ok()?;
    let link_text = HSTRING::from(path.to_string_lossy().as_ref());
    unsafe { persist.Load(&link_text, windows::Win32::System::Com::STGM_READ) }.ok()?;

    let mut buffer = [0u16; 32_768];
    let mut data = unsafe { std::mem::zeroed() };
    unsafe { link.GetPath(&mut buffer, &mut data, 0) }.ok()?;
    let length = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    if length == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..length]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 启动目录固定在_startup_子目录() {
        let appdata = Path::new(r"C:\Users\tester\AppData\Roaming");
        assert_eq!(
            startup_dir_from(appdata),
            Path::new(r"C:\Users\tester\AppData\Roaming")
                .join(r"Microsoft\Windows\Start Menu\Programs\Startup")
        );
        assert_eq!(SHORTCUT_NAME, "AutoSignBJMF.lnk");
        assert_eq!(LAUNCH_ARGUMENTS, "--tray");
    }

    #[test]
    fn 快捷方式往返_指向当前_exe() {
        let dir = std::env::temp_dir()
            .join("bjmf-autostart-test")
            .join(std::process::id().to_string());
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shortcut = dir.join("test.lnk");

        assert!(write_shortcut_to(&shortcut), "创建快捷方式失败");
        assert!(shortcut.is_file());
        let target = read_shortcut_target(&shortcut).expect("应能读回目标");
        assert!(
            same_text(Path::new(&target), &desired_exe()),
            "目标应指向当前测试进程：{target}"
        );
        assert!(target.to_lowercase().contains(".exe"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scoop_的启动项不被普通副本覆盖() {
        let dir = std::env::temp_dir()
            .join("bjmf-autostart-owner")
            .join(std::process::id().to_string());
        let _ = std::fs::remove_dir_all(&dir);
        // 造一个 Scoop 结构的假目标：<root>\apps\<app>\<version>\Fake.exe
        let fake = dir
            .join("FakeScoop")
            .join("apps")
            .join("autosignbjmf")
            .join("1.3.1")
            .join("Fake.exe");
        std::fs::create_dir_all(fake.parent().unwrap()).unwrap();
        std::fs::write(&fake, b"stub").unwrap();
        let shortcut = dir.join("owner.lnk");
        assert!(write_shortcut_to_target(&shortcut, &fake));

        assert!(
            has_foreign_scoop_owner(&shortcut),
            "指向 Scoop 安装的启动项应被识别"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 读取不存在的快捷方式返回_none() {
        let path = std::env::temp_dir().join("bjmf-autostart-missing.lnk");
        let _ = std::fs::remove_file(&path);
        assert_eq!(read_shortcut_target(&path), None);
    }
}
