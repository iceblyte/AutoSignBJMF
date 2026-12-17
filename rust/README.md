# Rust 侧说明（spike 阶段）

## 为什么需要 fxc.exe

GPUI 的 Windows 后端（`gpui-pre-windows`）在 **release** 构建时会用 `fxc.exe`（Microsoft Direct3D Shader Compiler）
把 `src/shaders.hlsl` 预编译成字节数组，再 `include!` 进二进制：

```rust
// gpui-pre-windows/build.rs
#[cfg(not(debug_assertions))]
compile_shaders();   // 只有 release 才编译 HLSL → 只有 release 才需要 fxc
```

由此推得两条：

1. **debug 构建完全不需要 SDK**：着色器在运行时用 `D3DCompile` 编译（依赖系统自带的 `d3dcompiler_47.dll`）。
   所以 `cargo build`（不加 `--release`）在裸机上就能跑。
2. **release 必须有一个能执行的 `fxc.exe`**，否则 build.rs 会 `panic!("Failed to find fxc.exe")`。

查找顺序（源码里写死）：`GPUI_FXC_PATH` 环境变量 → `PATH` 里的 `fxc.exe` → 注册表里最新的 Windows SDK。

## 不装 SDK 拿到 fxc（本机已验证）

目标：只取一个 169 KB 的 `fxc.exe`，全程落 D 盘，不安装、不需要管理员权限。

```bash
# 1) 下官方 SDK 引导程序（1.4 MB）
curl -sL -o winsdksetup.exe "https://go.microsoft.com/fwlink/?linkid=2196241"

# 2) 只下「桌面 C++ x64」这一组组件到本地目录（约 440 MB，先下载不安装）
#    注意：Git Bash 会把 /layout 当成路径改写，必须关掉路径转换
MSYS_NO_PATHCONV=1 ./winsdksetup.exe /layout "D:\\sdk-layout" \
    /features OptionId.DesktopCPPx64 /quiet /norestart

# 3) fxc.exe 在 "Windows SDK for Windows Store Apps Tools-x86_en-us.msi" 里
#    但 cab 内文件名是哈希（filXXXX），需要读 MSI 的 File / Media 表才能还原
pip install pymsi
python rust/_tools/find_fxc.py "D:\\sdk-layout\\Installers" "D:\\Workplace\\...\\rust\\_tools\\fxc"

# 4) 指给 cargo
export GPUI_FXC_PATH="D:\\Workplace\\...\\rust\\_tools\\fxc\\fxc.exe"
cargo build --release
```

`find_fxc.py` 做三件事：遍历所有 MSI 的 `File` 表找 `fxc.exe` → 用 `Media` 表定位所属 cab 与内部键名 →
用 7z 取出并按 PE 头判断架构，只保留 x64 那份。三个架构的 fxc 分别是 x86(138 KB)/arm64(155 KB)/x64(169 KB)。

**不要提交 `fxc.exe`**：它是微软的 SDK 组件，`/rust/_tools/` 已在 `.gitignore` 里。
CI 上的做法是装 Windows SDK（`choco install windows-sdk-10.0` 或 msbuild 环境），不要让 CI 走这条野路子。

## 当前实测数据（Windows，单进程，release + 全 LTO）

| 指标 | 结果 |
|---|---|
| 进程数 | **1** |
| 开窗（仅主窗口） | 私有工作集 **12.7 MB**（任务管理器「内存」列）/ 总工作集 51.4 MB / 提交 83.9 MB |
| 开窗（主窗口 + 设置页，v1.2.1 实测） | 私有工作集 **19.8 MB** / 总工作集 62.8 MB / 提交 178.5 MB |
| 关窗 → 常驻（v1.2.1，**任何关闭顺序**） | 私有工作集 **3.8–4.3 MB** / 总工作集 10.2–10.6 MB / 提交 **17.0 MB**（+2 s 掉工作集，+6 s 掉提交） |
| 关窗 → 常驻（v1.2.0，只要开过设置页） | 私有工作集 **61 MB** / 提交 **132 MB 不回落** ← 本次修的缺陷 |
| 从托盘再打开 | 按上次的位置/大小重建窗口，提交回到 ~79 MB |
| 开机自启（托盘模式，完全没有窗口） | 提交 **8.6 MB** / 工作集 25 MB —— 不初始化 D3D，第一次点托盘才建窗 |
| 隐藏后 CPU | **0.08 s / 30 s**（约 0.3% 单核；隐藏时不再每秒重绘） |
| 启动到窗口可见 | **486 ms**（3 次中位数；v1.2.1 复测 319–724 ms） |
| release 体积 | **13.9 MB**（v1.2.1，静态 CRT 单文件；`lto=true, codegen-units=1, opt-level=s`） |
| release 构建耗时 | **8 分 22 秒**（全量）；关 LTO 为 3 分 48 秒 / 34.5 MB |
| debug 构建耗时 | 首次全量约 25 秒（增量 5~10 秒） |
| 运行时依赖 | **全部是系统 DLL**（kernel32/d3d11/dwrite/dcomp/icuuc…），无 VC++ 运行库、无 MinGW 动态库，单文件即可分发 |

