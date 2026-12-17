//! 在线更新：查询 GitHub Releases、比较版本、下载并校验便携包。
//!
//! 发布约定与 `portable-releases` / `scoop-bucket` 保持一致：
//!
//! - release tag：`autosignbjmf-v<version>`
//! - 资产：`autosignbjmf-v<version>-windows-x64.zip` + `SHA256SUMS.txt`
//!
//! 这里只做无 UI 的部分：解析、下载、SHA-256 校验、生成辅助脚本。
//! 真正的「覆盖 exe 并重启」由辅助 PowerShell 脚本完成，避免正在运行的程序
//! 自己覆盖自己。

use std::fmt;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};

/// 发布仓库（与 Scoop 清单使用同一份资产）。
pub const RELEASES_API: &str =
    "https://api.github.com/repos/iceblyte/portable-releases/releases?per_page=30";
/// release tag 前缀。
pub const TAG_PREFIX: &str = "autosignbjmf-v";
/// 便携包资产后缀。
pub const ZIP_SUFFIX: &str = "-windows-x64.zip";
/// 校验和资产名。
pub const SUMS_ASSET: &str = "SHA256SUMS.txt";

const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// 完整安装包可能有 6 MB 以上，慢网络不能用 API 的 20 秒超时。
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const CHECKSUM_TIMEOUT: Duration = Duration::from_secs(60);

/// 语义化版本（只比较三段数字，够本项目用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let core = text.trim().trim_start_matches('v');
        let core = core.split(['-', '+']).next().unwrap_or(core);
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next().unwrap_or("0").parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// 一个可用的 release。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    pub page_url: String,
    pub notes: String,
    pub zip_name: String,
    pub zip_url: String,
    pub sums_url: String,
}

impl Release {
    pub fn zip_name_for(version: &Version) -> String {
        format!("autosignbjmf-v{version}{ZIP_SUFFIX}")
    }
}

/// 检查结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    /// 已经是最新版本（`latest` 是查询到的最高版本）。
    UpToDate { latest: Version },
    /// 有新版本。
    Available(Release),
}

/// 更新过程中的错误，直接给界面显示。
#[derive(Debug)]
pub enum UpdateError {
    Network(String),
    HttpStatus(u16),
    Parse(String),
    MissingAsset(String),
    Io(String),
    ChecksumMismatch { expected: String, actual: String },
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UpdateError::Network(message) => write!(f, "网络请求失败：{message}"),
            UpdateError::HttpStatus(code) => write!(f, "服务器返回 HTTP {code}"),
            UpdateError::Parse(message) => write!(f, "版本信息解析失败：{message}"),
            UpdateError::MissingAsset(name) => write!(f, "release 缺少资产：{name}"),
            UpdateError::Io(message) => write!(f, "文件操作失败：{message}"),
            UpdateError::ChecksumMismatch { expected, actual } => {
                write!(f, "SHA-256 不匹配（期望 {expected}，实际 {actual}）")
            }
        }
    }
}

impl std::error::Error for UpdateError {}

