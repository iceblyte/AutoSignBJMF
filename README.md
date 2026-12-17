<div align="center">

<img src="doc/app/logo.png" width="88" alt="班级魔方自动签到">

# 班级魔方自动签到

**Windows 桌面端 · 微信扫码登录 · 到点自动签到 · 关窗继续跑**

[![release](https://img.shields.io/github/v/release/iceblyte/AutoSignBJMF?color=2f6feb&label=release)](https://github.com/iceblyte/AutoSignBJMF/releases)
[![platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-2f6feb)](#系统要求)
[![rust](https://img.shields.io/badge/Rust-GPUI-000?logo=rust&logoColor=white)](rust/)
[![license](https://img.shields.io/badge/license-MIT-0d9488)](LICENSE)

一个单文件 exe，双击就能用：扫码登录、在地图上点一下位置、设好时间点，剩下的交给托盘。

</div>

![主界面](doc/app/main-light.png)

> 本文所有截图都来自**虚构的演示数据**（姓名、班级、坐标、推送 Key 均为示例值），与任何真实账号无关。

---

## 这个项目解决什么问题

班级魔方的定位签到要求「在指定时间、指定地点」提交一次带经纬度的表单。人不在电脑前、或者只是懒得准点守着，就会漏签。

这个 exe 把这件事变成三件小事：

1. **扫一次码** —— 拿到登录凭证，不用抓包、不用手抄 Cookie；
2. **点一次地图** —— 坐标从高德拾取器粘回来；
3. **设几个时间点** —— 到点自动提交，失败自动重试。

关掉窗口它缩进托盘继续跑，开机自启，一个进程、一份配置、一个单文件。

> 上游 [emocat17/AutoSignBJMF](https://github.com/emocat17/AutoSignBJMF) 已于 2026.09.01 停止维护；本仓库接手后把桌面端重写成了 Rust（GPUI）。签到逻辑本身没有变——仍然是纯 HTTP 请求加 HTML 解析，不注入脚本、不改协议。上游学校的签到方式后来变了，**这里只维护 GPS 定位签到这一条路径**，其他签到类型请参考 [JasonYANG170/AutoCheckBJMF](https://github.com/JasonYANG170/AutoCheckBJMF)。

---

## 特性

| 能力 | 说明 |
| --- | --- |
| **单文件** | 约 14 MB，静态 CRT，不依赖 Python / VC++ 运行库，解压即用 |
| **多账号** | 侧栏列表管理，每个账号独立 Cookie、坐标、通知渠道、暂停状态 |
| **扫码添加** | 微信扫码一次拿全 Cookie 与班级，凭证过期时状态直接标「需重新登录」 |
| **地图拾取** | 内置「拾取」按钮跳转高德坐标拾取器，粘回经纬度即可 |
| **多时间点** | 一天可设多个时间，点选式（5 分钟一档）+ 快捷时间，按本机时间触发 |
| **失败重试** | 1–10 次、间隔 1–60 分钟；只重跑失败的账号，已签成的不重复提交 |
| **通知** | Server 酱（微信）、Qmsg 酱（QQ）按账号配置，可单独开关，一轮结束发汇总 |
| **托盘常驻** | 关窗 = 销毁窗口，内存从 ~17 MB 掉到 ~4 MB，签到继续 |
| **开机自启** | 在开始菜单「启动」文件夹放快捷方式，`--tray` 静默启动，不写注册表 |
| **单实例** | 重复双击不会起第二份，只会把已在运行的窗口唤到前台 |
| **主题** | 浅色 / 深色 / 跟随系统，与 Web 端同一套设计令牌 |
| **日志** | 界面最近 200 行 + 按天落盘 + 保留天数 + 一键复制 / 清空 / 打开目录 |
| **导入导出** | 导出配置（含账号，不含日志）；导入兼容裸 `data.json`，可从 Python 版直接迁移 |

---

## 快速开始

### 1. 下载

到 [Releases](https://github.com/iceblyte/AutoSignBJMF/releases) 拿最新的包，两个文件内容一样，只是数据位置不同：

| 文件 | 适合 | 数据放在 |
| --- | --- | --- |
| `AutoSignBJMF-portable-v1.3.3.zip` | **推荐**。解压到任意目录（U 盘也行），配置跟着文件夹走 | exe 同级 `data\` |
| `AutoSignBJMF-v1.3.3.exe` | 只想放一个文件在桌面 | `C:\Users\<用户名>\AutoSignBJMF\` |

判断规则很简单：**exe 旁边有没有 `data\` 目录**。有就是便携模式，没有就写用户目录。

也可以用 Scoop 安装和更新：

```powershell
scoop bucket add iceblyte https://github.com/iceblyte/scoop-bucket
scoop install iceblyte/autosignbjmf
scoop update iceblyte/autosignbjmf
```

Scoop 安装的数据放在 Scoop 持久化目录：`%USERPROFILE%\scoop\persist\autosignbjmf\data`（自定义 Scoop 根目录时相应变化），`scoop update` 不会覆盖配置。

### 系统要求

- Windows 10 / 11，x64
- 无需安装 Python、无需 VC++ 运行库（release 产物是静态 CRT，只依赖系统 DLL）
- 首次运行如果被 SmartScreen 拦下，是因为**没有代码签名**：`更多信息` → `仍要运行`，或自行从源码构建

### 2. 第一次打开：三步

空状态下界面会直接给你三步引导：

![第一次打开](doc/app/empty.png)

| 步骤 | 做什么 | 说明 |
| --- | --- | --- |
| ① 扫码登录 | 点「＋ 添加账号」→ 微信扫码 | 不用抓包，扫完自动填 Cookie、姓名、班级 |
| ② 地点与时间 | 点「拾取」打开高德坐标拾取器，粘回经纬度；点「＋ 添加」设时间点 | 可加多个账号、多个时间点 |
| ③ 交给后台 | 点「保存」，然后直接关窗口 | 缩到托盘继续跑，失败按设定重试 |

也可以从旧版直接搬家：设置 → 数据 → **导入配置**，选旧的 `data.json` 即可（裸 `data.json` 与导出的打包格式都认）。

### 3. 让它一直在后台

- **关闭窗口**默认 = 最小化到托盘，调度不停（可在设置里改成「直接退出」）；
- **开机自启**首次运行默认开启：在 `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\AutoSignBJMF.lnk` 创建快捷方式，不写注册表；可在设置 → 常规里关闭；
- 托盘图标左键单击 / 双击打开窗口，右键是菜单：

```
打开主窗口
立即签到全部
暂停全部 / 恢复全部
开机自启（已开启 / 已关闭）
设置
退出
```

> Windows 11 默认把新图标收进「隐藏的图标」里。想让它常驻任务栏，到 `设置 → 个性化 → 任务栏 → 其他系统托盘图标` 里打开本程序。

### 4. 检查更新

绿色版启动后会自动查询 GitHub Releases，也可以到 **设置 → 关于 → 软件更新** 手动检查。发现新版本后确认即可下载、校验、覆盖并自动重启。

Scoop 安装会禁用内置更新器，请在终端运行 `scoop update autosignbjmf`；关于页也会显示这条命令并支持一键复制。

---

## 界面导览

### 主界面

左边是账号列表（状态、班级、下次执行时间），中间是当前账号的位置、通知、时间点与重试，下面是可滚动的运行日志，底部状态栏常驻「下次执行还剩多久」。

- 右上「**立即签到**」跑一轮（也可以 `Ctrl + Enter`）；
- 「**暂停此账号**」只停当前账号，侧栏底部「**全部账号 · 暂停**」一键停全部；
- 日志右上角三件套：**复制**（写进剪贴板，中文不乱码）/ **清空** / **打开目录**。

### 时间点

![添加执行时间](doc/app/time-picker.png)

点「＋ 添加」弹出选择面板：快捷时间（07:30 / 12:00 / 21:30 / 当前时间）+ 时、分两列点选，分钟 5 分钟一档。已经存在的时间会被拦下并置灰「添加」，不会存进重复项。

### 设置

**常规**：开机自启、关窗行为、单实例说明、主题。

![设置 · 常规](doc/app/settings-general.png)

**数据**：数据目录（可一键打开）、日志行数与文件数、保留天数、导出 / 导入配置。

![设置 · 数据](doc/app/settings-data.png)

设置都是**即时保存**的，没有「确定 / 应用」那一套；左侧导航第三项「关于」里是版本号与许可证。

### 深色主题

![深色主题](doc/app/main-dark.png)

「跟随系统」会读 Windows 的浅色 / 深色设置，手动切换后立即生效，选择会落盘。

---

## 它怎么工作

```mermaid
flowchart LR
    A[托盘常驻进程] -->|到点 / 立即签到| B[调度器<br/>时间点 · 重试 · 暂停]
    B --> C[单轮编排<br/>runner]
    C --> D[站点交互<br/>探测签到项 · 提交坐标]
    D --> E[班级魔方]
    D --> F{结果判定}
    F -->|失败且值得重试| B
    F --> G[通知<br/>Server 酱 / Qmsg 酱]
    F --> H[日志 + 界面状态]
```

- **时间点**：按本机时间算下一次触发，跨零点自动顺延；
- **重试**：只有「接口真出错」才重试，Cookie 失效（跳过）不浪费次数，已签成的账号不会被重复提交；
- **签到**：先探测 `punchs` / `daka` 两类签到项，再按账号坐标提交表单，最后按页面标题与横幅判定六种状态（签到成功 / 已签到 / 签到未开始 / 无进行中签到 / 出错 / 跳过）；
- **通知**：一轮结束后按渠道汇总，可单独关闭某个渠道（关闭不删 Key）。

Rust 侧分三层，`core` 全是纯逻辑、没有 UI，可以直接单测：

```
rust/
├── core/     签到流程、配置读写、时间点、调度、通知、扫码（无 UI，104 个测试）
├── cli/      bjmf-rs：与 Python 版对拍的命令行入口
└── app/      GPUI 桌面端：窗口、托盘、设置、弹窗（68 个测试）
```

---

## 数据放在哪

| 形态 | 数据目录 |
| --- | --- |
| 便携版（exe 同级有 `data\`） | `<exe 所在目录>\data\` |
| 单文件版（没有 `data\`） | `C:\Users\<用户名>\AutoSignBJMF\` |
| Scoop 安装（manifest `persist: data`） | `<Scoop 根目录>\persist\autosignbjmf\data`，`scoop update` 不会覆盖 |
| 环境变量 `AUTOSIGN_DATA_DIR` | 强制指定（做演示、跑测试用） |

目录里就这几样东西：

```
data\
├── data.json     账号：姓名、班级、经纬度、Cookie、通知 Key
├── settings.json 本机设置：时间点、重试、主题、关窗行为、日志保留
└── logs\
    └── app-YYYY-MM-DD.log   按天切分的运行日志
```

`data.json` 的字段（全部是可选的，缺字段按默认值处理，未知字段原样保留）：

```json
{
  "students": [
    {
      "name": "用户备注",
      "class": "班级ID",
      "lat": "纬度",
      "lng": "经度",
      "acc": "30",
      "cookie": "登录 Cookie",
      "QmsgKEY": "QQ 推送 Key（可留空）",
      "WXKey": "微信推送 Key（可留空）"
    }
  ]
}
```

**迁移**：整个 `data\` 目录拷走就是完整搬家；只想搬账号就用「导出配置 / 导入配置」。两版（Rust / Python）共用同一份 `data.json`，可以互相读。

---

## 命令行：`bjmf-rs`

`rust/cli` 是个对拍工具，用来证明 Rust 版与 Python 版行为一致，也方便在服务器上跑一次：

```bash
cd rust
cargo run -p bjmf-cli -- --check     # 只读：打印账号、时间点、下次执行时间
cargo run -p bjmf-cli -- --plan      # 只读：打印下一次执行的时间（给脚本用）
cargo run -p bjmf-cli -- --once      # 真跑一轮，退出码与 Python 版一致
cargo run -p bjmf-cli -- --once -c /path/to/data.json
```

退出码：`0` = 至少一个账号不是硬失败（或没有账号），`1` = 全部硬失败，`2` = 参数错误。

---

## 其他运行形态（Python 版）

仓库里仍保留着早期那套 Python 实现，共用同一份 `data.json`，适合没有 Windows 桌面、或者想跑在服务器上的场景：

| 形态 | 入口 | 适合 |
| --- | --- | --- |
| 命令行单次 | `python BJMF.py` | 手动验证 / 配合自己的定时器 |
| 本地常驻 | `python signin_loop.py --times 07:30,21:31` | 白天电脑常开，按本机时间触发 |
| Web 管理端 | `python web_signin/run.py` → `http://127.0.0.1:9988` | 浏览器里扫码建任务、看日志；`/manage` 需要管理员 Key |
| GitHub Actions | `.github/workflows/auto-signin.yml` | 零成本，但官方 `schedule` 高峰会延迟，**不保证准点** |
| Docker / systemd | `docker compose up -d`、`deploy/signin-loop.service` | 有 VPS / NAS，7×24 在线 |

```bash
pip install -r requirements.txt
python BJMF.py                       # 先手动跑一次确认配置
python signin_loop.py --times 07:30  # 常驻
```

Python 版依赖 `requests` + `BeautifulSoup`，测试全程 mock、不会发出真实请求（`pytest`）。完整的配置抓取、Actions Secret 配置、Docker / systemd 部署、Web 管理端鉴权说明都在 **[doc/python-legacy.md](doc/python-legacy.md)**。

> 桌面端已经覆盖了 Python 版的所有日常用法，新用户直接用 exe 即可；Python 版留在这里是为了「能在 Linux 服务器上跑」这件事。

---

## 从源码构建

### 桌面端（Rust / GPUI）

需要 rustup 的 MSVC 目标与 LLVM 的 `clang-cl` / `lld-link`，以及 MSVC CRT + Windows SDK 的头和库：

```bash
scoop install llvm
rustup toolchain install stable-x86_64-pc-windows-msvc
rustup default stable-x86_64-pc-windows-msvc
cargo install cargo-xwin --locked
XWIN_CACHE_DIR='D:\Tools\xwin-cache' cargo xwin cache xwin   # 拉 CRT + SDK
```

release 构建还需要 `fxc.exe`（GPUI 的 Windows 后端用它预编译着色器），设 `GPUI_FXC_PATH` 指过去即可；debug 构建不需要。取法与原理见 [rust/README.md](rust/README.md)。

```bash
cargo run -p bjmf-app                                    # 直接跑（用默认数据目录）
AUTOSIGN_DATA_DIR=app/demo cargo run -p bjmf-app         # 用仓库自带的演示数据
cargo run -p bjmf-app -- --tray                          # 只进托盘，不开窗

powershell -File build\build-rust.ps1 -Release           # 出 exe + 便携 zip
```

产物：`dist\release\AutoSignBJMF-v<版本>.exe`、`AutoSignBJMF-portable-v<版本>.zip`、Scoop 用的 `autosignbjmf-v<版本>-windows-x64.zip`（单一顶层目录、包内不含任何账号数据）以及 `SHA256SUMS.txt`。版本号唯一来源是 `rust/Cargo.toml` 的 workspace version，脚本会核对 `app.rc` 的 `FILEVERSION`，不一致直接报错。

### 测试

```bash
cd rust
cargo test --workspace        # 172 passed（core 104 + app 68）
```

签到相关的 HTTP 交互用 `httpmock` 打桩，**不会发出真实请求、不会产生真实签到**。

---

## 目录结构

```
AutoSignBJMF/
├── rust/                          # 现在的桌面端（Rust）
│   ├── core/                      #   签到、配置、时间点、调度、通知、扫码（无 UI）
│   ├── cli/                       #   bjmf-rs：命令行对拍工具
│   ├── app/                       #   GPUI 窗口、托盘、设置、弹窗
│   ├── app/demo/                  #   演示数据（截图与本地调试用，全部虚构）
│   └── README.md                  #   构建踩坑、内存实测、组件库用法
├── build/                         # 打包脚本（build-rust.ps1 / build.ps1）与图标生成
├── doc/
│   ├── app/                       #   本文用到的界面截图
│   └── python-legacy.md           #   Python 版的配置 / 部署 / 鉴权说明
├── design/                        # 设计稿与原型（改 UI 先改这里）
├── utils/                         # Python 版签到逻辑
├── web_signin/                    # Python 版 Web 管理端（Flask + APScheduler）
├── desktop/                       # Python 版桌面端（tkinter，历史实现）
├── deploy/                        # Windows 计划任务脚本、systemd 单元
├── .github/workflows/             # GitHub Actions 定时签到
└── tests/                         # Python 版 pytest 用例
```

---

## 常见问题

**关掉窗口，还会签到吗？**
默认会。关窗 = 销毁窗口 + 切到后台模式，进程和调度都还在，内存约 4 MB。只有把设置里的关窗行为改成「直接退出」，或者托盘菜单点「退出」，才会真正停。

**托盘里找不到图标？**
Win11 默认折叠新图标，见上面「让它一直在后台」里的路径把它打开。图标也可能被安全软件拦了，检查一下拦截记录。

**账号显示「需重新登录」？**
Cookie 过期了。这个状态下不会去提交签到（省一次无效请求）。重新点「＋ 添加账号」扫一次码，会**新增**一条账号并带上新的 Cookie —— 再把旧的那条删掉（底部状态栏右侧「删除账号」，有二次确认），最后补上坐标即可。

**时间点怎么算的？**
按**本机时间**，不是 UTC。只有 GitHub Actions 那种 cron 才需要减 8 小时。

**换电脑 / 换盘符，配置还在吗？**
便携版配置在 exe 同级的 `data\`，整个文件夹拷走就跟着走。开机自启写在**当前用户的开始菜单启动文件夹**（`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\AutoSignBJMF.lnk`），换机器后程序启动时会按设置重写一次，不会出现「界面显示开着、其实没起来」。

**删了一个账号，别的账号状态串了？**
不会。删除时会同步挪动后面账号的「失败 / 需登录 / 单账号暂停」标记，都有用例覆盖。

**杀软报毒？**
单文件、无签名、会创建开始菜单启动快捷方式的常驻程序，被启发式引擎误报很常见。可以自行从源码构建，或把目录加白。

---

## 隐私与免责

- `data.json` 里有 Cookie、经纬度、推送 Key，**只保存在你自己的机器上**，程序不会上传任何数据；仓库根目录的 `data.json`、`.env`、`web_signin/db/` 都已在 `.gitignore` 里。
- 桌面端的「导出配置」会把账号凭证一起写进 json，**别随手发给别人**；截图、日志对外分享前请检查 Cookie、班级 ID、经纬度。
- 本文截图使用虚构演示数据；仓库 `doc/app/` 下的图片可以放心引用。
- 本项目仅供学习与技术交流，**请遵守所在学校的规定**，因使用本工具产生的一切后果由使用者自行承担。

## 致谢

- [JasonYANG170/AutoCheckBJMF](https://github.com/JasonYANG170/AutoCheckBJMF) —— 最初的签到实现
- [emocat17/AutoSignBJMF](https://github.com/emocat17/AutoSignBJMF) —— 本仓库的直接上游
- [gpui](https://github.com/zed-industries/zed) / gpui-kit —— 桌面端 UI 框架
- [tray-icon](https://github.com/tauri-apps/tray-icon) —— 托盘图标与原生菜单

## 许可证

[MIT License](LICENSE)

<div align="center">

如果这个工具帮你少漏签几次，点个 ⭐ 就好。

</div>