> 关到托盘 = **销毁窗口**，不是 `ShowWindow(SW_HIDE)`：设备的 80 MB 提交挂在窗口上，
> 藏着不放不如拆掉重开。销毁前记住 `window_bounds()`（含最大化），托盘「打开」时
> 先 `request_windowing(Windowed)` 重新 attach GPU、再用同一份 `WindowOptions` 重建。
> 实体（`AppView`）通过 `boot` 里的一个 thread_local 强引用活着 —— 否则拆窗口时
> 它是唯一强引用，会被回收，表现是「点托盘没反应」。
>
> 开机自启走「托盘模式」：开始菜单启动文件夹里的快捷方式参数是 `--tray`，启动时把平台切到
> `WindowingRequest::Headless`（不 `attach_gpu`），所以一个窗口、一份 D3D 设备都不占；
> 第一次点托盘「打开」时才 `request_windowing(Windowed)` + `open_window`。
> 前提是 `QuitMode::Explicit`，否则没有窗口 gpui 会当成"该退出了"。
> 手动双击（没有 `--tray`）行为不变，直接开窗。
>
> **便携模式与开机自启**：便携只改**数据目录**（exe 同级有 `data/` 就地读写）。
> v1.3.0 起开机自启改为在
> `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\AutoSignBJMF.lnk`
> 创建快捷方式（`IShellLinkW` + `IPersistFile`），**不再写注册表**。首次运行默认开启，
> 之后尊重 `settings.json` 里的选择；关掉开关即删除快捷方式。
>
> 快捷方式是**本机**的、设置是跟着文件夹走的，两边可能对不上（换机器、换盘符、挪目录）。
> 因此启动时 `autostart::sync(settings.autostart)` 按设置对齐一次；界面开关与托盘文案都按
> `autostart::is_active()`（快捷方式是否指向**当前这份** exe）显示。
>
> **内置更新器**（v1.3.0）：`bjmf_core::update` 查询
> `iceblyte/portable-releases` 的 `autosignbjmf-v*` release，比较版本并下载
> `autosignbjmf-v<version>-windows-x64.zip`，用 `SHA256SUMS.txt` 校验后交给
> 临时 PowerShell 脚本覆盖 exe 并重启。启动后自动检查一次，用户确认后
> 才下载；`current_exe` 位于 Scoop 的 `apps\<app>\current` 时禁用内置更新器，
> 改为提示 `scoop update autosignbjmf`。
>
> 口径说明：Windows 上「占多大内存」看两个数——任务管理器的「内存」列是**私有工作集**，
> 资源监视器的「提交」是进程提交量。托盘常驻应用真正影响别人的是前者；提交量主要是
> D3D11 设备 + 字形图集（窗口存在期间不释放）。
>
> 隐藏到托盘时会做两件事（`system/win.rs::enter_background`）：
> `SetProcessWorkingSetSizeEx(-1,-1)` 把工作集页标记为空闲 + `SetProcessInformation`
> 把进程内存优先级降到 `MEMORY_PRIORITY_VERY_LOW`，让系统在内存紧张时优先换出我们。
> 再显示时恢复优先级（`leave_background`），页按需缺页回来，首帧会略慢。
> 另外 `tick` 在隐藏时不再 `notify()`，避免每秒重排一帧（重绘会带着文本排版缓存长）。

对照 Tauri 方案（你们之前的 spike）：开窗 401 MB / 8 进程、关窗残留 188 MB、安装包 3.2 MB。

## 窗口关闭策略（v1.2.1 重做）

`App::request_windowing()` 的源码约束：**只要 `windows` 非空就拒绝切换**
（`cannot switch windowing modes while windows are open`），隐藏窗口也算。老实现里
设置页关闭 = `SW_HIDE`（为了「再开秒开」），于是本次运行只要开过设置页，主窗口收进
托盘后就永远切不到 headless —— 工作集卡在 61 MB、提交卡在 132 MB，用户看到的就是
「关了窗口内存还不降，走一遍托盘 → 设置 → 完成才降到 3 MB」。

现在所有关闭路径都收敛到 `window_policy::decide()` 一张判定表（纯函数，带单测）：

| 关的是 | 条件 | 动作 |
|---|---|---|
| 设置页 | 主窗口还在 | 只销毁自己（主窗口继续用它已经 attach 的 GPU） |
| 设置页 | 主窗口已收进托盘 | 全部销毁 → 切 headless → `enter_background()` |
| 主窗口 | 设置「最小化到托盘」 | 主窗口 + 设置页**一起销毁** → 切 headless |
| 主窗口 | 设置「直接退出」 | 退出进程 |

配套两处：

- **系统关闭也要走同一条路**：`boot::hook_settings_close` 给设置窗口挂了
  `on_window_should_close`，Alt+F4 / 任务栏关闭不再绕过 `close_settings`
  （以前会留下陈旧的 `settings_window` 记录、也不切 headless）。
- **第二次双击 exe 能唤出窗口**：`system/wake.rs` 用命名事件
  `Local\AutoSignBJMF_ShowWindow`。常驻实例开线程 `WaitForSingleObject`，收到就
  往托盘命令通道塞一条 `Open`（托盘模式也能建窗）；第二个实例 `SetEvent` 后静默退出。
  之前按标题 `FindWindow`，主窗口销毁后根本找不到，只会弹一个「请去托盘里找」的提示框。

