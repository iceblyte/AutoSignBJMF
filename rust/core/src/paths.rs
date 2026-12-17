//! 数据目录解析。
//!
//! 规则与 Python 的 `desktop/paths.py` 完全一致：
//!
//! - **便携模式**：exe 同级存在 `data/` 目录 → 就地读写，U 盘可带走
//! - **常规模式**：没有 `data/` → `%USERPROFILE%\AutoSignBJMF\`
//!
//! 判定只看 exe 所在目录里有没有 `data/`，与当前工作目录无关
//! （双击、快捷方式、命令行在任何 cwd 启动，行为都一样）。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// 用户目录下的数据根名，也是注册表里 Run 项的值名。
pub const APP_NAME: &str = "AutoSignBJMF";

/// 已解析的数据目录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    root: PathBuf,
    portable: bool,
}

/// 识别 Scoop 布局：`<root>\apps\<app>\<version|current>\<exe>`。
///
/// 返回 `(root, app_dir, install_dir)`；根目录必须带 Scoop 的 `shims\` 或
/// `persist\`，避免把普通目录误判成 Scoop。
fn scoop_parts(exe: &Path) -> Option<(PathBuf, PathBuf, PathBuf)> {
    let install_dir = exe.parent()?;
    let app_dir = install_dir.parent()?;
    let apps_dir = app_dir.parent()?;
    if !apps_dir
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("apps"))
    {
        return None;
    }
    let root = apps_dir.parent()?;
    if !(root.join("shims").is_dir() || root.join("persist").is_dir()) {
        return None;
    }
    Some((
        root.to_path_buf(),
        app_dir.to_path_buf(),
        install_dir.to_path_buf(),
    ))
}

/// Scoop 版的数据目录：`<root>\persist\<app>\data`。
///
/// 正常情况下 Scoop 会在安装目录里建一个 `data` junction 指到这里；
/// 但清单漏写 `persist`、junction 被清理工具删掉、或旧版本安装时，
/// 光看 exe 旁边有没有 `data/` 就会误判成非便携模式。
pub fn scoop_persist_dir(exe: &Path) -> Option<PathBuf> {
    let (root, app_dir, _) = scoop_parts(exe)?;
    let app_name = app_dir.file_name()?;
    Some(root.join("persist").join(app_name).join("data"))
}

/// Scoop 版稳定的 exe 路径：把版本目录换成 `current` junction。
///
/// 自启快捷方式必须指向 `current`，否则 `scoop update` 删掉旧版本目录后
/// 快捷方式就指向一个不存在的文件。已经在 `current` 下则返回 `None`。
pub fn scoop_current_exe(exe: &Path) -> Option<PathBuf> {
    let (_, app_dir, install_dir) = scoop_parts(exe)?;
    if install_dir
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("current"))
    {
        return None;
    }
    let current = app_dir.join("current");
    if !current.is_dir() {
        return None;
    }
    Some(current.join(exe.file_name()?))
}

impl Paths {
    /// 纯函数版：给定 exe 目录与用户主目录，算出数据目录。
    ///
    /// 顺序：exe 同级 `data/`（便携）→ Scoop `persist\<app>\data` →
    /// `%USERPROFILE%\AutoSignBJMF`。抽成纯函数是为了能测。
    pub fn resolve(exe_dir: &Path, home: &Path) -> Self {
        let portable_dir = exe_dir.join("data");
        if portable_dir.is_dir() {
            Self {
                root: portable_dir,
                portable: true,
            }
        } else if let Some(persist) = scoop_persist_dir(&exe_dir.join("AutoSignBJMF.exe")) {
            // Scoop 安装：即使 data junction 缺失也认 persist 目录，
            // 不能回退到用户目录，否则同一份程序会出现两套数据。
            Self {
                root: persist,
                portable: false,
            }
        } else {
            Self {
                root: home.join(APP_NAME),
                portable: false,
            }
        }
    }

    /// 按当前进程的真实路径解析。
    ///
    /// 环境变量 `AUTOSIGN_DATA_DIR` 可以强制指定数据目录：便携部署、做演示、
    /// 或者在同一台机器上跑两套互不干扰的数据时用得上。
    pub fn for_current_process() -> Self {
        if let Some(dir) = std::env::var_os("AUTOSIGN_DATA_DIR") {
            if !dir.is_empty() {
                return Self {
                    root: PathBuf::from(dir),
                    portable: false,
                };
            }
        }
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        Self::resolve(&exe_dir, &home_dir())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn is_portable(&self) -> bool {
        self.portable
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("data.json")
    }

    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    pub fn log_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    /// `logs/` 下的日志文件，按日期升序返回 `(YYYY-MM-DD, 完整路径)`。
    ///
    /// 只认 `app-<日期>.log` 这种命名；目录里别人放的东西一概不碰。
    pub fn log_files(&self) -> Vec<(String, PathBuf)> {
        let Ok(entries) = fs::read_dir(self.log_dir()) else {
            return Vec::new();
        };
        let mut files: Vec<(String, PathBuf)> = entries
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| {
                let path = entry.path();
                let name = path.file_name()?.to_str()?;
                let date = name.strip_prefix("app-")?.strip_suffix(".log")?;
                // 只接受能解析成日期的，别把 app-old.log 也当成日志
                if chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_err() {
                    return None;
                }
                Some((date.to_string(), path))
            })
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        files
    }

