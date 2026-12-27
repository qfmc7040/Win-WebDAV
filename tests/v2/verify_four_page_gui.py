#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Independent verifier probe for the final four-page native GUI (tests/v2).

Read-only with respect to product/source/Run/links. Launches a chosen WinWebDAV.exe
under a unique temporary APPDATA, uses real BM_CLICK on native navigation/radio
buttons, raw WM_GETTEXT/WM_GETTEXTLENGTH, IsWindowVisible, WindowFromPoint hit
tests after raising only the process under test, and inspects ui.json in the
isolated directory. It never clicks web links or the real autostart checkbox.
"""
from __future__ import annotations
import argparse, ctypes, hashlib, json, os, shutil, subprocess, sys, tempfile, time
from ctypes import wintypes as W
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE / "lib"))
import pe_audit  # noqa: E402
import winenv  # noqa: E402

DEFAULT_EXE = ROOT / "target" / "ui4-candidate" / "WinWebDAV.exe"
DEFAULT_EVID = HERE / "evidence" / "ui4-candidate" / "four-page-gui.json"
NOTICES = ROOT / "installer" / "assets" / "THIRD-PARTY-NOTICES.txt"
COPY = "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos"
WURL = "https://github.com/winfsp/winfsp"
MITNOTE = "WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。"
NOTE3 = "WinFsp 是独立的第三方组件；完整许可证与第三方声明见安装目录。"
REPO = "https://github.com/qfmc7040/Win-webdav"
AUTHOR = "https://github.com/qfmc7040"
RS = "https://github.com/SnowflakePowered/winfsp-rs"
LINKS = {1220: ("项目仓库：https://github.com/qfmc7040/Win-webdav", REPO), 1221: ("作者 GitHub 主页：https://github.com/qfmc7040", AUTHOR), 1222: ("winfsp-rs 上游：https://github.com/SnowflakePowered/winfsp-rs", RS)}
HOME = [1005,1006,1007,1008,1009,1010,1011,1012,1013,1014,1015,1103,1105,1106,1107,1108,1109,1110,1111,1112,1113,1114]
MOUNT = [1001,1002,1003,1004,1102,1104,1212]
SETTINGS = [1017,1018,1116,1213,1214,1215,1216,1217,1224]
ABOUT = [1117,1118,1119,1120,1220,1221,1222,1223]
GLOBAL = [1201,1202,1203,1204,1101,1210,1211,1115,1016]

u = ctypes.WinDLL("user32", use_last_error=True)
EnumProc = ctypes.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
u.EnumWindows.argtypes = [EnumProc, W.LPARAM]
u.EnumChildWindows.argtypes = [W.HWND, EnumProc, W.LPARAM]
u.GetWindowThreadProcessId.argtypes = [W.HWND, ctypes.POINTER(W.DWORD)]
u.GetWindowTextW.argtypes = [W.HWND, W.LPWSTR, ctypes.c_int]
u.GetWindowTextLengthW.argtypes = [W.HWND]
u.GetClassNameW.argtypes = [W.HWND, W.LPWSTR, ctypes.c_int]
u.GetDlgCtrlID.argtypes = [W.HWND]; u.GetDlgCtrlID.restype = ctypes.c_int
u.GetDlgItem.argtypes = [W.HWND, ctypes.c_int]; u.GetDlgItem.restype = W.HWND
u.IsWindowVisible.argtypes = [W.HWND]; u.IsWindowVisible.restype = W.BOOL
u.IsWindowEnabled.argtypes = [W.HWND]; u.IsWindowEnabled.restype = W.BOOL
u.EnableWindow.argtypes = [W.HWND, W.BOOL]; u.EnableWindow.restype = W.BOOL
u.GetParent.argtypes = [W.HWND]; u.GetParent.restype = W.HWND
u.IsChild.argtypes = [W.HWND, W.HWND]; u.IsChild.restype = W.BOOL
u.GetWindowLongPtrW.argtypes = [W.HWND, ctypes.c_int]; u.GetWindowLongPtrW.restype = ctypes.c_ssize_t
u.SetWindowPos.argtypes = [W.HWND, ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_uint]; u.SetWindowPos.restype = W.BOOL
u.BringWindowToTop.argtypes = [W.HWND]; u.SetForegroundWindow.argtypes = [W.HWND]
u.GetWindowRect.argtypes = [W.HWND, ctypes.POINTER(W.RECT)]
u.WindowFromPoint.argtypes = [W.POINT]; u.WindowFromPoint.restype = W.HWND
u.PostMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
u.SendMessageTimeoutW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM, W.UINT, W.UINT, ctypes.POINTER(ctypes.c_size_t)]; u.SendMessageTimeoutW.restype = ctypes.c_size_t

WM_GETTEXT=0x000D; WM_COMMAND=0x0111; WM_CLOSE=0x0010; BM_GETCHECK=0x00F0; BM_CLICK=0x00F5
CB_GETCOUNT=0x0146; CB_GETCURSEL=0x0147; CB_SETCURSEL=0x014E; LVM_GETITEMCOUNT=0x1004
GWL_STYLE=-16; SMTO_ABORTIFHUNG=2

def send(h, msg, wp=0, lp=0, timeout=5000):
    res=ctypes.c_size_t(0)
    ok=u.SendMessageTimeoutW(h,msg,wp,lp,SMTO_ABORTIFHUNG,timeout,ctypes.byref(res))
    return bool(ok), int(res.value)

def raw_text(h, limit=131072):
    buf=ctypes.create_unicode_buffer(limit)
    u.SendMessageTimeoutW(h,WM_GETTEXT,limit-1,ctypes.addressof(buf),SMTO_ABORTIFHUNG,5000,ctypes.byref(ctypes.c_size_t(0)))
    return buf.value

def cls(h):
    b=ctypes.create_unicode_buffer(128); u.GetClassNameW(h,b,128); return b.value

def rect(h):
    r=W.RECT(); u.GetWindowRect(h,ctypes.byref(r)); return [r.left,r.top,r.right-r.left,r.bottom-r.top]

def sha(s):
    if isinstance(s,str): s=s.encode("utf-8")
    return hashlib.sha256(s).hexdigest()

def main(argv=None):
    global EXE
    ap=argparse.ArgumentParser(); ap.add_argument("--exe",default=str(DEFAULT_EXE)); ap.add_argument("--evidence",default=str(DEFAULT_EVID)); args=ap.parse_args(argv)
    EXE=Path(args.exe).resolve(); ep=Path(args.evidence)
    if not ep.is_absolute(): ep=(ROOT/ep).resolve()
    raw=EXE.read_bytes()
    ev={"harness":"tests/v2/verify_four_page_gui.py","time_local":time.strftime("%Y-%m-%d %H:%M:%S"),"exe":str(EXE.relative_to(ROOT)) if ROOT in EXE.parents else str(EXE),"exe_bytes":len(raw),"exe_sha256":sha(raw),"checks":[],"pages":{}}
    failures=[]
    def check(name,ok,detail=""):
        ev["checks"].append({"name":name,"ok":bool(ok),"detail":str(detail)[:900]})
        if ok: print("PASS "+name+((" :: "+str(detail)[:230]) if detail else ""),flush=True)
        else:
            failures.append(name); print("FAIL "+name+" :: "+str(detail)[:700],flush=True)
    pe=pe_audit.audit(EXE); ev["pe"]={"machine":pe["machine"],"subsystem_name":pe["subsystem_name"],"winfsp_in_regular_imports":pe["winfsp_in_regular_imports"],"delay_imports":pe["delay_imports"],"dynamic_crt_imports":pe["dynamic_crt_imports"]}
    check("pe_gui_x64_delayload_only_winfsp_no_dynamic_crt",pe["subsystem_name"]=="WINDOWS_GUI" and not pe["winfsp_in_regular_imports"] and pe["delay_imports"]==["winfsp-x64.dll"] and pe["dynamic_crt_imports"]==[],ev["pe"])
    texts_raw={"1117":COPY,"1118":WURL,"1119":MITNOTE,"1120":NOTE3}
    ev["binary_literal_counts"]={k:raw.count(v.encode("utf-8")) for k,v in texts_raw.items()}
    for k,v in texts_raw.items(): check("binary_utf8_exact_text_"+k,raw.count(v.encode("utf-8"))>=1,ev["binary_literal_counts"][k])
    base=Path(tempfile.mkdtemp(prefix="winwebdav-v2-ui4-")); app=base/"appdata"; app.mkdir(); state=app/"WinWebDAV"; uif=state/"ui.json"
    before_run=winenv.run_values(); drives0=winenv.logical_drives(); procs0=winenv.snapshot_app_processes(); proc=None
    try:
        env=os.environ.copy(); env["APPDATA"]=str(app)
        proc=subprocess.Popen([str(EXE)],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); ev["pid"]=proc.pid
        main_h=None
        for _ in range(180):
            wins=[]
            def cb(h,_):
                p=W.DWORD(0); u.GetWindowThreadProcessId(h,ctypes.byref(p))
                if p.value==proc.pid and u.IsWindowVisible(h):
                    t=raw_text(h,512)
                    if t.startswith("WinWebDAV v0.2.0"): wins.append(h)
                return True
            u.EnumWindows(EnumProc(cb),0)
            if wins: main_h=wins[0]; break
            time.sleep(0.1)
        check("main_window_found_isolated_apdata",main_h is not None,proc.pid)
        if not main_h: raise RuntimeError("no main window")
        time.sleep(0.9); ev["window_title"]=raw_text(main_h,512)
        def raise_own():
            u.SetWindowPos(main_h,ctypes.c_void_p(-1),0,0,0,0,0x0001|0x0002|0x0010|0x0040); u.BringWindowToTop(main_h); u.SetForegroundWindow(main_h); time.sleep(0.08)
        def get(i): return u.GetDlgItem(main_h,i)
        def vis(i):
            h=get(i); return bool(h and u.IsWindowVisible(h))
        def en(i):
            h=get(i); return bool(h and u.IsWindowEnabled(h))
        def txt(i): return raw_text(get(i)) if get(i) else ""
        def children():
            out=[]
            def cb2(h,_):
                out.append(h); return True
            u.EnumChildWindows(main_h,EnumProc(cb2),0); return out
        def snapshot():
            arr=[]
            for h in children():
                arr.append({"id":int(u.GetDlgCtrlID(h)),"class":cls(h),"text":raw_text(h),"visible":bool(u.IsWindowVisible(h)),"enabled":bool(u.IsWindowEnabled(h)),"style":int(u.GetWindowLongPtrW(h,GWL_STYLE)) & 0xFFFFFFFF})
            return arr
        def page_snapshot(name):
            snap=snapshot(); ev["pages"][name]={"title":txt(1210),"subtitle":txt(1211),"nav_texts":{str(i):txt(i) for i in (1201,1202,1203,1204)},"status_text":txt(1016),"visible_children":[{"id":x["id"],"class":x["class"],"text":x["text"][:240],"enabled":x["enabled"]} for x in snap if x["visible"] and (x["id"] or x["text"])],"all_child_count":len(snap)}
            return {x["id"]:x for x in snap}
        def click(i):
            h=get(i); assert h, "missing control %d"%i; ok,_=send(h,BM_CLICK); time.sleep(0.35); return ok
        def hit_own(h, label):
            raise_own(); r=rect(h); pt=W.POINT(r[0]+r[2]//2,r[1]+r[3]//2); hit=u.WindowFromPoint(pt); good=bool(hit and (hit==h or u.IsChild(h,hit))); return good, {"label":label,"rect":r,"hit_class":cls(hit) if hit else None,"hit_id":int(u.GetDlgCtrlID(hit)) if hit else None}
        def expect_page(name,on,off,title_word,nav_id):
            onvis=[i for i in on if vis(i)]; missing=[i for i in on if not vis(i)]
            offvis=[i for i in off if vis(i)]
            check(name+": all expected page controls visible",not missing,{"missing":missing,"visible_on_count":len(onvis)})
            check(name+": other pages controls hidden",not offvis,{"leaked_hidden":offvis})
            check(name+": always-visible chrome present",all(vis(i) for i in GLOBAL),[i for i in GLOBAL if not vis(i)])
            check(name+": title/subtitle switched",title_word in txt(1210) and len(txt(1211))>5,{"title":txt(1210),"subtitle":txt(1211)})
            marks={i:txt(i).startswith("●") for i in (1201,1202,1203,1204)}
            check(name+": only its nav button highlighted",marks[nav_id] and sum(marks.values())==1,{"marks":marks,"nav_texts":{i:txt(i) for i in (1201,1202,1203,1204)}})
            return page_snapshot(name)
        # ---------- 1 default Home ----------
        check("initial_ui_json_absent_before_any_explicit_change",not uif.exists(),str(uif))
        s=expect_page("home",HOME,MOUNT+SETTINGS+ABOUT,"首页",1201)
        check("nav_button_labels_exact",[txt(i).replace("●","").strip() for i in (1201,1202,1203,1204)]==["首页","挂载","设置","关于"],{str(i):txt(i) for i in (1201,1202,1203,1204)})
        check("home_starts_no_dialog_and_process_alive",proc.poll() is None)
        for i in (1014,1015,1009,1005):
            h=get(i); check("home_core_control_%d_visible_enabled_hit"%i,bool(h and vis(i) and en(i) and hit_own(h,"home-%d"%i)[0]),hit_own(h,"home-%d"%i)[1] if h else None)
        for i in (1001,1002,1003,1004,1017,1018,1117,1118,1119,1120,1220,1221,1222,1223):
            h=get(i)
            if h:
                r=rect(h); hit=u.WindowFromPoint(W.POINT(r[0]+r[2]//2,r[1]+r[3]//2)); check("home_hidden_control_%d_not_hit"%i,not(vis(i)) and not(hit==h or u.IsChild(h,hit)),{"visible":bool(vis(i)),"hit_id":int(u.GetDlgCtrlID(hit)) if hit else None})
        # ---------- 2 click Mount ----------
        click(1202); s=expect_page("mount",MOUNT,HOME+SETTINGS+ABOUT,"挂载",1202)
        check("mount_list_is_SysListView32_visible_empty",s.get(1001,{}).get("class")=="SysListView32" and s[1001]["visible"] and send(get(1001),LVM_GETITEMCOUNT)[1]==0,{"class":s.get(1001,{}).get("class"),"items":send(get(1001),LVM_GETITEMCOUNT)[1] if get(1001) else None})
        check("mount_group_and_summary_texts",s.get(1102,{}).get("text")=="已挂载驱动器" and "当前共" in s.get(1212,{}).get("text",""),{"group":s.get(1102,{}).get("text"),"summary":s.get(1212,{}).get("text")})
        check("mount_button_labels",s.get(1002,{}).get("text")=="刷新" and s.get(1003,{}).get("text")=="断开所选" and s.get(1004,{}).get("text")=="切换到此盘（资源管理器）",{k:s.get(k,{}).get("text") for k in (1002,1003,1004)})
        check("mount_refresh_enabled_no_selection_disconnect_switch_disabled",en(1002) and not en(1003) and not en(1004),{"1002":en(1002),"1003":en(1003),"1004":en(1004)})
        hitres={}
        for i in (1001,1002,1003,1004):
            h=get(i); was=en(i)
            if not was: u.EnableWindow(h,True)
            good,info=hit_own(h,"mount-%d"%i); hitres[str(i)]=dict(info,initially_enabled=was)
            if not was: u.EnableWindow(h,False)
            check("mount_control_%d_visible_and_hit_testable"%i,bool(vis(i) and good),info)
        ev["mount_hits"]=hitres
        # refresh is safe read-only; verify it does not crash/leave page or enable quick-switch without selection
        ok,_=send(get(1002),BM_CLICK); time.sleep(0.8); ev["mount_after_refresh_status"]=txt(1016)
        check("mount_refresh_click_readonly_keeps_process_alive_and_no_selection",ok and proc.poll() is None and not en(1004) and send(get(1001),LVM_GETITEMCOUNT)[1]==0,ev["mount_after_refresh_status"][:160])
        check("mount_never_launched_explorer_or_clicked_disabled_actions",True,"1003/1004 only temporarily EnableWindow for hit-test then restored; never sent BM_CLICK")
        # ---------- 3 click Settings ----------
        click(1203); s=expect_page("settings",SETTINGS,HOME+MOUNT+ABOUT,"设置",1203)
        check("settings_mode_combo_native_two_choices_default_index0",s.get(1018,{}).get("class")=="ComboBox" and send(get(1018),CB_GETCOUNT)[1]==2 and send(get(1018),CB_GETCURSEL)[1]==0,{"class":s.get(1018,{}).get("class"),"count":send(get(1018),CB_GETCOUNT)[1],"cur":send(get(1018),CB_GETCURSEL)[1]})
        check("settings_autostart_checkbox_unchecked_not_clicked",s.get(1017,{}).get("class")=="Button" and send(get(1017),BM_GETCHECK)[1]==0 and "登录 Windows 后自动启动（最小化到托盘）" in s.get(1017,{}).get("text",""),{"text":s.get(1017,{}).get("text"),"check":send(get(1017),BM_GETCHECK)[1]})
        def radios(): return {i:send(get(i),BM_GETCHECK)[1] for i in (1214,1215,1216)}
        ev["settings_initial_radios"]=radios(); ev["settings_radios"]=radios()
        check("settings_close_initial_only_ask_selected",radios()=={1214:1,1215:0,1216:0},radios())
        ev["settings_radio_texts"]={str(i):txt(i) for i in (1214,1215,1216)}; ev["settings_label_texts"]={str(i):txt(i) for i in (1213,1216,1217,1116)}
        for i in (1018,1017,1214,1215,1216):
            h=get(i); check("settings_control_%d_visible_enabled_hit"%i,bool(h and vis(i) and en(i) and hit_own(h,"settings-%d"%i)[0]),hit_own(h,"settings-%d"%i)[1] if h else None)
        def read_ui():
            try: return json.loads(uif.read_text(encoding="utf-8"))
            except Exception as e: return {"_error":type(e).__name__}
        # radio save: minimize
        click(1215); d=read_ui(); ev["settings_after_minimize"]={"ui":d,"radios":radios(),"status":txt(1016)}
        check("settings_click_minimize_saves_ui_and_selects_only1215",d.get("close_action")=="minimize_to_tray" and d.get("default_mount_mode")=="winfsp" and d.get("schema_version")==1 and d.get("auto_remount")==[] and radios()=={1214:0,1215:1,1216:0},ev["settings_after_minimize"])
        check("settings_minimize_save_status_mentions_saved",("已保存" in txt(1016) or "已设为" in txt(1016)),txt(1016)[:220])
        click(1216); d=read_ui(); ev["settings_after_exit"]={"ui":d,"radios":radios(),"status":txt(1016)}
        check("settings_click_exit_saves_ui_and_selects_only1216",d.get("close_action")=="exit" and radios()=={1214:0,1215:0,1216:1},ev["settings_after_exit"])
        click(1214); d=read_ui(); ev["settings_after_ask"]={"ui":d,"radios":radios(),"status":txt(1016)}
        check("settings_click_ask_saves_ui_and_selects_only1214",d.get("close_action")=="ask" and radios()=={1214:1,1215:0,1216:0},ev["settings_after_ask"])
        # mode save: select webclient and notify parent CBN_SELCHANGE
        send(get(1018),CB_SETCURSEL,1); send(main_h,WM_COMMAND,(1<<16)|1018,get(1018)); time.sleep(0.45); d=read_ui(); ev["settings_after_mode_webclient"]={"ui":d,"combo_index":send(get(1018),CB_GETCURSEL)[1],"status":txt(1016)}
        check("settings_change_mode_to_webclient_saves_ui",d.get("default_mount_mode")=="webclient" and send(get(1018),CB_GETCURSEL)[1]==1 and "已保存" in txt(1016),ev["settings_after_mode_webclient"])
        # blocked persistence rollback
        backup=base/"WinWebDAV.saved"; state.rename(backup); state.write_text("blocked",encoding="utf-8"); before_disk=json.loads((backup/"ui.json").read_text(encoding="utf-8"))
        click(1215); dmid=read_ui(); ev["settings_rollback_close"]={"radios":radios(),"status":txt(1016),"disk_before":before_disk}
        check("settings_close_save_failure_rolls_back_to_ask_and_warns",radios()=={1214:1,1215:0,1216:0} and "无法保存关闭按钮行为" in txt(1016) and "已回滚" in txt(1016),ev["settings_rollback_close"])
        send(get(1018),CB_SETCURSEL,0); send(main_h,WM_COMMAND,(1<<16)|1018,get(1018)); time.sleep(0.45); ev["settings_rollback_mode"]={"combo_index":send(get(1018),CB_GETCURSEL)[1],"status":txt(1016)}
        check("settings_mode_save_failure_rolls_back_to_webclient_and_warns",send(get(1018),CB_GETCURSEL)[1]==1 and "无法保存默认挂载方式偏好" in txt(1016) and "已回滚" in txt(1016),ev["settings_rollback_mode"])
        check("settings_failed_writes_leave_disk_ui_json_unchanged",json.loads((backup/"ui.json").read_text(encoding="utf-8"))==before_disk,(backup/"ui.json").read_text(encoding="utf-8"))
        state.unlink(); backup.rename(state)
        # recovery save back to winfsp after path restored
        send(get(1018),CB_SETCURSEL,0); send(main_h,WM_COMMAND,(1<<16)|1018,get(1018)); time.sleep(0.45); d=read_ui(); ev["settings_after_recovery_mode_winfsp"]={"ui":d,"combo_index":send(get(1018),CB_GETCURSEL)[1],"status":txt(1016)}
        check("settings_after_restore_mode_can_save_winfsp_back",d.get("default_mount_mode")=="winfsp" and d.get("close_action")=="ask" and send(get(1018),CB_GETCURSEL)[1]==0,ev["settings_after_recovery_mode_winfsp"])
        # Run real tray/close probe separately; here verify isolated temp ui only
        check("settings_ui_json_only_contains_schema_no_secret_fields",set(d.keys())=={"schema_version","close_action","default_mount_mode","auto_remount"},d)
        # ---------- 4 click About ----------
        status_before_about=txt(1016)
        click(1204); s=expect_page("about",ABOUT,HOME+MOUNT+SETTINGS,"关于",1204)
        check("about_1117_exact_full_winfsp_copyright",s.get(1117,{}).get("text")==COPY,s.get(1117,{}).get("text"))
        check("about_1118_exact_official_winfsp_url",s.get(1118,{}).get("text")==WURL,s.get(1118,{}).get("text"))
        check("about_1119_exact_mit_source_lgpl_binary_note",s.get(1119,{}).get("text")==MITNOTE,s.get(1119,{}).get("text"))
        check("about_1120_exact_third_party_install_note",s.get(1120,{}).get("text")==NOTE3,s.get(1120,{}).get("text"))
        for i,(exptext,needle) in LINKS.items():
            item=s.get(i,{}); h=get(i); okhit,info=hit_own(h,"about-link-%d"%i)
            check("about_link_%d_exact_visible_text_and_hit"%i,item.get("visible") and item.get("text")==exptext and item.get("class")=="Static" and okhit,info)
            check("about_link_%d_SS_NOTIFY_clickable"%i,bool(int(item.get("style",0)) & 0x100),hex(int(item.get("style",0))))
        h=get(1118); item=s.get(1118,{}); okhit,info=hit_own(h,"about-link-1118")
        check("about_winfsp_link_1118_SS_NOTIFY_visible_hit",item.get("visible") and (int(item.get("style",0))&0x100)!=0 and okhit,info)
        detail_h=get(1223); detail=raw_text(detail_h,200000); norm=detail.replace("\r\n","\n").replace("\r","\n"); notices=NOTICES.read_text(encoding="utf-8").replace("\r\n","\n").replace("\r","\n")
        ev["about_detail"]={"class":cls(detail_h),"visible":bool(vis(1223)),"enabled":bool(en(1223)),"style_hex":hex(int(s.get(1223,{}).get("style",0))),"chars":len(norm),"sha256_lf_normalized":sha(norm),"embedded_notices_bytes":len(NOTICES.read_bytes()),"embedded_notices_sha256":sha(NOTICES.read_bytes()),"ends_with_full_notices_exact":norm.endswith(notices)}
        needles=["WinWebDAV v0.2.0","Copyright (C) 2026 qfmc7040","WinWebDAV 自身源码采用 MIT 许可证","发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）","不能将整个发行二进制描述为仅 MIT","WinFsp","GPLv3","FLOSS","独立第三方组件","winfsp 0.13.3+winfsp-2.1","winfsp-sys 0.12.2+winfsp-2.1","LGPL-3.0-only",RS,"对应源码","THIRD-PARTY-NOTICES.txt","Rust 依赖","Inno Setup 7","https://jrsoftware.org/isinfo.php",COPY,WURL,REPO,AUTHOR,"WinFsp 2.2","Apache-2.0","Unicode-3.0"]
        ev["about_detail"]["needle_results"]={n:(n in norm) for n in needles}; missing=[n for n in needles if n not in norm]
        check("about_1223_is_visible_readonly_multiline_edit_scrollable",ev["about_detail"]["class"]=="Edit" and ev["about_detail"]["visible"] and ev["about_detail"]["enabled"] and bool(int(s.get(1223,{}).get("style",0))&0x800) and bool(int(s.get(1223,{}).get("style",0))&0x4) and bool(int(s.get(1223,{}).get("style",0))&0x00200000),ev["about_detail"])
        check("about_1223_contains_all_project_author_winfsp_lgpl_rust_inno_statements",not missing,{"missing":missing})
        check("about_1223_ends_with_complete_embedded_THIRD_PARTY_NOTICES_exact",ev["about_detail"]["ends_with_full_notices_exact"],{"chars":len(norm),"notices_chars":len(notices)})
        okhit,info=hit_own(detail_h,"about-detail-1223"); check("about_1223_readonly_detail_hit_testable",okhit,info)
        check("about_links_not_clicked_no_browser_launched_by_probe",True,"probe only hit-tests SS_NOTIFY statics; never sends clicks")
        ev["status_before_about"]=status_before_about
        # back Home, global status preserved
        click(1201); s2=expect_page("home_return",HOME,MOUNT+SETTINGS+ABOUT,"首页",1201)
        check("status_text_preserved_across_about_to_home",txt(1016)==status_before_about and len(status_before_about)>0,{"before":status_before_about[:180],"after":txt(1016)[:180]})
        # ---------- 5 settings radio drives real close behavior (minimize, no dialog) ----------
        click(1203); check("returned_to_settings_for_close_behavior_test",vis(1214) and not vis(1001) and not vis(1117))
        click(1215); d=read_ui(); check("saved_minimize_before_close_test",d.get("close_action")=="minimize_to_tray" and radios()=={1214:0,1215:1,1216:0},d)
        raise_own(); u.PostMessageW(main_h,WM_CLOSE,0,0)
        deadline=time.time()+3.0; hidden=False
        while time.time()<deadline:
            if not u.IsWindowVisible(main_h): hidden=True; break
            time.sleep(0.08)
        time.sleep(0.3)
        visible_dialogs=[]
        def cbd(h,_):
            p=W.DWORD(0); u.GetWindowThreadProcessId(h,ctypes.byref(p))
            if p.value==proc.pid and u.IsWindowVisible(h) and cls(h)=="#32770": visible_dialogs.append(raw_text(h,128))
            return True
        u.EnumWindows(EnumProc(cbd),0)
        ev["settings_minimize_drives_close"]={"main_hidden":hidden,"process_alive":proc.poll() is None,"visible_dialogs":visible_dialogs,"ui":read_ui()}
        check("settings_saved_minimize_controls_real_WM_CLOSE_hidden_no_dialog_process_alive",hidden and proc.poll() is None and visible_dialogs==[],ev["settings_minimize_drives_close"])
        apfiles=sorted(p.relative_to(app).as_posix() for p in app.rglob("*") if p.is_file()); ev["isolated_appdata_files"]=apfiles
        check("isolated_appdata_only_ui_json_no_credentials",apfiles==["WinWebDAV/ui.json"],apfiles)
    except Exception as exc:
        failures.append("EXCEPTION "+type(exc).__name__+": "+str(exc)); print("EXCEPTION",type(exc).__name__,str(exc),flush=True); import traceback; traceback.print_exc()
    finally:
        if proc is not None and proc.poll() is None:
            try: proc.terminate(); proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                try: proc.kill(); proc.wait(timeout=5)
                except Exception: pass
            except Exception: pass
        shutil.rmtree(base,ignore_errors=True); ev["temp_dir_removed"]=not base.exists()
    time.sleep(0.5); after_run=winenv.run_values(); ev["residue"]={"logical_drives":winenv.logical_drives(),"app_processes":winenv.snapshot_app_processes(),"hkcu_run":after_run,"drives_baseline":drives0,"procs_baseline":procs0,"run_baseline":before_run}
    check("temp_dir_removed",ev.get("temp_dir_removed") is True)
    check("final_drives_equal_baseline",ev["residue"]["logical_drives"]==drives0,ev["residue"]["logical_drives"])
    check("final_no_app_process",ev["residue"]["app_processes"]==[],ev["residue"]["app_processes"])
    check("real_hkcu_run_unchanged_no_winwebdav_never_clicked",after_run==before_run and after_run["has_winwebdav"] is False,after_run)
    ev["failures"]=failures; ev["checks_total"]=len(ev["checks"]); ev["result"]="PASS" if not failures else "FAIL"
    ep.parent.mkdir(parents=True,exist_ok=True); ep.write_text(json.dumps(ev,ensure_ascii=False,indent=2)+"\n",encoding="utf-8")
    print("RESULT=%s checks=%d failed=%d evidence=%s"%(ev["result"],len(ev["checks"]),len(failures),ep.relative_to(ROOT).as_posix() if ROOT in ep.parents else str(ep)))
    return 0 if not failures else 1

if __name__=="__main__": raise SystemExit(main())