回归用 `_tools/mem_qa.py`（把 exe 复制到临时目录、用假 data/ 跑 5 个关闭/唤醒场景）：

```bash
python rust/_tools/mem_qa.py                       # 默认 dist/AutoSignBJMF-rs.exe
python rust/_tools/mem_qa.py <path-to-exe>
# 期望：18/18 通过；关窗后 内存(专用WS) 3.8–4.3 MB / 总WS ~10.5 MB / 提交 →17 MB
```

> 早前那次「LTO 跑了 50 分钟没出结果」是残留 `rustc` 进程挂死（CPU 0.45 秒），不是 LTO 本身慢。
> 重跑后 8 分 22 秒完成，这个数字才是可引用的。

## 托盘：已验证可行

`tray-icon 0.26` 在独立线程上创建图标 + 原生菜单，线程里跑一个裸 win32 `GetMessageW` 消息循环，
菜单事件通过 `MenuEvent::receiver()` 交给业务线程消费——不需要 winit，也不需要 GPUI 参与。
实测结果：

- 图标正常显示（32×32 RGBA 自绘：蓝底圆角 + 白色对勾），见 `rust/shots/gpui-tray-icon.png`
- Shell 已登记到 `HKCU\Control Panel\NotifyIconSettings`，可按 exe 路径定位
- **Win11 默认把新托盘图标折叠进「隐藏的图标」**，需要把该项的 `IsPromoted` 设为 1 才常驻；
  产品里应在首次运行时写这个值，或在设置页给「在任务栏常驻显示」的引导

验证程序在 `rust/spike-tray/`（`cargo run` 后看通知区域）。

## 结论

GPUI 单进程就能同时满足「开窗 55 MB」「关窗后不掉到几百兆」「托盘常驻」「10 MB 单文件」四条，
因此**不需要**之前设想的「守护进程 + 按需 UI」双进程方案，也不必再走 Tauri。

代价（需要在正式开发前认下来）：

1. **还原度约 95%，不是 100%**：设计稿里 10.5–11.5px 的辅助文字在 GPUI 上要提到 12–13px，密度会略松。
2. **组件库够用，但有边界**：`gpui-kit` 0.9 自带 75+ 组件，按钮/输入框/下拉/对话框/
   Switch/分页签/滚动容器都已经直接在用（见下方「组件库用法」）。仍然要自己写的：
   状态 pill、时间点胶囊、日志面板、账号行这类业务展示件；另外**自绘标题栏不能换成
   库的 `TitleBar`** —— 它在 Windows 上靠 `Window::start_window_move()` 拖动，而这个
   平台层是空实现（`gpui-pre` 的 default impl），拖不动。
3. **gpui 本体 pre-1.0**，靠 `gpui-kit` 锁定版本，升级要跟着它走。
4. release 构建必须能拿到 `fxc.exe`（见上一节），CI 要装 SDK。

## 组件库用法（gpui-kit 0.9）

界面里凡是「能对上库里组件」的，一律走库，不再手画：

| 场景 | 用的组件 | 备注 |
|---|---|---|
| 按钮 | `component::button::Button` | 变体 Default→secondary / Primary / Ghost / Danger；尺寸 medium/small/xsmall。`widgets::button` 只是一层 30 行的构建器适配（库的 Button 是 `RenderOnce`，不能 `.id()` 后再 `.on_click()`） |
| 文本输入 | `component::input::{Input, InputState}` | 光标/选区/撤销/粘贴/中文输入法都由库负责；`InputEvent::Change` 写回草稿，`set_value` 反向灌值 |
| 下拉 | `component::select::{Select, SelectState}` | 弹出层挂在 Root 上，自动限高/翻转/点外面收起。宽度要套一层定宽盒子（内部是 `size_full()`） |
| 弹窗 | `component::dialog` + `WindowExt::open_dialog` | 三个弹窗（密钥/时间/扫码）都改用它；builder 可能重跑，持久实体要在外面建 |
| 开关 / 分页签 / 图标 / 滚动 | `component::{switch, tab, Icon, scroll}` | 原本就在用 |

自己写的原因要写清楚（避免以后又回去重复造）：
- **窗口标题栏**：库的 `TitleBar` 用 `start_window_move`（Windows 空实现）+ `window_control_area`
  （WM_NCHITTEST 依赖上一帧 hit test，会抖），所以自己跟光标 `SetWindowPos`。
- **设置页骨架**：库的 `SettingItem` 只接受实现了 `AnySettingField` 的控件，
  我们的行里混着按钮组/路径文本，套进去要额外实现 trait，收益不抵成本。
- **状态 pill / 时间胶囊 / 日志面板 / 账号行**：库没有语义对得上的组件。

## 两个 spike 目录

