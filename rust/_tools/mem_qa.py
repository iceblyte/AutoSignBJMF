#!/usr/bin/env python3
"""窗口关闭策略 / 唤醒事件的回归验收（v1.2.1 起）。

为什么需要这个脚本
------------------
用户报的「关掉主窗口后内存还占 20 多 MB，走一遍托盘 → 设置 → 完成才降到 3 MB」，
根因是**设置窗口关闭时只是隐藏**：gpui 的 `request_windowing(Headless)` 只要还有
任何窗口（隐藏的也算）就拒绝切换，于是 D3D 设备与工作集一直挂着。

这次把关闭语义改成「关闭即销毁 / 主窗口收托盘时设置页一起收」，并且在主窗口已
销毁时一定切 headless。这些是窗口生命周期行为，单元测试只能覆盖判定表，**真实
释放**必须跑二进制量出来 —— 就是这个脚本存在的理由。

五个场景（都用临时副本 + 假 data/，不会碰真实账号目录）
------------------------------------
  S1 只开主窗口 → 关主窗口：窗口全清、内存回落到常驻水平
  S2 开设置 → 系统关闭设置（Alt+F4 路线）：设置窗被销毁、主窗口保留；
     再关主窗口 → 回落
  S3 设置还开着就关主窗口：设置页一起收、回落
  S4 `--tray` 起步（无窗口）→ 置位唤醒事件：主窗口被叫出来
  S5 点自绘 ✕ 关设置页（用户真正点的按钮）：设置窗销毁、主窗口保留

用法
----
    python rust/_tools/mem_qa.py                    # 默认 dist/AutoSignBJMF-rs.exe
    python rust/_tools/mem_qa.py path/to/AutoSignBJMF.exe

退出码 0 = 全过；1 = 有失败（适合挂 CI 或打包前手动跑）。

口径
----
- 「内存」= 专用工作集（任务管理器那一列，脚本里叫 private WS）；
- 「总 WS」含 exe 映像与系统 DLL 的共享页，比任务管理器大是正常的；
- 「提交」是进程提交量，release 版关窗后约 6 秒落到 ~17 MB；debug 版会高一截，
  所以阈值按宽松的 90 MB 卡「没有卡在 100+ MB」。
"""

import ctypes
import ctypes.wintypes as wt
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time

if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

u = ctypes.windll.user32
k = ctypes.windll.kernel32
psapi = ctypes.windll.psapi

MAIN_TITLE = "班级魔方自动签到"
SETTINGS_TITLE = "设置"
EVENT_NAME = r"Local\AutoSignBJMF_ShowWindow"
WM_CLOSE = 0x0010
WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP = 0x0200, 0x0201, 0x0202

# release 实测：开窗专用 WS ~20 MB → 关窗后 4 MB；总 WS 63 → 10.6；提交 178 → 17
MAX_IDLE_WS = 25.0
MAX_IDLE_COMMIT = 90.0


class PMCEX(ctypes.Structure):
    _fields_ = [
        ("cb", wt.DWORD),
        ("PageFaultCount", wt.DWORD),
        ("PeakWorkingSetSize", ctypes.c_size_t),
        ("WorkingSetSize", ctypes.c_size_t),
        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
        ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
        ("PagefileUsage", ctypes.c_size_t),
        ("PeakPagefileUsage", ctypes.c_size_t),
        ("PrivateUsage", ctypes.c_size_t),
    ]


def memory(pid):
    """(总工作集 MB, 提交 MB)；进程不在了返回 None。"""
    handle = k.OpenProcess(0x0400 | 0x0010, False, pid)
    if not handle:
        return None
    counters = PMCEX()
    counters.cb = ctypes.sizeof(PMCEX)
    ok = psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb)
    k.CloseHandle(handle)
    if not ok:
        return None
    return counters.WorkingSetSize / 2**20, counters.PrivateUsage / 2**20