pub fn build_client() -> Result<reqwest::blocking::Client, UpdateError> {
    reqwest::blocking::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(format!("AutoSignBJMF/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| UpdateError::Network(error.to_string()))
}

/// 查询最新版本。
pub fn check(current: &Version) -> Result<CheckOutcome, UpdateError> {
    let client = build_client()?;
    check_with(&client, RELEASES_API, current)
}

/// 可注入 client / URL 的版本，便于用 httpmock 单测。
pub fn check_with(
    client: &reqwest::blocking::Client,
    api_url: &str,
    current: &Version,
) -> Result<CheckOutcome, UpdateError> {
    let response = client
        .get(api_url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .map_err(|error| UpdateError::Network(error.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(UpdateError::HttpStatus(status.as_u16()));
    }
    let text = response
        .text()
        .map_err(|error| UpdateError::Network(error.to_string()))?;
    let latest = latest_release(&text, current)?;
    Ok(latest)
}

/// 从 GitHub `GET /releases` 的 JSON 里挑出最新且比 `current` 新的版本。
pub fn latest_release(json: &str, current: &Version) -> Result<CheckOutcome, UpdateError> {
    let value: Value =
        serde_json::from_str(json).map_err(|error| UpdateError::Parse(error.to_string()))?;
    let items = value
        .as_array()
        .ok_or_else(|| UpdateError::Parse("release 列表不是数组".into()))?;

    let mut best: Option<Release> = None;
    for item in items {
        if item.get("draft").and_then(Value::as_bool).unwrap_or(false)
            || item
                .get("prerelease")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            continue;
        }
        let Some(tag) = item.get("tag_name").and_then(Value::as_str) else {
            continue;
        };
        let Some(version_text) = tag.strip_prefix(TAG_PREFIX) else {
            continue;
        };
        let Some(version) = Version::parse(version_text) else {
            continue;
        };

        let assets = item
            .get("assets")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let zip = assets.iter().find(|asset| {
            asset
                .get("name")
                .and_then(Value::as_str)
                .map(|name| name.ends_with(ZIP_SUFFIX))
                .unwrap_or(false)
        });
        let sums = assets.iter().find(|asset| {
            asset.get("name").and_then(Value::as_str) == Some(SUMS_ASSET)
        });
        let (Some(zip), Some(sums)) = (zip, sums) else {
            continue;
        };
        let Some(zip_name) = zip.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(zip_url) = zip.get("browser_download_url").and_then(Value::as_str) else {
            continue;
        };
        let Some(sums_url) = sums.get("browser_download_url").and_then(Value::as_str) else {
            continue;
        };

        let release = Release {
            version,
            tag: tag.to_string(),
            page_url: item
                .get("html_url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            notes: item
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            zip_name: zip_name.to_string(),
            zip_url: zip_url.to_string(),
            sums_url: sums_url.to_string(),
        };
        if best.as_ref().map(|item| item.version < version).unwrap_or(true) {
            best = Some(release);
        }
    }

    match best {
        Some(release) if release.version > *current => Ok(CheckOutcome::Available(release)),
        Some(release) => Ok(CheckOutcome::UpToDate {
            latest: release.version,
        }),
        None => Ok(CheckOutcome::UpToDate { latest: *current }),
    }
}

/// 从 `SHA256SUMS.txt` 里取出指定文件的哈希。
pub fn parse_sha256sums(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?;
        let name = name.trim_start_matches('*');
        if name == filename && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// 下载并校验后的更新包，辅助脚本已经写好。
#[derive(Debug, Clone)]
pub struct PreparedUpdate {
    pub version: Version,
    pub zip_path: PathBuf,
    pub script_path: PathBuf,
    pub exe_path: PathBuf,
}

/// 下载 zip、校验 SHA-256、生成辅助脚本。
pub fn prepare_update(
    client: &reqwest::blocking::Client,
    release: &Release,
    working_dir: &Path,
) -> Result<PreparedUpdate, UpdateError> {
    std::fs::create_dir_all(working_dir).map_err(|error| UpdateError::Io(error.to_string()))?;
    let zip_path = working_dir.join(&release.zip_name);

    let mut response = client
        .get(&release.zip_url)
        .timeout(DOWNLOAD_TIMEOUT)
        .send()
        .map_err(|error| UpdateError::Network(error.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(UpdateError::HttpStatus(status.as_u16()));
    }
    let mut file = std::fs::File::create(&zip_path)
        .map_err(|error| UpdateError::Io(error.to_string()))?;
    response
        .copy_to(&mut file)
        .map_err(|error| UpdateError::Network(error.to_string()))?;
    drop(file);

    let sums_text = client
        .get(&release.sums_url)
        .timeout(CHECKSUM_TIMEOUT)
        .send()
        .map_err(|error| UpdateError::Network(error.to_string()))?
        .error_for_status()
        .map_err(|error| match error.status() {
            Some(status) => UpdateError::HttpStatus(status.as_u16()),
            None => UpdateError::Network(error.to_string()),
        })?
        .text()
        .map_err(|error| UpdateError::Network(error.to_string()))?;
    let expected = parse_sha256sums(&sums_text, &release.zip_name)
        .ok_or_else(|| UpdateError::MissingAsset(format!("{} 中的 {}", SUMS_ASSET, release.zip_name)))?;
    let actual = sha256_file(&zip_path)?;
    if !actual.eq_ignore_ascii_case(&expected) {
        let _ = std::fs::remove_file(&zip_path);
        return Err(UpdateError::ChecksumMismatch { expected, actual });
    }

    let exe_path = std::env::current_exe()
        .map_err(|error| UpdateError::Io(error.to_string()))?;
    let script_path = write_helper_script(working_dir, std::process::id())?;

    Ok(PreparedUpdate {
        version: release.version,
        zip_path,
        script_path,
        exe_path,
    })
}

/// 计算文件的 SHA-256（小写十六进制）。
pub fn sha256_file(path: &Path) -> Result<String, UpdateError> {
    let mut file = std::fs::File::open(path).map_err(|error| UpdateError::Io(error.to_string()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| UpdateError::Io(error.to_string()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// 辅助脚本纯 ASCII，避免 Windows PowerShell 按 ANSI 代码页读中文路径出问题。
const HELPER_SCRIPT: &str = r#"param(
    [Parameter(Mandatory=$true)][int]$TargetPid,
    [Parameter(Mandatory=$true)][string]$ZipPath,
    [Parameter(Mandatory=$true)][string]$ExePath
)
$ErrorActionPreference = 'Stop'
$stage = $null
$log = Join-Path $env:TEMP 'AutoSignBJMF-update.log'
try {
    $deadline = (Get-Date).AddSeconds(60)
    while ((Get-Process -Id $TargetPid -ErrorAction SilentlyContinue) -and ((Get-Date) -lt $deadline)) {
        Start-Sleep -Milliseconds 300
    }
    $stage = Join-Path $env:TEMP ('AutoSignBJMF-update-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $stage | Out-Null
    Expand-Archive -LiteralPath $ZipPath -DestinationPath $stage -Force
    $source = Get-ChildItem -LiteralPath $stage -Recurse -Filter 'AutoSignBJMF.exe' -File | Select-Object -First 1
    if (-not $source) { throw 'AutoSignBJMF.exe not found in update archive.' }
    Copy-Item -LiteralPath $source.FullName -Destination $ExePath -Force
    Start-Process -FilePath $ExePath -WorkingDirectory (Split-Path -Parent $ExePath)
    "OK $(Get-Date -Format o) $ExePath" | Out-File -LiteralPath $log -Append -Encoding utf8
} catch {
    "FAIL $(Get-Date -Format o) $($_.Exception.Message)" | Out-File -LiteralPath $log -Append -Encoding utf8
    if (Test-Path -LiteralPath $ExePath) {
        Start-Process -FilePath $ExePath -WorkingDirectory (Split-Path -Parent $ExePath)
    }
} finally {
    if ($stage -and (Test-Path -LiteralPath $stage)) {
        Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath $ZipPath) {
        Remove-Item -LiteralPath $ZipPath -Force -ErrorAction SilentlyContinue
    }
}
"#;

/// 把辅助脚本写到临时目录，返回脚本路径。
pub fn write_helper_script(working_dir: &Path, target_pid: u32) -> Result<PathBuf, UpdateError> {
    std::fs::create_dir_all(working_dir).map_err(|error| UpdateError::Io(error.to_string()))?;
    let script_path = working_dir.join(format!(
        "AutoSignBJMF-update-{}-{}.ps1",
        target_pid,
        chrono::Local::now().format("%Y%m%d%H%M%S")
    ));
    // 脚本本身只含 ASCII 字符，路径都通过启动参数传入。
    let mut file = std::fs::File::create(&script_path)
        .map_err(|error| UpdateError::Io(error.to_string()))?;
    file.write_all(HELPER_SCRIPT.as_bytes())
        .map_err(|error| UpdateError::Io(error.to_string()))?;
    Ok(script_path)
}

/// 当前 exe 是否由 Scoop 安装。
///
/// 标准路径：`%USERPROFILE%\scoop\apps\<app>\current\AutoSignBJMF.exe`；
/// Scoop 也允许自定义根目录，所以额外识别「父目录叫 current、祖父目录的父目录叫 apps」。
pub fn is_scoop_install(exe: &Path) -> bool {
    let normalized = exe.to_string_lossy().replace('/', "\\").to_lowercase();
    if normalized.contains("\\scoop\\apps\\") || normalized.contains("\\scoop\\persist\\") {
        return true;
    }
    if let Some(root) = std::env::var_os("SCOOP") {
        if !root.is_empty() && exe.starts_with(Path::new(&root)) {
            return true;
        }
    }
    // <root>\apps\<app>\<version|current>\<exe>
    // Scoop 根目录可以自定义（例如 D:\Apps\Scoop\User），不一定是 \scoop\；
    // 所以这里按目录结构判断，版本目录和 current 都算。
    exe.parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .is_some_and(|name| name.eq_ignore_ascii_case("apps"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 版本解析与比较() {
        assert_eq!(
            Version::parse("1.3.0"),
            Some(Version {
                major: 1,
                minor: 3,
                patch: 0
            })
        );
        assert_eq!(Version::parse("v1.2.1").unwrap().patch, 1);
        assert_eq!(Version::parse("1.2").unwrap().patch, 0);
        assert!(Version::parse("1.2.3.4").is_none());
        assert!(Version::parse("abc").is_none());
        assert!(Version::parse("1.10.0").unwrap() > Version::parse("1.9.9").unwrap());
    }

    #[test]
    fn 解析_release_列表_只认本应用且跳过预发布() {
        let json = r#"[
          {
            "tag_name": "other-app-v9.9.9",
            "draft": false,
            "prerelease": false,
            "html_url": "https://example.com/other",
            "body": "",
            "assets": []
          },
          {
            "tag_name": "autosignbjmf-v1.4.0",
            "draft": false,
            "prerelease": true,
            "html_url": "https://example.com/pre",
            "body": "",
            "assets": []
          },
          {
            "tag_name": "autosignbjmf-v1.3.0",
            "draft": false,
            "prerelease": false,
            "html_url": "https://example.com/v1.3.0",
            "body": "notes",
            "assets": [
              {"name": "autosignbjmf-v1.3.0-windows-x64.zip", "browser_download_url": "https://example.com/a.zip"},
              {"name": "SHA256SUMS.txt", "browser_download_url": "https://example.com/SHA256SUMS.txt"}
            ]
          }
        ]"#;
        let current = Version::parse("1.2.1").unwrap();
        let outcome = latest_release(json, &current).unwrap();
        match outcome {
            CheckOutcome::Available(release) => {
                assert_eq!(release.version.to_string(), "1.3.0");
                assert_eq!(release.zip_name, "autosignbjmf-v1.3.0-windows-x64.zip");
                assert_eq!(release.notes, "notes");
            }
            other => panic!("应当发现新版本，实际 {other:?}"),
        }
    }

    #[test]
    fn 已是最新版本() {
        let json = r#"[{
          "tag_name": "autosignbjmf-v1.3.0",
          "draft": false,
          "prerelease": false,
          "html_url": "",
          "body": "",
          "assets": [
            {"name": "autosignbjmf-v1.3.0-windows-x64.zip", "browser_download_url": "https://example.com/a.zip"},
            {"name": "SHA256SUMS.txt", "browser_download_url": "https://example.com/sums"}
          ]
        }]"#;
        let outcome = latest_release(json, &Version::parse("1.3.0").unwrap()).unwrap();
        assert_eq!(
            outcome,
            CheckOutcome::UpToDate {
                latest: Version::parse("1.3.0").unwrap()
            }
        );
    }

    #[test]
    fn 没有匹配_release_时按当前版本() {
        let outcome = latest_release("[]", &Version::parse("1.3.0").unwrap()).unwrap();
        assert_eq!(
            outcome,
            CheckOutcome::UpToDate {
                latest: Version::parse("1.3.0").unwrap()
            }
        );
    }

    #[test]
    fn 校验和解析() {
        let text = "abc  other.zip\n\
                    0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  autosignbjmf-v1.3.0-windows-x64.zip\n";
        assert_eq!(
            parse_sha256sums(text, "autosignbjmf-v1.3.0-windows-x64.zip").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert_eq!(parse_sha256sums(text, "missing.zip"), None);
    }

    #[test]
    fn 计算文件_sha256() {
        let dir = std::env::temp_dir().join("bjmf-core-update-sha");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hello.txt");
        std::fs::write(&path, b"hello").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scoop_安装路径识别() {
        assert!(is_scoop_install(Path::new(
            r"C:\Users\me\scoop\apps\autosignbjmf\current\AutoSignBJMF.exe"
        )));
        assert!(is_scoop_install(Path::new(
            r"D:\Apps\Scoop\User\apps\autosignbjmf\current\AutoSignBJMF.exe"
        )));
        // 自定义根目录下的版本目录也要认（不依赖 SCOOP 环境变量）
        assert!(is_scoop_install(Path::new(
            r"C:\Tools\ScoopRoot\apps\autosignbjmf\1.3.1\AutoSignBJMF.exe"
        )));
        assert!(!is_scoop_install(Path::new(
            r"D:\Portable\AutoSignBJMF\AutoSignBJMF.exe"
        )));
    }
}