| 目录 | 用途 | 状态 |
|---|---|---|
| `rust/spike-gpui` | GPUI + gpui-kit，按 `design/v2/10-exe.html` 搭的主界面缩影 | **可运行**，是本轮结论的依据 |
| `rust/spike-egui` | egui 0.29 对照实现 | 渲染质量明显不及，内存数据不可信（走的是软件光栅），保留作对照 |
| `rust/spike-tray` | 托盘 + 原生菜单最小验证 | **已验证**，见 `rust/shots/gpui-tray-icon.png` |

`rust/_tools/probe.py` 是截图/量内存的小脚本（`shot` / `mem` / `hide` 三个动作），不参与产品。

## 已知问题

- 自绘标题栏需要 `WindowOptions.titlebar.appears_transparent = true`，否则会出现「系统标题栏 + 自绘标题栏」两条。
- 窗口按钮用 `window_control_area(WindowControlArea::Drag/Min/Max/Close)`，交给系统处理，不要自己写拖拽逻辑。
- 默认工具链已是 `stable-x86_64-pc-windows-msvc`（配 LLVM + xwin，见下文「MSVC 工具链」）。GNU 版仍可用 `cargo +stable-x86_64-pc-windows-gnu` 构建。

---

## 重构进度（Rust 版）

### 已完成

| 模块 | 内容 | 测试 |
|---|---|---|
| `core::model` | `data.json` 读写，字段大小写与未知字段保留 | 5 |
| `core::timepoints` | 时间点解析、下一次触发、中文时长 | 13 |
| `core::settings` | `settings.json` 收敛（1–10 次 / 1–60 分钟）、原子写 | 11 |
| `core::paths` | 便携/用户目录判定、老配置迁移、`AUTOSIGN_DATA_DIR` 覆盖 | 4 |
| `core::site` | 签到主流程（列表探测 → 提交 → 状态判定）+ HTML 解析 | 29 |
| `core::notify` | Server 酱 / Qmsg 酱，汇总文案 | 12 |
| `core::qr` | 扫码登录：取码 → 轮询 → 换 Cookie | 7 |
| `core::runner` | 一轮编排：补班级、写回、汇总通知、退出码 | 5 |
| `core::scheduler` | 到点执行、失败重试、暂停跳过（假时钟单测） | 11 |
| `app::theme` | 原型令牌（明/暗）、系统主题读取、尺寸常量 | 6 |
| `app::state` | 编辑草稿、校验、四态判定、文案格式、日志环形缓冲 | 17 |
| `app::ui` | 主窗口：标题栏 / 侧栏 / 三面板 / 状态栏 / 空态；自定义输入框 | 3 |
| `app::system` | 单实例互斥、开机自启、托盘菜单（含图标位图） | 6 |
| `app::runtime` | 调度线程 + 托盘线程 + 共享快照 | — |
| `cli` | `bjmf-rs --once / --check / --plan` 对拍工具 | — |

合计 **132 个测试**（`cargo test --workspace`）。

### 已完成（第二轮）

- 屏 03「添加账号 · 扫码」：模态 + 后台线程拉码/轮询/换 Cookie，成功后直接写入 `data.json` 并刷新侧栏
- 屏 04/05「设置」：860×560 覆盖层，四项导航（常规 / 通知 / 数据 / 关于），主题三段式可切、关窗行为可切
- 关窗拦截：`on_window_should_close` 里拦下关闭并弹一次性说明，调度不会因为关窗而停
- 运行期图片：`assets::put_image()` 让二维码这类运行时图片也能走 `img()`

### 已完成（第三轮）

- **真正的关窗到托盘**：`system::win` 按进程 id 找 HWND，关窗时 `ShowWindow(SW_HIDE)`，
  进程与调度继续跑；托盘「打开主窗口」走 `ShowWindowAsync + SetForegroundWindow` 恢复（最大化状态保留）。
  回归脚本：`python rust/_tools/close_test.py`（拉起 → 发 WM_CLOSE → 断言隐藏且进程存活）
- 打包：`build/build-rust.ps1 -Release`（额外产出便携 zip、Scoop 兼容 zip 与 `SHA256SUMS.txt`，包内不含任何账号数据）

### 已完成（第十五轮）

**② 窗口显隐改用窗口自己的句柄**

`raw_window_handle::HasWindowHandle` 从 `&Window` 直接取 HWND，不再 `EnumWindows` 枚举：

```rust
fn window_hwnd_of(window: &Window) -> Option<*mut c_void> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as *mut c_void),
        _ => None,
    }
}
```

配套改了 `tick` 与托盘命令处理：两者都从 `spawn` 换成 `spawn_in` + `update_in`，
这样回调里能拿到 `&mut Window`，隐藏/唤回直接操作自己的窗口，不可能认错对象。
`close_hint` 里没有主窗口引用，仍走按标题查找。

**③ 开关换成 gpui-kit 组件**

`gpui_kit::component::switch::Switch`，轨道色用 `.color(Hsla::from(rgb(p.accent)))`
接我们的强调色。替换了设置页「开机自动启动」与主界面两个通知开关 ——
组件自带键盘可达性与过渡动画，之前手写的 div 没有。

### 已完成（第十四轮）

**托盘即时响应**（对齐 ElegantClipboard 的 channel 做法）：

- 原来：托盘菜单把意图写进共享状态，主线程每秒 tick 读一次 —— 点下去最坏要等 1 秒，
  手感上就像没反应
