//! 桌面端的更新控制器：状态机、Scoop 感知、下载与重启。
//!
//! 网络与校验逻辑在 `bjmf_core::update`；这里只负责：
//! - 把结果整理成界面能直接显示的状态；
//! - 判断当前是否由 Scoop 安装；
//! - 启动辅助 PowerShell 脚本并退出当前进程。

use std::path::PathBuf;

use bjmf_core::update::{
    build_client, check, is_scoop_install as core_is_scoop_install, prepare_update, CheckOutcome,
    PreparedUpdate, Release, Version,
};

/// 关于页里「软件更新」这一行的状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdatePhase {
    /// 由 Scoop 安装：内置更新器禁用。
    Scoop,
    /// 还没检查过。
    Idle,
    /// 正在查询 GitHub。
    Checking,
    /// 已是最新版本。
    UpToDate { version: String },
    /// 发现新版本。
    Available { version: String },
    /// 正在下载 / 校验。
    Downloading { version: String },
    /// 检查或下载失败。
    Failed { message: String },
}

impl UpdatePhase {
    pub fn is_busy(&self) -> bool {
        matches!(self, UpdatePhase::Checking | UpdatePhase::Downloading { .. })
    }

    /// 状态文字。
    pub fn label(&self) -> String {
        match self {
            UpdatePhase::Scoop => "Scoop 安装 · 请使用 scoop update autosignbjmf".to_string(),
            UpdatePhase::Idle => "尚未检查".to_string(),
            UpdatePhase::Checking => "正在检查…".to_string(),
            UpdatePhase::UpToDate { version } => format!("已是最新版本 v{version}"),
            UpdatePhase::Available { version } => format!("发现新版本 v{version}"),
            UpdatePhase::Downloading { version } => format!("正在下载并校验 v{version}…"),
            UpdatePhase::Failed { message } => format!("检查失败：{message}"),
        }
    }

    /// 按钮文字。
    pub fn action_label(&self) -> &'static str {
        match self {
            UpdatePhase::Scoop => "Scoop 更新说明",
            UpdatePhase::Checking => "检查中…",
            UpdatePhase::Available { .. } => "立即更新",
            UpdatePhase::Downloading { .. } => "更新中…",
            _ => "检查更新",
        }
    }
}

/// 当前程序版本。
pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version {
        major: 0,
        minor: 0,
        patch: 0,
    })
}

/// 当前 exe 是否由 Scoop 安装。
pub fn is_scoop_install() -> bool {
    std::env::current_exe()
        .map(|exe| core_is_scoop_install(&exe))
        .unwrap_or(false)
}

/// 后台线程里执行的检查（阻塞网络）。
pub fn check_blocking() -> Result<CheckOutcome, String> {
    check(&current_version()).map_err(|error| error.to_string())
}

/// 后台线程里执行下载 + 校验 + 写辅助脚本。
pub fn download_and_prepare(release: &Release) -> Result<PreparedUpdate, String> {
    let client = build_client().map_err(|error| error.to_string())?;
    let dir = update_working_dir();
    prepare_update(&client, release, &dir).map_err(|error| error.to_string())
}

/// 更新包与辅助脚本放在临时目录。
pub fn update_working_dir() -> PathBuf {
    std::env::temp_dir().join("AutoSignBJMF-update")
}

/// 启动辅助脚本。脚本会等当前进程退出后覆盖 exe 并重启。
pub fn launch_helper(prepared: &PreparedUpdate) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let script = prepared.script_path.display().to_string();
    let zip = prepared.zip_path.display().to_string();
    let exe = prepared.exe_path.display().to_string();

    let mut command = std::process::Command::new("powershell.exe");
    command
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
            &script,
            "-TargetPid",
            &std::process::id().to_string(),
            "-ZipPath",
            &zip,
            "-ExePath",
            &exe,
        ])
        .creation_flags(CREATE_NO_WINDOW);

    command.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 状态文字与按钮文案() {
        assert_eq!(UpdatePhase::Idle.label(), "尚未检查");
        assert_eq!(
            UpdatePhase::Available {
                version: "1.3.1".into()
            }
            .label(),
            "发现新版本 v1.3.1"
        );
        assert_eq!(
            UpdatePhase::Available {
                version: "1.3.1".into()
            }
            .action_label(),
            "立即更新"
        );
        assert!(UpdatePhase::Scoop.label().contains("scoop update"));
        assert!(UpdatePhase::Checking.is_busy());
        assert!(!UpdatePhase::Idle.is_busy());
    }

    #[test]
    fn 当前版本可以解析() {
        let version = current_version();
        assert!(version.major >= 1);
    }
}
