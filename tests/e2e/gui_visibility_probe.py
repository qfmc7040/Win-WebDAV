#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""v3 四页原生 GUI 探针（首页/挂载/设置/关于）：真实启动候选 exe、隔离 APPDATA、真实 BM_CLICK 导航、
只读文本/可见性/命中/许可链接样式断言、设置保存与失败回滚、全局状态保持、PrintWindow 截图。
绝不点击真实链接/自启复选框，不联网，不触碰真实 APPDATA/Run/映射。"""
import ctypes, json, os, pathlib, shutil, struct, subprocess, sys, tempfile, time, zlib
from ctypes import wintypes as W
ROOT = pathlib.Path(__file__).resolve().parents[2]
EXE = ROOT / 'target' / 'ui4-candidate' / 'WinWebDAV.exe'
if '--exe' in sys.argv: EXE = pathlib.Path(sys.argv[sys.argv.index('--exe')+1]).resolve()
OUT = ROOT / 'target' / 'ui4-screenshots'; OUT.mkdir(parents=True, exist_ok=True)
u = ctypes.WinDLL('user32', use_last_error=True); g = ctypes.WinDLL('gdi32', use_last_error=True)
u.SendMessageW.argtypes=[W.HWND,W.UINT,W.WPARAM,W.LPARAM]; u.SendMessageW.restype=ctypes.c_ssize_t
u.PostMessageW.argtypes=[W.HWND,W.UINT,W.WPARAM,W.LPARAM]
u.GetWindowLongPtrW.restype=ctypes.c_ssize_t; u.GetWindowLongPtrW.argtypes=[W.HWND,ctypes.c_int]
u.IsWindowVisible.argtypes=[W.HWND]; u.IsWindowEnabled.argtypes=[W.HWND]
u.GetDlgItem.argtypes=[W.HWND,ctypes.c_int]; u.GetDlgItem.restype=W.HWND
u.GetWindowTextW.argtypes=[W.HWND,W.LPWSTR,ctypes.c_int]; u.GetClassNameW.argtypes=[W.HWND,W.LPWSTR,ctypes.c_int]
u.GetWindowRect.argtypes=[W.HWND,ctypes.POINTER(W.RECT)]; u.SetForegroundWindow.argtypes=[W.HWND]
u.PrintWindow.argtypes=[W.HWND,W.HDC,W.UINT]; u.IsChild.argtypes=[W.HWND,W.HWND]; u.SetWindowPos.argtypes=[W.HWND,W.HWND,ctypes.c_int,ctypes.c_int,ctypes.c_int,ctypes.c_int,W.UINT]; u.BringWindowToTop.argtypes=[W.HWND]; u.EnableWindow.argtypes=[W.HWND,W.BOOL]; u.EnableWindow.restype=W.BOOL; u.GetDC.restype=W.HDC; u.GetDC.argtypes=[W.HWND]; u.ReleaseDC.argtypes=[W.HWND,W.HDC]; g.DeleteObject.argtypes=[W.HGDIOBJ]; g.DeleteDC.argtypes=[W.HDC]; g.CreateCompatibleDC.restype=W.HDC; g.CreateCompatibleDC.argtypes=[W.HDC]; g.CreateCompatibleBitmap.restype=W.HBITMAP; g.CreateCompatibleBitmap.argtypes=[W.HDC,ctypes.c_int,ctypes.c_int]
g.SelectObject.argtypes=[W.HDC,W.HGDIOBJ]; g.SelectObject.restype=W.HGDIOBJ; g.GetDIBits.argtypes=[W.HDC,W.HBITMAP,W.UINT,W.UINT,ctypes.c_void_p,ctypes.c_void_p,W.UINT]
failures=[]; checks=0; blocked_hits=[]
def hit_is_own(h,hit,label):
    if hit==h or u.IsChild(h,hit): return True
    # 不把任何遮挡（包括第三方 Chrome 浮层）当作通过；调用方会先将本探针自启的隔离窗口置顶后重试。
    if hit and cls(hit)=='Chrome_RenderWidgetHostHWND':
        blocked_hits.append({'control':label,'hit_class':cls(hit)})
    return False
def raise_own(h):
    # 只操作本探针启动的隔离窗口：短暂 TOPMOST + BringWindowToTop + SetForegroundWindow，不触碰 Chrome/其他窗口。
    HWND_TOPMOST=-1; flags=0x0001|0x0002|0x0010|0x0040
    u.SetWindowPos(h,ctypes.c_void_p(HWND_TOPMOST),0,0,0,0,flags); u.BringWindowToTop(h); u.SetForegroundWindow(h); time.sleep(.08)
def check(ok,msg):
    global checks
    checks+=1
    if not ok: failures.append(msg); print('FAIL',msg)
def text(h):
    b=ctypes.create_unicode_buffer(65536); u.SendMessageW(h,0x000D,65535,ctypes.addressof(b)); return b.value
def cls(h):
    b=ctypes.create_unicode_buffer(128); u.GetClassNameW(h,b,128); return b.value
def get(main,i): return u.GetDlgItem(main,i)
def vis(main,i):
    h=get(main,i); return bool(h and u.IsWindowVisible(h))
def click(main,i):
    h=get(main,i); assert h; u.SendMessageW(h,0x00F5,0,0); time.sleep(0.25)
def send(main,msg,wp=0,lp=0): u.SendMessageW(main,msg,wp,lp)
def rect(h):
    r=W.RECT(); u.GetWindowRect(h,ctypes.byref(r)); return [r.left,r.top,r.right-r.left,r.bottom-r.top]
def combo_get(main,i): return send(main,0x0147, i, 0) if False else u.SendMessageW(get(main,i),0x0147,0,0)
def combo_set(main,i,idx): u.SendMessageW(get(main,i),0x014E,idx,0)
def radio(main,i): return u.SendMessageW(get(main,i),0x00F0,0,0)==1
def screenshot(hwnd,name):
    r=W.RECT(); u.GetWindowRect(hwnd,ctypes.byref(r)); w=r.right-r.left; ht=r.bottom-r.top
    sdc=u.GetDC(0); mdc=g.CreateCompatibleDC(sdc); bmp=g.CreateCompatibleBitmap(sdc,w,ht); old=g.SelectObject(mdc,bmp)
    ok=u.PrintWindow(hwnd,mdc,2); 
    class BIH(ctypes.Structure): _fields_=[('biSize',W.DWORD),('biWidth',W.LONG),('biHeight',W.LONG),('biPlanes',W.WORD),('biBitCount',W.WORD),('biCompression',W.DWORD),('biSizeImage',W.DWORD),('biXPelsPerMeter',W.LONG),('biYPelsPerMeter',W.LONG),('biClrUsed',W.DWORD),('biClrImportant',W.DWORD)]
    bi=BIH(); bi.biSize=ctypes.sizeof(BIH); bi.biWidth=w; bi.biHeight=-ht; bi.biPlanes=1; bi.biBitCount=32; bi.biCompression=0
    buf=ctypes.create_string_buffer(w*ht*4); n=g.GetDIBits(mdc,bmp,0,ht,buf,ctypes.byref(bi),0); g.SelectObject(mdc,old); g.DeleteObject(bmp); g.DeleteDC(mdc); u.ReleaseDC(0,sdc)
    if not ok or n!=ht: return False
    raw=buf.raw; rows=[]
    for y in range(ht):
        row=raw[y*w*4:(y+1)*w*4]; rgba=bytearray(w*3)
        for x in range(w):
            b,gg,rr,a=row[x*4:x*4+4]; rgba[x*3:x*3+3]=bytes((rr,gg,b))
        rows.append(b'\x00'+bytes(rgba))
    def chunk(t,d): return struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d)&0xffffffff)
    png=b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',w,ht,8,2,0,0,0))+chunk(b'IDAT',zlib.compress(b''.join(rows),6))+chunk(b'IEND',b'')
    (OUT/name).write_bytes(png); return True
def find_window(pid):
    found=[]
    @ctypes.WINFUNCTYPE(W.BOOL,W.HWND,W.LPARAM)
    def cb(h,l):
        p=W.DWORD(); u.GetWindowThreadProcessId(h,ctypes.byref(p))
        if p.value==pid and u.IsWindowVisible(h): found.append(h)
        return True
    u.EnumWindows(cb,0); return found[0] if found else None
root=pathlib.Path(tempfile.mkdtemp(prefix='wwd-ui4-probe-')); appdata=root/'appdata'; appdata.mkdir()
env=os.environ.copy(); env['APPDATA']=str(appdata)
proc=subprocess.Popen([str(EXE)],env=env)
try:
    hwnd=None
    for _ in range(80):
        hwnd=find_window(proc.pid)
        if hwnd: break
        time.sleep(.1)
    if not hwnd: print('FAIL no main window'); sys.exit(2)
    time.sleep(1.5); raise_own(hwnd)
    HOME=[1005,1006,1007,1008,1009,1010,1011,1012,1013,1014,1015,1103,1105,1106,1107,1108,1109,1110,1111,1112,1113,1114,1115,1016]
    MOUNT=[1001,1002,1003,1004,1102,1104,1212,1016]
    SET=[1017,1018,1116,1213,1214,1215,1216,1217,1224,1016]
    ABOUT=[1117,1118,1119,1120,1220,1221,1222,1223,1016]
    NAV=[1201,1202,1203,1204]
    GLOBAL=[1115,1016]
    def expect_page(name,on,off,title):
        off=[i for i in off if i not in GLOBAL and i not in on]
        check(all(vis(hwnd,i) for i in on),f'{name}: expected visible controls missing '+str([i for i in on if not vis(hwnd,i)]))
        check(all(vis(hwnd,i) for i in GLOBAL),f'{name}: global nav/status controls must stay visible')
        check(all(not vis(hwnd,i) for i in off),f'{name}: hidden-page controls leaked '+str([i for i in off if vis(hwnd,i)]))
        check(title in text(get(hwnd,1210)),f'{name}: title {text(get(hwnd,1210))!r} lacks {title}')
    # 1 首页默认
    check('WinWebDAV' in text(hwnd) and 'WebDAV' in text(hwnd),f'title {text(hwnd)!r}')
    check(all(vis(hwnd,i) for i in NAV),'navigation buttons must always be visible on Home')
    check(all(vis(hwnd,i) for i in [1101,1210,1211]),'brand/title/subtitle visible')
    expect_page('Home',HOME,MOUNT+[1017,1018,1117,1118,1119,1120,1220,1221,1222,1223],'首页')
    check(text(get(hwnd,1201)).startswith('●') and not text(get(hwnd,1202)).startswith('●'),'Home nav highlight')
    check(text(get(hwnd,1004))=='切换到此盘（资源管理器）',f"open button text {text(get(hwnd,1004))!r}")
    check(text(get(hwnd,1102))=='已挂载驱动器','mount group title')
    check(vis(hwnd,1001) is False,'list hidden on Home')
    for i in [1001,1002,1003,1004,1017,1018,1117,1118,1119,1120,1220,1221,1222,1223]:
        h=get(hwnd,i)
        if h:
            r=rect(h); pt=W.POINT(r[0]+r[2]//2,r[1]+r[3]//2); hit=u.WindowFromPoint(pt)
            check(hit!=h,f'hidden control {i} must not be hit-testable')
    screenshot(hwnd,'01-home.png')
    # status message precedence: mount open with no selection shows warning
    # 2 真实点击导航到挂载页
    click(hwnd,1202); expect_page('Mount',MOUNT,HOME+[1017,1018,1117,1118,1119,1120,1220,1221,1222,1223],'挂载管理')
    check(text(get(hwnd,1202)).startswith('●') and not text(get(hwnd,1201)).startswith('●'),'Mount nav highlight')
    check('当前共' in text(get(hwnd,1212)) and '托管' in text(get(hwnd,1212)),'mount summary text')
    raise_own(hwnd)
    for i in [1001,1002,1003,1004]:
        h=get(hwnd,i); check(u.IsWindowVisible(h) and cls(h) in ('SysListView32','Button'),f'mount control {i} visible')
        if cls(h)=='Button':
            # 与旧探针相同：无选中时 1003/1004 初始禁用，仅在隔离进程内临时 EnableWindow 测命中，随后恢复；绝不点击。
            was_enabled=bool(u.IsWindowEnabled(h))
            if not was_enabled: u.EnableWindow(h,True); raise_own(hwnd)
            r=rect(h); pt=W.POINT(r[0]+r[2]//2,r[1]+r[3]//2); hit=u.WindowFromPoint(pt)
            if not hit_is_own(h,hit,f'mount button {i}'):
                raise_own(hwnd); hit=u.WindowFromPoint(pt); blocked_hits.clear()
            check(hit_is_own(h,hit,f'mount button {i}'),f'mount button {i} hit at center got {hex(hit or 0)} {cls(hit) if hit else None}')
            if not was_enabled: u.EnableWindow(h,False)
    # 无可选挂载时快捷切换按钮应禁用（不打开资源管理器、不误触连接）。
    check(not u.IsWindowEnabled(get(hwnd,1004)),'open quick-switch must be disabled with no drive selected')
    screenshot(hwnd,'02-mount.png')
    # 3 设置页
    click(hwnd,1203); expect_page('Settings',[1017,1018,1116,1213,1214,1215,1216,1217,1224],HOME+MOUNT+[1117,1118,1119,1120,1220,1221,1222,1223],'设置')
    check(text(get(hwnd,1203)).startswith('●'),'Settings nav highlight')
    check(combo_get(hwnd,1018)==0,'default mode should load winfsp index 0')
    check(radio(hwnd,1214) and not radio(hwnd,1215) and not radio(hwnd,1216),'default close action should be ask')
    screenshot(hwnd,'03-settings.png')
    # Enter on non-home must not trigger hidden Connect
    before=text(get(hwnd,1016)); u.SendMessageW(get(hwnd,1018),0x000D,0,0); u.PostMessageW(hwnd,0x0100,0x0D,0); time.sleep(.4); after=text(get(hwnd,1016)); check(after==before and '正在连接' not in after,f'Settings Enter must not trigger hidden connect: {after!r}')
    # mode preference success
    combo_set(hwnd,1018,1)
    # ComboBox CBN_SELCHANGE=1: wParam low=id high=code
    u.SendMessageW(hwnd,0x0111,(1<<16)|1018,get(hwnd,1018)); time.sleep(.4)
    ui=appdata/'WinWebDAV'/'ui.json'; d=json.loads(ui.read_text(encoding='utf-8')) if ui.exists() else {}
    check(d.get('default_mount_mode')=='webclient' and '已保存' in text(get(hwnd,1016)),f'mode save success: ui={d} status={text(get(hwnd,1016))[:100]!r}')
    # close action save
    click(hwnd,1215); d=json.loads(ui.read_text(encoding='utf-8')); check(d.get('close_action')=='minimize_to_tray' and radio(hwnd,1215) and not radio(hwnd,1214),f'close action minimize saved {d}')
    status_saved=text(get(hwnd,1016))
    # make isolated settings path unwritable by replacing directory with a file (never touches real APPDATA)
    backup=root/'WinWebDAV.bak'; (appdata/'WinWebDAV').rename(backup); (appdata/'WinWebDAV').write_text('blocked',encoding='utf-8')
    click(hwnd,1216); check(radio(hwnd,1215) and not radio(hwnd,1216),'failed close_action save must rollback radios')
    st=text(get(hwnd,1016)); check('无法保存关闭按钮行为' in st and '已回滚' in st,f'rollback warning missing: {st[:200]!r}')
    combo_set(hwnd,1018,0); u.SendMessageW(hwnd,0x0111,(1<<16)|1018,get(hwnd,1018)); time.sleep(.4)
    st2=text(get(hwnd,1016)); check(combo_get(hwnd,1018)==1 and '无法保存默认挂载方式偏好' in st2 and '已回滚' in st2,f'failed mode save must rollback combo: idx={combo_get(hwnd,1018)} status={st2[:200]!r}')
    (appdata/'WinWebDAV').unlink(); backup.rename(appdata/'WinWebDAV')
    screenshot(hwnd,'03b-settings-rollback.png')
    # 4 关于页
    click(hwnd,1204); expect_page('About',[1117,1118,1119,1120,1220,1221,1222,1223],HOME+MOUNT+[1017,1018,1116,1213,1214,1215,1216,1217],'关于 WinWebDAV')
    check(text(get(hwnd,1204)).startswith('●'),'About nav highlight')
    check('WinWebDAV v0.2.0' in text(get(hwnd,1223)) and 'Copyright (C) 2026 qfmc7040' in text(get(hwnd,1223)),'About brand/MIT copyright')
    copy='WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos'; check(text(get(hwnd,1117))==copy,'exact copyright static')
    check(text(get(hwnd,1118))=='https://github.com/winfsp/winfsp','official WinFsp URL static')
    about_all='\n'.join(text(get(hwnd,1223)).split('\r\n'))
    for needle in ['WinWebDAV 自身源码采用 MIT 许可证','发行二进制还包含 LGPL-3.0-only 组件','不能将整个发行二进制描述为仅 MIT','GPLv3','FLOSS 特别例外','独立第三方组件','winfsp 0.13.3+winfsp-2.1','winfsp-sys 0.12.2+winfsp-2.1','LGPL-3.0-only','https://github.com/SnowflakePowered/winfsp-rs','对应源码','THIRD-PARTY-NOTICES.txt','Rust 依赖','Inno Setup 7','https://jrsoftware.org/isinfo.php',copy,'https://github.com/winfsp/winfsp','https://github.com/qfmc7040/Win-webdav','https://github.com/qfmc7040']:
        check(needle in about_all,f'About detail missing {needle!r}')
    raise_own(hwnd)
    for i,needle in [(1220,'https://github.com/qfmc7040/Win-webdav'),(1221,'https://github.com/qfmc7040'),(1222,'https://github.com/SnowflakePowered/winfsp-rs'),(1118,'https://github.com/winfsp/winfsp')]:
        h=get(hwnd,i); check(u.IsWindowVisible(h) and cls(h)=='Static' and needle in text(h),f'About link {i} text/visibility')
        check((u.GetWindowLongPtrW(h,-16)&0x100)!=0,f'About link {i} must have SS_NOTIFY')
        r=rect(h); pt=W.POINT(r[0]+r[2]//2,r[1]+r[3]//2); hit=u.WindowFromPoint(pt)
        if not hit_is_own(h,hit,f'About link {i}'):
            raise_own(hwnd); hit=u.WindowFromPoint(pt); blocked_hits.clear()
        check(hit_is_own(h,hit,f'About link {i}'),f'About link {i} hit-testable got {hex(hit or 0)} {cls(hit) if hit else None} rect={r}')
    # do NOT click links: no browser launch
    check('无法保存默认挂载方式偏好' in text(get(hwnd,1016)),'global status bar must keep warning across page switches')
    screenshot(hwnd,'04-about.png')
    check(proc.poll() is None,'process alive throughout')
    print(json.dumps({'probe':'gui-four-page','exe':str(EXE),'checks':checks,'failures':failures,'blocked_hits_by_third_party_chrome':blocked_hits,'screenshots':[p.name for p in sorted(OUT.glob('0*.png'))],'result':'PASS' if not failures else 'FAIL'},ensure_ascii=False))
finally:
    if proc.poll() is None:
        proc.terminate()
        try: proc.wait(timeout=5)
        except Exception: proc.kill()
    shutil.rmtree(root,ignore_errors=True)
sys.exit(0 if not failures else 1)