- 现在：托盘线程 `try_send(TrayCommand)` → 界面 `cx.spawn` 里 `receiver.recv().await` →
  立刻 `apply_tray_command` + `cx.notify()`
- `Shared` 里的 `show_requested` / `show_settings` 两个轮询标志一并删掉
- 托盘线程不再碰 `Shared`（只发命令），职责更清楚

实测（`AUTOSIGN_TEST_TRAY=runnow` 往通道塞一条命令）：

```
16:25:35 QA：模拟托盘命令 RunNow（发出=true）
16:25:35 已请求立即签到          ← 同一秒，之前要等下一次 tick
16:25:36 开始执行一轮签到
```

### 已完成（第十三轮）

对照 ElegantClipboard（同为 gpui + gpui-kit）做了一轮代码审查，落地的改动：

- **图标统一用 gpui-kit 内置的 Lucide 图标集**：`IconName::Settings` / `HardDrive` / `Info` /
  `Map` / `TriangleAlert` / `User`，删掉自己维护的 7 个 `assets/icons/*.svg`。
  好处是线条粗细、视觉重心自动一致，不用为每个图标调 viewBox
- **资源加载补上回退**：`Assets` 原来只认自己的清单，用 `IconName::Settings` 时路径找不到，
  画出来是空白（`Info` 恰好我们自己也有同名文件所以看着正常）。现在自己的没有就交给
  `gpui_kit::assets::AllAssets`
- **Esc 逐层关闭**：下拉浮层 → 弹窗覆盖层 → 都没有就收到托盘（对齐它的 `dismiss_or_hide`）

审查中还确认了几处**它的做法更好、但本轮不改**的地方（改动面大，留作后续）：

| 它的做法 | 我们现在 | 差异 |
|---|---|---|
| 托盘命令走 `async_channel`，在 `spawn_in(window)` 里立刻 `handle.update(...)` 更新 UI | 写共享状态，靠 1 秒的 tick 轮询 | 我们的托盘点击最多有 1 秒延迟 |
| `native_window::set_window_visible(window, false)` 从 `&mut Window` 直接拿 HWND | 枚举顶层窗口 + 缓存句柄 | 它的更直接，不会认错窗口 |
| 设置页用 `gpui_kit::component` 的 `Switch` / `Checkbox` / `TabBar` | 全部手写 div | 组件带键盘可达性与动画 |

### 已完成（第十二轮）

- **标题栏三个按钮卡顿**：原来用 `window_control_area`，那是把命中判定交给系统的
  `WM_NCHITTEST` —— 鼠标在标题栏移动时系统不停询问「这点是什么区域」，叠上 hover 重绘
  就明显卡（设置窗口用系统标题栏，所以没事）。改成普通点击 + `minimize_window` /
  `zoom_window` / 显式关闭信号；拖动改用 `start_window_move`
- **「已最小化到托盘」提示跟着主窗口消失**：它是主窗口里的覆盖层，而触发时主窗口刚被
  `SW_HIDE`，等于用户永远看不到。改成独立的小浮窗（`WindowKind::PopUp`、贴工作区右下角、
  不抢焦点、无边框），`close_hint.rs`
- **关闭通知渠道后还留着一个「假输入框」**：关闭态不再画输入框，改成一行
  「微信通知已关闭，不发送」+「编辑」按钮，点编辑才打开渠道并聚焦输入框
- **单实例测试与真实实例抢锁**：测试直接用生产互斥体名字，本机开着程序时必然失败。
  改成 `acquire_named`，测试用带进程 id 的独立名字

### 已完成（第十一轮）

用户实测反馈的最后一批问题，其中两个是回归：

- **主窗口关不掉（回归）**：上一版为了「隐藏后还能唤回」去掉了 `IsWindowVisible` 过滤，
  结果枚举到不该拿的窗口，`SW_HIDE` 作用错对象 —— 关窗自然没反应。
  改成**缓存主窗口句柄**：第一次枚举到就记住，之后 Hide/Show 都走缓存，
  只在句柄失效（`IsWindow` 为假）时才重新枚举
- **设置改成独立窗口**：不再是主窗口上的覆盖层。独立窗口有系统标题栏，
  可以拖动、最小化、最大化；`open_window` 会立刻渲染，所以开窗放在
  `AsyncApp::update` 里做（在事件回调内直接开会 panic：already being updated）
- **QQ 通知从未发送过**：`runner` 里只调了 `send_summary`（微信），QQ 渠道根本没接。
  现在按 `QmsgKEY` + 开关状态单独发一条
- **通知开关**：关闭时不再发送（发送前过滤 `wx_enabled` / `qq_enabled`），
  输入框跟着显示/隐藏，Key 始终保留
- **输入框支持粘贴**：`Ctrl+V` 读 Win32 剪贴板（`CF_UNICODETEXT`），`Ctrl+A` 清空
- **侧栏按钮**：「＋ 扫码」改为「＋ 添加账号」（入口仍是扫码，因为凭证只能扫码拿）
- **下拉列表选中态溢出**：容器加 `overflow_hidden`，高亮不再盖住圆角
- **图标改用 `currentColor`**：原来 SVG 里写死 `#868d97`，选中态（蓝底）上灰图标几乎看不清