def private_ws(pid):
    """任务管理器「内存」列（专用工作集）。取不到就返回 None（不影响判定）。"""
    try:
        listing = subprocess.run(
            ["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"],
            capture_output=True, text=True, timeout=15,
        ).stdout.strip()
        name = listing.split('","')[0].strip('"')
        if not name:
            return None
        name = name[:-4] if name.lower().endswith(".exe") else name
        cmd = (
            f"(Get-Counter '\\Process({name})\\Working Set - Private')"
            ".CounterSamples[0].CookedValue"
        )
        out = subprocess.run(
            ["powershell", "-NoProfile", "-Command", cmd],
            capture_output=True, text=True, timeout=20,
        ).stdout.strip()
        return float(out) / 2**20
    except Exception:
        return None


EnumProc = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)


def windows_of(pid):
    found = []

    def visit(hwnd, _lparam):
        owner = wt.DWORD()
        u.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid:
            title = ctypes.create_unicode_buffer(256)
            cls = ctypes.create_unicode_buffer(256)
            u.GetWindowTextW(hwnd, title, 256)
            u.GetClassNameW(hwnd, cls, 256)
            found.append((hwnd, bool(u.IsWindowVisible(hwnd)), cls.value, title.value))
        return True

    u.EnumWindows(EnumProc(visit), 0)
    return found


def app_windows(pid):
    """只算「界面窗口」：gpui 平台自己有一个空标题的隐藏 Zed::PlatformWindow（收消息
    用），托盘线程另有 tray_icon_app —— 它们不是界面，不能算残留。"""
    return [w for w in windows_of(pid) if w[3] != "" and w[2].startswith("Zed::")]


def titled(pid, title):
    return [w for w in windows_of(pid) if w[3] == title]


def wait_title(pid, title, timeout=10.0):
    end = time.time() + timeout
    while time.time() < end:
        hit = titled(pid, title)
        if hit:
            return hit[0][0]
        time.sleep(0.05)
    return None


def wait_gone(pid, title, timeout=8.0):
    end = time.time() + timeout
    while time.time() < end:
        if not titled(pid, title):
            return True
        time.sleep(0.05)
    return False


def wait_all_gone(pid, timeout=10.0):
    end = time.time() + timeout
    while time.time() < end:
        if not app_windows(pid):
            return True
        time.sleep(0.1)
    return False


def close(hwnd):
    u.PostMessageW(hwnd, WM_CLOSE, 0, 0)


def click_close(hwnd):
    """点自绘标题栏的 ✕：按 DIP 换算到物理像素（36px 标题栏 / 46px 按钮宽）。"""
    rect = wt.RECT()
    u.GetClientRect(hwnd, ctypes.byref(rect))
    scale = max(1.0, u.GetDpiForWindow(hwnd) / 96.0)
    x = int(rect.right - 23 * scale)
    y = int(18 * scale)
    point = (y << 16) | (x & 0xFFFF)
    u.PostMessageW(hwnd, WM_MOUSEMOVE, 0, point)
    u.PostMessageW(hwnd, WM_LBUTTONDOWN, 1, point)  # MK_LBUTTON
    u.PostMessageW(hwnd, WM_LBUTTONUP, 0, point)