    /// 确保数据目录与 `logs/` 存在。
    pub fn ensure(&self) -> io::Result<()> {
        fs::create_dir_all(self.log_dir())
    }

    /// 把老版本散落在 exe 旁边的 `data.json` 搬进数据目录。
    ///
    /// 只在目标文件不存在时动手；失败不阻断启动（用户重新扫码即可）。
    pub fn migrate_legacy(&self, exe_dir: &Path) -> Option<PathBuf> {
        let destination = self.config_file();
        if destination.exists() {
            return None;
        }
        let candidates = [exe_dir.join("data.json"), exe_dir.join("data").join("data.json")];
        for candidate in candidates {
            if candidate.is_file() && candidate != destination {
                if fs::copy(&candidate, &destination).is_ok() {
                    return Some(candidate);
                }
            }
        }
        None
    }
}

/// `%USERPROFILE%`（Windows）或 `$HOME`（其它平台）。
pub fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("bjmf-core-paths").join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn 有_data_目录时走便携模式() {
        let exe = sandbox("portable/exe");
        let home = sandbox("portable/home");
        fs::create_dir_all(exe.join("data")).unwrap();

        let paths = Paths::resolve(&exe, &home);
        assert!(paths.is_portable());
        assert_eq!(paths.root(), exe.join("data").as_path());
        assert_eq!(paths.config_file(), exe.join("data").join("data.json"));
    }

    #[test]
    fn 没有_data_目录时落到用户目录() {
        let exe = sandbox("user/exe");
        let home = sandbox("user/home");

        let paths = Paths::resolve(&exe, &home);
        assert!(!paths.is_portable());
        assert_eq!(paths.root(), home.join(APP_NAME).as_path());
        assert_eq!(paths.settings_file(), home.join(APP_NAME).join("settings.json"));
    }

    #[test]
    fn scoop_布局用持久化目录() {
        let root = sandbox("scoop/root");
        fs::create_dir_all(root.join("shims")).unwrap();
        let data = root.join("persist").join("autosignbjmf").join("data");
        fs::create_dir_all(&data).unwrap();
        let exe_dir = root.join("apps").join("autosignbjmf").join("1.3.1");
        fs::create_dir_all(&exe_dir).unwrap();
        let home = sandbox("scoop/home");

        // 安装目录里没有 data junction，也必须认 persist，不能落到用户目录
        let paths = Paths::resolve(&exe_dir, &home);
        assert!(!paths.is_portable());
        assert_eq!(paths.root(), data.as_path());
    }

    #[test]
    fn 版本目录换成_current_以便跨更新() {
        let root = sandbox("scoop-current/root");
        fs::create_dir_all(root.join("shims")).unwrap();
        let app = root.join("apps").join("autosignbjmf");
        let version = app.join("1.3.1");
        fs::create_dir_all(&version).unwrap();
        fs::create_dir_all(app.join("current")).unwrap();

        assert_eq!(
            scoop_current_exe(&version.join("AutoSignBJMF.exe")),
            Some(app.join("current").join("AutoSignBJMF.exe"))
        );
        // 已经在 current 下，不需要改
        assert_eq!(
            scoop_current_exe(&app.join("current").join("AutoSignBJMF.exe")),
            None
        );
    }

    #[test]
    fn 缺少_scoop_标记时不误判() {
        let root = sandbox("not-scoop/root");
        let exe_dir = root.join("apps").join("autosignbjmf").join("1.3.1");
        fs::create_dir_all(&exe_dir).unwrap();
        let home = sandbox("not-scoop/home");

        let paths = Paths::resolve(&exe_dir, &home);
        assert_eq!(paths.root(), home.join(APP_NAME).as_path());
        assert_eq!(scoop_current_exe(&exe_dir.join("AutoSignBJMF.exe")), None);
    }

    #[test]
    fn ensure_建出日志目录() {
        let exe = sandbox("ensure/exe");
        let home = sandbox("ensure/home");
        let paths = Paths::resolve(&exe, &home);

        paths.ensure().unwrap();
        assert!(paths.log_dir().is_dir());
    }

    #[test]
    fn 迁移老配置只在目标不存在时发生() {
        let exe = sandbox("migrate/exe");
        let home = sandbox("migrate/home");
        fs::write(exe.join("data.json"), r#"{"students":[]}"#).unwrap();
        // 老版本也可能是 data/data.json（便携目录里）
        fs::create_dir_all(exe.join("data")).unwrap();

        let paths = Paths::resolve(&exe, &home);
        // 便携模式下 data/ 就是根，直接命中，不需要迁移
        assert!(paths.is_portable());

        let user_paths = Paths {
            root: home.join(APP_NAME),
            portable: false,
        };
        user_paths.ensure().unwrap();
        let moved = user_paths.migrate_legacy(&exe);
        assert!(moved.is_some());
        assert!(user_paths.config_file().is_file());

        // 第二次调用不再覆盖
        assert!(user_paths.migrate_legacy(&exe).is_none());
    }
}