### 已完成（第十轮）

人工测试反馈的第二批问题，其中三个是真实缺陷：

- **「立即签到」只写日志不执行**：调度线程的等待回调里 `run_now.swap(false)` 把标志取走了却
  什么也没做。现在等待期间真的调 `execute_round` 跑一轮；`Runner` 与 `hooks.run` 共用同一份实现
- **最小化到托盘后窗口找不回来**：`main_window()` 枚举时过滤了 `IsWindowVisible`，
  而 `SW_HIDE` 之后窗口本就不可见 —— 句柄永远找不到，于是托盘双击/菜单都打不开窗口。
  去掉可见性过滤，改用「有 owner 的附属窗口 + 面积过小」排除干扰窗口
- **通知开关一直显示输入框且不能输入**：输入框的 `readonly` 跟着账号登录态走，
  凭证失效时连通知 Key 也一起禁用了。通知与签到凭证无关，改为始终可编辑；
  开关关闭时只隐藏输入框、Key 留在 `data.json`
- **暂停改为按账号**：右上角按钮只暂停/恢复当前选中的账号（pill 同步显示「已暂停」），
  侧栏底部新增「全部账号」一键暂停/恢复。`Runner` 支持 `with_skip`，跳过指定下标的账号
- **下拉列表改为浮层**：列表不再在面板里撑开（会挤压日志区、撑高弹窗），
  而是画在根层、按点击坐标绝对定位，底下垫一层透明遮罩点别处收起；
  表格状排布改为两列竖直列表
- **托盘菜单**：`Settings` 现在会真的切到设置页（之前只把窗口提上来）
- **标题栏 logo**：512px 直接缩到 16px 会糊成一团，新增 `make_logo_small.py`
  离线生成 64×64 预缩放版本（alpha 加权面积平均），显示 20px，形状可辨
- **删除手动添加账号**：既然凭证只能靠扫码，建出来的空账号反而添乱，入口一并移除

### 已完成（第九轮）

按人工测试反馈修的一批问题：

- **托盘右键菜单点了没反应**：`tray-icon` 默认把菜单绑在**左键**（`menu_on_left_click = true`），
  右键自然什么都不弹。改成右键出菜单、左键单击/双击直接开窗口
- **时间与重试改成下拉列表**：不再用方格。小时 24 项分两列、分钟（5 分钟一档）12 项分两列、
  重试次数 1–10 与间隔常用值同样分列 —— 打开就能看到当前值，不依赖滚动
  （试过「限高 + 滚动 + 打开时滚到当前项」，gpui 的 `ScrollHandle` 要等布局完成才认目标项，时机不稳）
- **支持手动添加账号**：侧栏「手动」→ 填姓名与班级 → 建条目并落盘。
  扫码仍是获取凭证的唯一途径，所以新账号会直接标成「需重新登录」并提示去扫码
- **通知开关控制输入框显隐**：关闭时输入框整个不渲染（换成一行「已关闭」说明），
  **Key 保留在 data.json 里不删**。开关状态存在 `WXNoticeOn` / `QmsgNoticeOn`，
  旧配置没有这两个字段时按「Key 是否为空」推断，行为与以前一致
- **单实例项去掉灰色开关**：本来就不允许关闭，改成一个不可交互的「始终生效」文字
- **界面按参考设计收紧**：设置页左侧导航选中态改为强调色实底白字、底部补版本信息、
  开关白点内加 ✓ / × 符号

### 已完成（第八轮）

一批体验问题的集中修复：

- **中文乱码**
  - 任务管理器里进程名乱码：`app.rc` 是 UTF-8，但 `windres` / `rc.exe` 默认按系统 ANSI（中文机器是 GBK）解析，
    加 `#pragma code_page(65001)` 后 `FileDescription` 才是正常中文
  - 复制日志乱码：原来走 `powershell "$input | Set-Clipboard"`，PowerShell 按控制台代码页解码 UTF-8 字节；
    改成 Win32 `OpenClipboard + SetClipboardData(CF_UNICODETEXT)` 直写 Unicode，无子进程也无编码问题
- **图标偏小**：ico 生成时留白从 22% 收到 6%，并补齐 16/20/24/32/40/48/64/128/256 九个尺寸
  （`_tools/make_app_icon.py`）；托盘位图同样收到 4%
- **通知开关能点了**：开关状态 = Key 是否非空，所以点它等于「已配置 → 清空 Key 关掉渠道；未配置 → 聚焦输入框」
- **暂停按钮跟状态走**：暂停中显示「恢复」，恢复后显示「暂停」
- **重试次数 / 间隔改下拉**：点开是一行 chip（次数 1–10；间隔给 1/2/3/5/10/15/20/30/45/60 常用值）
- **执行时间改成点选**：快捷时间（07:30 / 12:00 / 21:30）+「当前时间」，时/分各一个下拉，
  分钟粒度 **5 分钟**；已存在的时间会拦截并把「添加」置灰