class Runner:
    def __init__(self, exe):
        self.exe = exe
        self.root = os.path.dirname(os.path.abspath(exe))
        self.results = []

    # ---- 环境准备：便携模式（exe 同级 data/），假账号，绝不碰真实 data.json ----
    def prepare_data(self):
        data = os.path.join(self.root, "data")
        shutil.rmtree(data, ignore_errors=True)
        os.makedirs(os.path.join(data, "logs"))
        with open(os.path.join(data, "data.json"), "w", encoding="utf-8") as handle:
            json.dump(
                {"students": [{
                    "name": "测试账号", "class": "2000001", "lat": "39.908720",
                    "lng": "116.397450", "acc": "30", "cookie": "",
                }]},
                handle, ensure_ascii=False,
            )
        with open(os.path.join(data, "settings.json"), "w", encoding="utf-8") as handle:
            json.dump(
                {"times": ["21:31:00"], "retry_attempts": 6, "retry_delay_minutes": 10,
                 "acc": "30", "theme": "light", "minimize_to_tray": True,
                 "autostart": False, "log_retention_days": 30},
                handle,
            )

    def launch(self, open_settings=False, tray=False):
        env = dict(os.environ)
        # 用户机器上可能已经有一份在跑（同一个单实例锁）：QA 必须能并存
        env["AUTOSIGN_NO_SINGLE"] = "1"
        if open_settings:
            env["AUTOSIGN_OPEN"] = "settings"
        args = [self.exe] + (["--tray"] if tray else [])
        return subprocess.Popen(args, cwd=self.root, env=env)

    def check(self, name, ok, detail=""):
        self.results.append((name, ok))
        print(("PASS  " if ok else "FAIL  ") + name + ("  " + detail if detail else ""))

    def idle_ok(self, pid, tag):
        time.sleep(6)  # GPU 资源异步释放：release 约 2 秒掉 WS、6 秒掉提交
        snapshot = memory(pid)
        if snapshot is None:
            self.check(tag + " 进程还在", False, "进程已退出")
            return
        ws, commit = snapshot
        task_mgr = private_ws(pid)
        task_mgr_text = "-" if task_mgr is None else f"{task_mgr:.1f}"
        self.check(
            tag + " 内存回落到常驻水平",
            ws <= MAX_IDLE_WS and commit <= MAX_IDLE_COMMIT,
            f"内存(专用WS) {task_mgr_text} MB · 总WS {ws:.1f} MB · 提交 {commit:.1f} MB",
        )

    # ---------------- 场景 ----------------
    def scenario_main_only(self):
        self.prepare_data()
        proc = self.launch()
        try:
            main = wait_title(proc.pid, MAIN_TITLE)
            self.check("S1 主窗口出现", main is not None)
            if not main:
                return
            close(main)
            gone = wait_all_gone(proc.pid)
            self.check("S1 关主窗口后窗口全清", gone,
                       str([(w[1], w[3]) for w in app_windows(proc.pid)]))
            self.idle_ok(proc.pid, "S1")
        finally:
            if proc.poll() is None:
                proc.kill()

    def scenario_system_close_settings(self):
        self.prepare_data()
        proc = self.launch(open_settings=True)
        try:
            main = wait_title(proc.pid, MAIN_TITLE)
            settings = wait_title(proc.pid, SETTINGS_TITLE)
            self.check("S2 主窗口 + 设置窗口都出现", bool(main and settings))
            if not (main and settings):
                return
            close(settings)  # 模拟 Alt+F4 / 任务栏关闭（走 should_close 钩子）
            gone = wait_gone(proc.pid, SETTINGS_TITLE, 5)
            self.check("S2 系统关闭设置页后被销毁", gone,
                       str([(w[1], w[3]) for w in windows_of(proc.pid) if w[3]]))
            self.check("S2 主窗口仍在", bool(titled(proc.pid, MAIN_TITLE)))
            self.check("S2 没有留下隐藏窗口",
                       not [w for w in app_windows(proc.pid) if not w[1]])
            close(main)
            gone_all = wait_all_gone(proc.pid)
            self.check("S2 再关主窗口后窗口全清", gone_all)
            self.idle_ok(proc.pid, "S2")
        finally:
            if proc.poll() is None:
                proc.kill()

    def scenario_close_main_with_settings(self):
        self.prepare_data()
        proc = self.launch(open_settings=True)
        try:
            main = wait_title(proc.pid, MAIN_TITLE)
            settings = wait_title(proc.pid, SETTINGS_TITLE)
            self.check("S3 主窗口 + 设置窗口都出现", bool(main and settings))
            if not (main and settings):
                return
            close(main)
            gone = wait_all_gone(proc.pid)
            self.check("S3 关主窗口时设置页一起收", gone,
                       str([(w[1], w[3]) for w in app_windows(proc.pid)]))
            self.idle_ok(proc.pid, "S3")
        finally:
            if proc.poll() is None:
                proc.kill()

    def scenario_wake(self):
        self.prepare_data()
        proc = self.launch(tray=True)
        try:
            time.sleep(2.5)
            before = app_windows(proc.pid)
            self.check("S4 --tray 起步时没有界面窗口", not before,
                       str([(w[1], w[3]) for w in before]))
            tray_mem = memory(proc.pid)
            event = k.OpenEventW(0x0002, False, EVENT_NAME)  # EVENT_MODIFY_STATE
            self.check("S4 唤醒事件存在", bool(event), EVENT_NAME)
            if event:
                k.SetEvent(event)
                k.CloseHandle(event)
            main = wait_title(proc.pid, MAIN_TITLE, 8)
            opened = memory(proc.pid)
            self.check(
                "S4 唤醒后主窗口被叫出来", main is not None,
                f"托盘常驻 {None if tray_mem is None else tuple(round(x, 1) for x in tray_mem)}"
                f" → 开窗 {None if opened is None else tuple(round(x, 1) for x in opened)}",
            )
            if main:
                close(main)
                wait_all_gone(proc.pid)
        finally:
            if proc.poll() is None:
                proc.kill()

    def scenario_click_x(self):
        self.prepare_data()
        proc = self.launch(open_settings=True)
        try:
            main = wait_title(proc.pid, MAIN_TITLE)
            settings = wait_title(proc.pid, SETTINGS_TITLE)
            self.check("S5 主窗口 + 设置窗口都出现", bool(main and settings))
            if not (main and settings):
                return
            click_close(settings)
            gone = wait_gone(proc.pid, SETTINGS_TITLE, 4)
            self.check("S5 点 ✕ 后设置窗被销毁", gone,
                       str([(w[1], w[3]) for w in windows_of(proc.pid) if w[3]]))
            self.check("S5 主窗口仍在", bool(titled(proc.pid, MAIN_TITLE)))
            close(main)
            wait_all_gone(proc.pid)
        finally:
            if proc.poll() is None:
                proc.kill()

    def run(self):
        for scenario in (
            self.scenario_main_only,
            self.scenario_system_close_settings,
            self.scenario_close_main_with_settings,
            self.scenario_wake,
            self.scenario_click_x,
        ):
            scenario()
        failed = [name for name, ok in self.results if not ok]
        print(f"\n{len(self.results) - len(failed)}/{len(self.results)} 通过")
        if failed:
            print("失败项：" + "；".join(failed))
        return 0 if not failed else 1


def main():
    default = os.path.join(
        os.path.dirname(__file__), "..", "..", "dist", "AutoSignBJMF-rs.exe"
    )
    source = sys.argv[1] if len(sys.argv) > 1 else default
    if not os.path.isfile(source):
        print(f"找不到 exe：{source}")
        print("先构建：powershell -File build/build-rust.ps1")
        return 2

    # 复制到临时目录再跑：便携模式（exe 同级 data/）不会碰到真实账号目录，
    # 也不会和用户正在运行的实例抢同一个单实例锁（脚本里还加了 AUTOSIGN_NO_SINGLE）
    work = os.path.join(tempfile.gettempdir(), "bjmf-mem-qa")
    shutil.rmtree(work, ignore_errors=True)
    os.makedirs(work)
    exe = os.path.join(work, os.path.basename(source))
    shutil.copy2(source, exe)
    print(f"被测程序：{source}\n临时目录：{work}\n")
    return Runner(exe).run()


if __name__ == "__main__":
    sys.exit(main())
