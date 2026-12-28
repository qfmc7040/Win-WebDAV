#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""切页闪动回归探针：启动真实 WinWebDAV（隔离临时 APPDATA），对四页导航的全部 12 条有向切页：

1. WinEvent 钩子确认主窗口本身从未被隐藏或重新显示（旧实现每次切页 SW_HIDE + SW_SHOW 顶层窗口）。
2. 独立采样线程用屏幕 BitBlt 高频抓取切页瞬间的真实可见帧：每个过渡帧必须仍接近旧页（仅允许按钮按下态/
   光标闪烁级别的小变化）或已经是完整新页；出现空白页、半成品页等既不同于旧页也不同于新页的中间帧即失败。
3. 同一目标页分别从另外三页进入后的最终屏幕画面必须彼此一致，以检测旧页文字/边框残留或新页漏画；
   各页最终画面的纯白像素面积还须与修复前原版一致（Home/Mount/Settings 应保留白色卡片底，About 保持灰底）。
4. 只读检查目标页控件可见、旧页控件全部隐藏、标题与导航高亮。

不访问网络、真实凭据、真实 APPDATA、注册表自启或任何映射。输出 PASS/FAIL JSON 与每帧统计。"""
import ctypes, hashlib, json, os, pathlib, shutil, struct, subprocess, sys, tempfile, threading, time, zlib
from ctypes import wintypes as W
ROOT = pathlib.Path(__file__).resolve().parents[2]
EXE = ROOT / 'target' / 'release' / 'WinWebDAV.exe'
if '--exe' in sys.argv:
    EXE = pathlib.Path(sys.argv[sys.argv.index('--exe') + 1]).resolve()
OUT = ROOT / 'target' / 'page-switch-evidence'
if '--out' in sys.argv:
    OUT = pathlib.Path(sys.argv[sys.argv.index('--out') + 1]).resolve()
u = ctypes.WinDLL('user32', use_last_error=True)
g = ctypes.WinDLL('gdi32', use_last_error=True)

u.SendMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]; u.SendMessageW.restype = ctypes.c_ssize_t
u.GetDlgItem.argtypes = [W.HWND, ctypes.c_int]; u.GetDlgItem.restype = W.HWND
u.GetWindowRect.argtypes = [W.HWND, ctypes.POINTER(W.RECT)]; u.GetWindowRect.restype = W.BOOL
u.IsWindowVisible.argtypes = [W.HWND]; u.IsWindowVisible.restype = W.BOOL
u.ShowWindow.argtypes = [W.HWND, ctypes.c_int]; u.ShowWindow.restype = W.BOOL
u.SetForegroundWindow.argtypes = [W.HWND]; u.SetForegroundWindow.restype = W.BOOL
u.BringWindowToTop.argtypes = [W.HWND]; u.BringWindowToTop.restype = W.BOOL
u.SetWindowPos.argtypes = [W.HWND, W.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, W.UINT]; u.SetWindowPos.restype = W.BOOL
u.GetWindowTextW.argtypes = [W.HWND, W.LPWSTR, ctypes.c_int]
u.GetWindowThreadProcessId.argtypes = [W.HWND, ctypes.POINTER(W.DWORD)]; u.GetWindowThreadProcessId.restype = W.DWORD
u.GetDC.argtypes = [W.HWND]; u.GetDC.restype = W.HDC
u.ReleaseDC.argtypes = [W.HWND, W.HDC]; u.ReleaseDC.restype = ctypes.c_int
u.PeekMessageW.argtypes = [ctypes.POINTER(W.MSG), W.HWND, W.UINT, W.UINT, W.UINT]; u.PeekMessageW.restype = W.BOOL
g.CreateCompatibleDC.argtypes = [W.HDC]; g.CreateCompatibleDC.restype = W.HDC
g.CreateCompatibleBitmap.argtypes = [W.HDC, ctypes.c_int, ctypes.c_int]; g.CreateCompatibleBitmap.restype = W.HBITMAP
g.SelectObject.argtypes = [W.HDC, W.HGDIOBJ]; g.SelectObject.restype = W.HGDIOBJ
g.GetDIBits.argtypes = [W.HDC, W.HBITMAP, W.UINT, W.UINT, ctypes.c_void_p, ctypes.c_void_p, W.UINT]; g.GetDIBits.restype = ctypes.c_int
g.DeleteObject.argtypes = [W.HGDIOBJ]; g.DeleteObject.restype = W.BOOL
g.DeleteDC.argtypes = [W.HDC]; g.DeleteDC.restype = W.BOOL
g.BitBlt.argtypes = [W.HDC, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, W.HDC, ctypes.c_int, ctypes.c_int, W.DWORD]; g.BitBlt.restype = W.BOOL

# 判定阈值（以窗口 1016x799 的屏幕像素计；整页切换的像素差约 10 万级）
OLD_LIKE_MAX = 8000      # 旧页 + 按钮按下态/光标闪烁/圆角处桌面噪声
NEW_LIKE_MAX = 2000      # 完整新页 + 同类微小噪声
SAME_PAGE_MAX = 3000     # 同一目标页不同来路的最终画面差异上限
CHANNEL_DELTA = 12       # 单像素任一 RGB 通道差超过此值才算变化，过滤 DWM 抗锯齿/桌面噪声
# 原版（git HEAD）稳定屏幕画面中四页的纯白像素数：Home/Mount/Settings 的透明分组框内部应露出白色卡片底，
# About 无分组框只有灰底。修复切页时不得为了擦除残影把这些原有浅色区域整块变成父窗口灰色。
EXPECTED_PURE_WHITE = {'Home': 225975, 'Mount': 273631, 'Settings': 192642, 'About': 1961}
PURE_WHITE_TOLERANCE = 2000

checks = 0
failures = []
def check(ok, msg):
    global checks
    checks += 1
    if not ok:
        failures.append(msg)
        print('FAIL', msg)

def text(h):
    b = ctypes.create_unicode_buffer(4096)
    u.SendMessageW(h, 0x000D, 4095, ctypes.addressof(b))
    return b.value

def get(main, i):
    return u.GetDlgItem(main, i)

def vis(main, i):
    h = get(main, i)
    return bool(h and u.IsWindowVisible(h))

def raise_own(h):
    # 只操作本探针启动的隔离窗口，确保屏幕采样看到的是该窗口而非其他应用遮挡。
    u.SetWindowPos(h, ctypes.c_void_p(-1), 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010 | 0x0040)
    u.BringWindowToTop(h)
    u.SetForegroundWindow(h)

def pump_messages():
    msg = W.MSG()
    while u.PeekMessageW(ctypes.byref(msg), None, 0, 0, 1):
        pass

# ---------- WinEvent：记录本进程主窗口本身的 SHOW / HIDE ----------
EVENT_OBJECT_SHOW = 0x8002
EVENT_OBJECT_HIDE = 0x8003
EVENT_NAME = {EVENT_OBJECT_SHOW: 'SHOW', EVENT_OBJECT_HIDE: 'HIDE'}
win_events = []
EVENTPROC = ctypes.WINFUNCTYPE(None, W.HANDLE, W.DWORD, W.HWND, W.LONG, W.LONG, W.DWORD, W.DWORD)
@EVENTPROC
def _event_proc(hook, event, hwnd, id_object, id_child, thread_id, event_time):
    win_events.append((event, hwnd))
u.SetWinEventHook.argtypes = [W.DWORD, W.DWORD, ctypes.c_void_p, EVENTPROC, W.DWORD, W.DWORD, W.DWORD]
u.SetWinEventHook.restype = W.HANDLE
u.UnhookWinEvent.argtypes = [W.HANDLE]; u.UnhookWinEvent.restype = W.BOOL

# ---------- 屏幕帧采样 ----------
class BIH(ctypes.Structure):
    _fields_ = [('biSize', W.DWORD), ('biWidth', W.LONG), ('biHeight', W.LONG), ('biPlanes', W.WORD), ('biBitCount', W.WORD),
                ('biCompression', W.DWORD), ('biSizeImage', W.DWORD), ('biXPelsPerMeter', W.LONG), ('biYPelsPerMeter', W.LONG),
                ('biClrUsed', W.DWORD), ('biClrImportant', W.DWORD)]

class ScreenSampler:
    """持续抓取窗口矩形所在的屏幕像素，只在整帧哈希变化时保留一帧（时间戳为 perf_counter 秒）。"""
    def __init__(self, hwnd):
        r = W.RECT(); u.GetWindowRect(hwnd, ctypes.byref(r))
        self.x, self.y, self.w, self.h = r.left, r.top, r.right - r.left, r.bottom - r.top
        self.sdc = u.GetDC(None)
        self.mdc = g.CreateCompatibleDC(self.sdc)
        self.bmp = g.CreateCompatibleBitmap(self.sdc, self.w, self.h)
        self.old = g.SelectObject(self.mdc, self.bmp)
        self.bi = BIH(); self.bi.biSize = ctypes.sizeof(BIH); self.bi.biWidth = self.w; self.bi.biHeight = -self.h
        self.bi.biPlanes = 1; self.bi.biBitCount = 32; self.bi.biCompression = 0
        self.buf = ctypes.create_string_buffer(self.w * self.h * 4)
        self.frames = []          # [(t, raw_bgra)]
        self.grabs = 0
        self._stop = threading.Event()
        self._thread = threading.Thread(target=self._run, name='screen-sampler', daemon=True)
    def _grab(self):
        g.BitBlt(self.mdc, 0, 0, self.w, self.h, self.sdc, self.x, self.y, 0x00CC0020 | 0x40000000)
        g.GetDIBits(self.mdc, self.bmp, 0, self.h, self.buf, ctypes.byref(self.bi), 0)
        return self.buf.raw
    def _run(self):
        last = None
        while not self._stop.is_set():
            raw = self._grab(); t = time.perf_counter()
            hsh = hashlib.blake2b(raw, digest_size=8).digest()
            self.grabs += 1
            if hsh != last:
                self.frames.append((t, raw)); last = hsh
    def start(self):
        self._thread.start()
    def stop(self):
        self._stop.set(); self._thread.join(timeout=5)
        g.SelectObject(self.mdc, self.old); g.DeleteObject(self.bmp); g.DeleteDC(self.mdc); u.ReleaseDC(None, self.sdc)

def diff_pixels(a, b, w, h):
    """返回 (变化像素数, 变化包围盒, 最大通道差)。"""
    if a == b:
        return 0, None, 0
    changed = 0; maxd = 0; bb = [w, h, -1, -1]
    for i in range(0, w * h * 4, 4):
        d0 = abs(a[i] - b[i]); d1 = abs(a[i + 1] - b[i + 1]); d2 = abs(a[i + 2] - b[i + 2])
        d = d0 if d0 >= d1 else d1
        if d2 > d: d = d2
        if d > CHANNEL_DELTA:
            changed += 1
            if d > maxd: maxd = d
            p = i >> 2; px = p % w; py = p // w
            if px < bb[0]: bb[0] = px
            if py < bb[1]: bb[1] = py
            if px > bb[2]: bb[2] = px
            if py > bb[3]: bb[3] = py
    return changed, (bb if changed else None), maxd

def count_pure_white(raw, w, h):
    total = 0
    for i in range(0, w * h * 4, 4):
        if raw[i] == 255 and raw[i + 1] == 255 and raw[i + 2] == 255:
            total += 1
    return total

def save_png(raw, w, h, path):
    rows = []
    for y in range(h):
        row = raw[y * w * 4:(y + 1) * w * 4]
        rgb = bytearray(w * 3)
        rgb[0::3] = row[2::4]; rgb[1::3] = row[1::4]; rgb[2::3] = row[0::4]
        rows.append(b'\x00' + bytes(rgb))
    def chunk(t, d):
        return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
    png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(b''.join(rows), 6)) + chunk(b'IEND', b'')
    path.write_bytes(png)

def find_window(pid):
    found = []
    @ctypes.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    def cb(h, l):
        p = W.DWORD(); u.GetWindowThreadProcessId(h, ctypes.byref(p))
        if p.value == pid and u.IsWindowVisible(h): found.append(h)
        return True
    u.EnumWindows(cb, 0)
    return found[0] if found else None

NAV = {'Home': 1201, 'Mount': 1202, 'Settings': 1203, 'About': 1204}
PAGE_TITLE = 1210
TITLES = {'Home': '首页', 'Mount': '挂载', 'Settings': '设置', 'About': '关于'}
# 每页专属控件（不含始终可见的品牌、导航、页标题/副标题、状态标签 1115 与状态区 1016）。
PAGE_CONTROLS = {
    'Home': [1005, 1006, 1007, 1008, 1009, 1010, 1011, 1012, 1013, 1014, 1015, 1103, 1105, 1106, 1107, 1108, 1109, 1110, 1111, 1112, 1113, 1114],
    'Mount': [1001, 1002, 1003, 1004, 1102, 1104, 1212],
    'Settings': [1017, 1018, 1116, 1213, 1214, 1215, 1216, 1217, 1224],
    'About': [1117, 1118, 1119, 1120, 1220, 1221, 1222, 1223],
}
PLAN = [('Home', 'Mount'), ('Mount', 'Settings'), ('Settings', 'About'), ('About', 'Home'),
        ('Home', 'Settings'), ('Settings', 'Mount'), ('Mount', 'About'), ('About', 'Settings'),
        ('Settings', 'Home'), ('Home', 'About'), ('About', 'Mount'), ('Mount', 'Home')]

OUT.mkdir(parents=True, exist_ok=True)
for old_png in OUT.glob('*.png'):
    old_png.unlink()
root = pathlib.Path(tempfile.mkdtemp(prefix='wwd-page-switch-probe-'))
appdata = root / 'appdata'; appdata.mkdir()
env = os.environ.copy(); env['APPDATA'] = str(appdata)
proc = subprocess.Popen([str(EXE)], env=env)
sampler = None
hook = None
try:
    hwnd = None
    for _ in range(100):
        hwnd = find_window(proc.pid)
        if hwnd: break
        time.sleep(0.1)
    if not hwnd:
        print('FAIL no main window'); sys.exit(2)
    time.sleep(1.2)
    check(TITLES['Home'] in text(get(hwnd, PAGE_TITLE)), 'initial page is Home')
    hook = u.SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE, None, _event_proc, proc.pid, 0, 0)
    check(bool(hook), 'WinEvent hook installed')
    pump_messages(); win_events.clear()
    # 钩子自检：对整个探针窗口外部隐藏/显示一次，确认 HIDE/SHOW 都能被观察到；随后清空，不计入切换断言。
    u.ShowWindow(hwnd, 0); time.sleep(0.15); u.ShowWindow(hwnd, 8); time.sleep(0.45); pump_messages()
    baseline_names = [EVENT_NAME.get(e[0], str(e[0])) for e in win_events if e[1] == hwnd]
    check('HIDE' in baseline_names and 'SHOW' in baseline_names, f'WinEvent hook self-test expected main HIDE+SHOW, got {baseline_names}')
    win_events.clear(); pump_messages()
    for _ in range(30):
        raise_own(hwnd); time.sleep(0.03)
    time.sleep(0.35); pump_messages()
    sampler = ScreenSampler(hwnd)
    check(sampler.w > 600 and sampler.h > 500, f'unexpected window size {sampler.w}x{sampler.h}')
    sampler.start(); time.sleep(0.35)
    W0, H0 = sampler.w, sampler.h
    snap = sampler.frames[:]
    check(len(snap) >= 1, 'sampler captured initial frames')
    # 冷启动首页画面也作为 Home 的一组最终画面样本。
    save_png(snap[-1][1], W0, H0, OUT / 'coldstart-home.png')
    final_by_target = {'Home': [('冷启动', snap[-1][1])]}
    transitions = []
    pump_messages()
    for idx, (frm, to) in enumerate(PLAN):
        check(TITLES[frm] in text(get(hwnd, PAGE_TITLE)), f'before {frm}->{to}: current title {text(get(hwnd, PAGE_TITLE))!r}')
        win_events.clear(); pump_messages()
        raise_own(hwnd); time.sleep(0.06)
        t_click = time.perf_counter()
        u.SendMessageW(get(hwnd, NAV[to]), 0x00F5, 0, 0)  # BM_CLICK
        t_done = time.perf_counter()
        time.sleep(0.6)
        t_end = time.perf_counter()
        raise_own(hwnd); time.sleep(0.08); t_end = time.perf_counter()
        pump_messages()
        frames = sampler.frames[:]
        pre_list = [f for f in frames if f[0] < t_click]
        window = [f for f in frames if t_click <= f[0] <= t_end]
        check(len(pre_list) >= 1 and len(window) >= 1, f'{frm}->{to}: sampler missing frames (pre={len(pre_list)}, window={len(window)})')
        pre_raw = pre_list[-1][1]
        post_raw = window[-1][1]
        main_hides = sum(1 for e in win_events if e[1] == hwnd and e[0] == EVENT_OBJECT_HIDE)
        main_shows = sum(1 for e in win_events if e[1] == hwnd and e[0] == EVENT_OBJECT_SHOW)
        check(main_hides == 0 and main_shows == 0, f'{frm}->{to}: main window must not hide/show during page switch, got hide={main_hides} show={main_shows}')
        # 切页后控件可见性/标题/高亮（只读）
        for other, ids in PAGE_CONTROLS.items():
            for cid in ids:
                if other == to:
                    if not vis(hwnd, cid):
                        check(False, f'{frm}->{to}: target page control {cid} not visible')
                elif vis(hwnd, cid):
                    check(False, f'{frm}->{to}: old/hidden page {other} control {cid} still visible')
        check(TITLES[to] in text(get(hwnd, PAGE_TITLE)), f'{frm}->{to}: title mismatch {text(get(hwnd, PAGE_TITLE))!r}')
        check(text(get(hwnd, NAV[to])).startswith('●'), f'{frm}->{to}: nav highlight not on target')
        # 过渡帧分类：每个被 DWM 真正呈现过的不同画面必须仍像旧页，或已是完整新页。
        frame_kinds = []
        old_like_diffs = []; new_like_diffs = []; bad = []
        first_new_ms = None
        for (t, raw) in window:
            dpre = diff_pixels(raw, pre_raw, W0, H0)[0]
            dpost = diff_pixels(raw, post_raw, W0, H0)[0]
            if dpre <= OLD_LIKE_MAX and dpre < dpost:
                kind = 'old_like'; old_like_diffs.append(dpre)
            elif dpost <= NEW_LIKE_MAX:
                kind = 'new_like'; new_like_diffs.append(dpost)
                if first_new_ms is None:
                    first_new_ms = round((t - t_click) * 1000, 1)
            else:
                kind = 'intermediate'
                bad.append({'rel_ms': round((t - t_click) * 1000, 1), 'diff_vs_old': dpre, 'diff_vs_new': dpost})
            frame_kinds.append(kind)
        check(len(bad) == 0, f'{frm}->{to}: visible intermediate frame(s) between old and new page: {bad}')
        check(len(new_like_diffs) >= 1, f'{frm}->{to}: never reached complete new page frame')
        final_vs_old = diff_pixels(post_raw, pre_raw, W0, H0)[0]
        check(final_vs_old > 20000, f'{frm}->{to}: final frame barely differs from old page ({final_vs_old}px), page did not switch?')
        # 保存最终稳定画面（真实屏幕像素）。
        save_png(post_raw, W0, H0, OUT / f'{idx:02d}-{to.lower()}.png')
        final_by_target.setdefault(to, []).append((frm, post_raw))
        transitions.append({
            'from': frm, 'to': to, 'main_hide_events': main_hides, 'main_show_events': main_shows,
            'sampled_frames': len(window), 'frame_kinds': frame_kinds,
            'old_like_max_diff_px': max(old_like_diffs or [0]), 'new_like_max_diff_px': max(new_like_diffs or [0]),
            'bad_frames': bad, 'first_complete_new_frame_ms': first_new_ms,
            'final_vs_old_changed_px': final_vs_old, 'click_handler_ms': round((t_done - t_click) * 1000, 1),
        })
        win_events.clear(); pump_messages()
        time.sleep(0.08)
    # 同一目标页从不同来源进入后的最终真实屏幕画面必须一致（允许光标闪烁/圆角桌面噪声）。
    consistency = []
    pure_white_report = {}
    for target, samples in final_by_target.items():
        counts = [count_pure_white(raw, W0, H0) for _, raw in samples]
        expected = EXPECTED_PURE_WHITE[target]
        pure_white_report[target] = {'samples': counts, 'original_expected': expected}
        check(all(abs(c - expected) <= PURE_WHITE_TOLERANCE for c in counts), f'{target}: pure-white pixel counts {counts} deviate from original appearance {expected}±{PURE_WHITE_TOLERANCE}; white card backdrop missing or over-painted?')
        ref_src, ref_raw = samples[0]
        for src, raw in samples[1:]:
            changed, bbox, maxd = diff_pixels(ref_raw, raw, W0, H0)
            ok = changed <= SAME_PAGE_MAX
            consistency.append({'target': target, 'a': ref_src, 'b': src, 'changed_px': changed, 'bbox': bbox, 'max_delta': maxd, 'ok': ok})
            check(ok, f'{target}: final screen differs by {changed}px between entering from {ref_src} and {src} bbox={bbox} (residual/missing paint?)')
        check(len(samples) >= 3, f'{target}: expected >=3 final samples, got {len(samples)}')
    check(proc.poll() is None, 'process alive throughout')
    print(json.dumps({'probe': 'page-switch-flicker', 'exe': str(EXE), 'checks': checks, 'failures': failures,
                      'window_size': [W0, H0], 'sampler_total_unique_frames': len(sampler.frames),
                      'thresholds': {'old_like_max': OLD_LIKE_MAX, 'new_like_max': NEW_LIKE_MAX, 'same_page_max': SAME_PAGE_MAX, 'channel_delta': CHANNEL_DELTA},
                      'baseline_hook_selftest': baseline_names, 'transitions': transitions,
                      'same_page_consistency': consistency, 'pure_white_pixels': pure_white_report,
                      'result': 'PASS' if not failures else 'FAIL'}, ensure_ascii=False))
finally:
    try:
        if sampler is not None:
            sampler.stop()
    except Exception:
        pass
    if hook:
        try: u.UnhookWinEvent(hook)
        except Exception: pass
    if proc.poll() is None:
        proc.terminate()
        try: proc.wait(timeout=5)
        except Exception: proc.kill()
    shutil.rmtree(root, ignore_errors=True)
sys.exit(0 if not failures else 1)