- **日志可滚动 + 持久化**：面板改成 `overflow_y_scroll` 并自动跟到最新；
  每行同时写进 `<数据目录>/logs/app-YYYY-MM-DD.log`，启动时读回当天最近 200 行；「清空」会一并清文件
- **设置里删掉「通知」页**：那页只是把主界面已有的信息又列一遍，没有可操作项

### 已完成（第七轮）

- **导入 / 导出不再卡死**：`rfd::FileDialog` 是同步模态，它会在**调用线程**上开自己的消息循环，
  而这个线程就是 GPUI 的渲染线程 —— 对话框一开，gpui 的窗口过程重入到已借用的 App 状态，整个进程无响应
  （任务管理器都结束不掉）。改用 `rfd::AsyncFileDialog`（rfd 内部另起线程跑对话框）。
  回归脚本：`python rust/_tools/dialog_test.py`（`AUTOSIGN_TEST_DIALOG=import` 自动弹框，
  用 `IsHungAppWindow` 断言主窗口未卡死）
- **托盘图标换成 logo**：`rust/_tools/make_tray_icon.py` 从 `design/v2/assets/logo.png` 生成
  32×32 RGBA（alpha 预乘缩放 + 6% 留白），以 `include_bytes!` 嵌进二进制，不再是代码画的对勾方块
- **执行时间改为点选**：新增 `ui/time_picker.rs`，点「＋ 添加」弹面板，小时 6×4、分钟 10×6 网格点选，
  已存在的时间会被拦下并置灰「添加」；默认值取列表最后一个时间 +1 小时。原来的手输行已移除

### 已完成（第六轮）

- **双击不再弹控制台**：`main.rs` 加 `#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]`，
  release 产物的 PE 子系统从 `3 (CUI)` 变成 `2 (GUI)`；debug / test 仍保留控制台，方便看 panic 与测试输出
- **单实例冲突不再「静默消失」**：GUI 子系统下 `eprintln` 看不见，改成
  ① 按窗口标题 `FindWindowW` 找到已运行的窗口并 `SW_SHOW + SetForegroundWindow` 提到前台（隐藏到托盘的窗口也能找出来）；
  ② 万一找不到，弹系统 `MessageBoxW` 说明「程序已在运行，可能在托盘里」

### 已完成（第五轮）

- **导入 / 导出配置**：`ui/transfer.rs` 负责打包与解析（9 个单测），文件对话框用 `rfd`。
  导出格式带 `version`/`exportedAt`；导入兼容**裸 `data.json`**，方便从 Python 版直接迁移
- **托盘文案实时刷新**：每 2 秒重读一次开机自启与暂停状态，改设置后菜单文字立刻跟上
- **外部命令不再弹黑窗**：统一走 `hidden_command()`（`CREATE_NO_WINDOW`）
- 不可用的按钮全部置灰（单实例开关标注「始终开启」），不再出现「看着能点其实没反应」

### MSVC 工具链：已落地，且没有安装 Visual Studio

用 LLVM 的工具链 + 官方 VS/SDK 的 CRT 与库拼出一套 MSVC 环境，全部落在 D 盘，不需要管理员、不写 C 盘：

| 组成 | 来源 | 位置 |
|---|---|---|
| `clang-cl` / `llvm-ml` / `llvm-lib` | `scoop install llvm`（23.1.5） | `D:\Apps\Scoop\User\apps\llvm\current\bin` |
| `lld-link`（MSVC 兼容链接器） | 同上 | 同上 |
| MSVC CRT（`msvcrt.lib` / `libcmt.lib` / 头文件） | VS 2022 17.14 的包，由 `cargo-xwin` 解出 | `D:\Tools\xwin-cache\xwin\crt` |
| Windows SDK 10.0.26100（`kernel32.lib` / `um` / `ucrt`） | 同上 | `D:\Tools\xwin-cache\xwin\sdk` |

复现步骤：

```bash
scoop install llvm                        # 装完重开终端，让 PATH 生效
rustup toolchain install stable-x86_64-pc-windows-msvc
rustup default stable-x86_64-pc-windows-msvc
cargo install cargo-xwin --locked
export XWIN_CACHE_DIR='D:\Tools\xwin-cache'
cargo xwin cache xwin                     # 拉 CRT + SDK，约 2.4 GB
```

然后 `rust\.cargo\config.toml` 把 MSVC 目标指向 `lld-link`，并用 `INCLUDE` / `LIB` 指到上面两处（已写好，换机器只改路径）。
需要编译 C 的 crate 通过 `CC_x86_64_pc_windows_msvc=clang-cl`、`AR_...=llvm-lib` 走 clang-cl；`ring` 的汇编由 `llvm-ml` 汇编。

**实测（MSVC 目标，本机）：**

| 指标 | MSVC 版 | GNU 版（上一轮） |
|---|---|---|
| release 体积 | **13.8 MB**（v1.1.0，静态 CRT 单文件） | 10.7 MB |
| 开窗内存 | **70.9 MB** WS / 100.4 MB Private | 59.4 MB WS / 89.4 MB Private |
| debug 全量构建 | 6 分 28 秒 | 约 25 秒（增量） |
| release 构建（LTO） | 8 分 27 秒 | 11 分 16 秒 |
| 测试 | 143 全绿 | 143 全绿 |
| 运行库依赖 | `VCRUNTIME140.dll` + UCRT（Win10+ 自带 UCRT） | 无（静态链接 mingw） |

`VCRUNTIME140.dll` 是 VC++ 2015–2022 运行库，绝大多数机器上已有；要彻底零依赖就用静态 CRT（`dist/AutoSignBJMF-rs.exe` 就是这一版）：

```bash
RUSTFLAGS="-C target-feature=+crt-static" cargo build --release -p bjmf-app --target x86_64-pc-windows-msvc
```

静态 CRT 版实测 **10.56 MB**，导入表只剩 28 个系统 DLL，与 GNU 版一样可直接单文件分发（构建时会有 `libvcruntime.lib` 的 LNK4099 警告，是缺 pdb，不影响产物）。

回退到 GNU：`cargo +stable-x86_64-pc-windows-gnu build -p bjmf-app`（`config.toml` 只有 msvc 段，不影响 gnu）。

### 已完成（第四轮）

- **exe 图标与版本信息**：`app/app.rc` + `build.rs` 用 `embed-resource` 编入（GNU 走 windres，MSVC 走 rc.exe）。
  ico 由 `design/v2/assets/logo.png` 生成，7 档尺寸，四周留白 22%（32px 下轨道不会被裁）
- **托盘双击打开主窗口**：`TrayIconEvent::DoubleClick` → 置 `show_requested` → 下一帧 `ShowWindow`

### v1.3.0：开机自启与内置更新

- 开机自启改为开始菜单启动文件夹快捷方式（COM `IShellLinkW`），首次运行默认开启
- 新增 GitHub Releases 检查、SHA-256 校验、辅助脚本覆盖重启
- Scoop 安装自动禁用内置更新器，并提示 `scoop update autosignbjmf`

### v1.3.1：修复设置页弹窗崩溃

- 设置窗口补包 `gpui_kit::base::Root`，修复点击「Scoop 更新说明」等弹窗时
  panic「component window state is missing」导致进程退出
- 更新包下载超时放宽到 10 分钟，慢网络不再误报失败

### v1.3.2：修复 Scoop 自启读错数据目录

- Scoop 布局下即使安装目录里的 `data` junction 缺失，也固定使用
  `<scoop>\persist\<app>\data`，不再回退到 `%USERPROFILE%\AutoSignBJMF`
- 自启快捷方式指向 `current` junction，`scoop update` 后不会失效
- 非 Scoop 副本（开发版 / 便携版）不再抢走 Scoop 安装的启动项
- `is_scoop_install` 支持自定义 Scoop 根目录下的版本目录

### v1.3.3：清理旧版注册表启动项

- 启动时自动删除 1.3.0 之前留下的 `HKCU\...\Run\AutoSignBJMF`，
  避免登录时被旧副本抢先启动、把数据写进 `%USERPROFILE%\AutoSignBJMF`

### 本地运行

```bash
cd rust
cargo run -p bjmf-app                       # 用默认数据目录（%USERPROFILE%\AutoSignBJMF）
AUTOSIGN_DATA_DIR=app/demo cargo run -p bjmf-app   # 用演示数据（3 个账号）
AUTOSIGN_NO_TRAY=1 cargo run -p bjmf-app    # 不起托盘（截图/排查用）
cargo test --workspace                      # 全部测试
```

QA 用的环境变量（只影响开发，不影响正常使用）：

| 变量 | 作用 |
|---|---|
| `AUTOSIGN_OPEN=settings\|data\|qr\|time\|add` | 启动后直接打开对应覆盖层，方便截图 |
| `AUTOSIGN_TEST_DIALOG=import\|export` | 启动 2 秒后自动弹文件对话框，配合 `dialog_test.py` 验证不卡死 |
| `AUTOSIGN_TEST_COPY=1` | 启动 2 秒后自动复制日志，配合 `clip_read.py` 验证中文不乱码 |
| `AUTOSIGN_PICKER=hour\|minute\|attempts\|delay` | 直接把对应下拉展开，方便截图 |
| `AUTOSIGN_NO_TRAY=1` | 不创建托盘图标 |

辅助脚本（都不参与产品）：

| 脚本 | 用途 |
|---|---|
| `_tools/mem_qa.py [exe]` | **关窗内存 / 唤醒事件回归**：5 个场景（含 Alt+F4、点 ✕、`--tray` 唤醒）<br>用临时副本 + 假 data/，不会碰真实账号目录 |
| `_tools/shot.py <标题> <out.png>` | 不用 Pillow 的窗口截图（ctypes + 自写 PNG） |
| `_tools/tray_zoom.py x y w h scale out.png` | 放大屏幕某块，用来核托盘图标 |
| `_tools/dialog_test.py` | 断言文件对话框打开时主窗口仍响应 |
| `_tools/make_tray_icon.py` | 从 logo 生成 `app/assets/tray-32.rgba` |
| `_tools/make_app_icon.py` | 从 logo 生成 `app/assets/app.ico`（9 个尺寸） |
| `_tools/clip_read.py` | 读回剪贴板文本，验证复制的中文 |
