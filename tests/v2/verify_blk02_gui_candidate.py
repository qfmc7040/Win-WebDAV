#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Verifier-owned raw window-text check of BLK-02 GUI candidate (tests/v2, read-only product)."""
from __future__ import annotations
import ctypes, hashlib, json, os, shutil, subprocess, sys, tempfile, time
from ctypes import wintypes
from pathlib import Path
HERE=Path(__file__).resolve().parent; ROOT=HERE.parents[1]
sys.path.insert(0,str(HERE/"lib")); import winenv
EXE=ROOT/"target"/"ui-license-fix-final"/"release"/"WinWebDAV.exe"; OUT=HERE/"evidence"/"blk02-candidate"/"gui-raw-text.json"
u=ctypes.WinDLL("user32",use_last_error=True); k=ctypes.WinDLL("kernel32",use_last_error=True)
EnumProc=ctypes.WINFUNCTYPE(wintypes.BOOL,wintypes.HWND,wintypes.LPARAM)
u.EnumWindows.argtypes=[EnumProc,wintypes.LPARAM]; u.EnumChildWindows.argtypes=[wintypes.HWND,EnumProc,wintypes.LPARAM]
u.GetWindowThreadProcessId.argtypes=[wintypes.HWND,ctypes.POINTER(wintypes.DWORD)]
u.GetWindowTextW.argtypes=[wintypes.HWND,wintypes.LPWSTR,ctypes.c_int]; u.GetWindowTextLengthW.argtypes=[wintypes.HWND]
u.GetDlgCtrlID.argtypes=[wintypes.HWND]; u.IsWindowVisible.argtypes=[wintypes.HWND]; u.GetClassNameW.argtypes=[wintypes.HWND,wintypes.LPWSTR,ctypes.c_int]
u.SendMessageTimeoutW.argtypes=[wintypes.HWND,wintypes.UINT,wintypes.WPARAM,wintypes.LPARAM,wintypes.UINT,wintypes.UINT,ctypes.POINTER(ctypes.c_size_t)]; u.SendMessageTimeoutW.restype=ctypes.c_size_t
def text(h):
    n=u.GetWindowTextLengthW(h)
    b=ctypes.create_unicode_buffer(n+2); u.GetWindowTextW(h,b,n+2); return b.value
def cls(h):
    b=ctypes.create_unicode_buffer(128); u.GetClassNameW(h,b,128); return b.value
def main():
    raw=EXE.read_bytes(); ev={"harness":"tests/v2/verify_blk02_gui_candidate.py","time_local":time.strftime("%Y-%m-%d %H:%M:%S"),"exe":str(EXE.relative_to(ROOT)),"bytes":len(raw),"sha256":hashlib.sha256(raw).hexdigest(),"checks":[]}
    def check(name,ok,detail=""):
        ev["checks"].append({"name":name,"ok":bool(ok),"detail":str(detail)[:700]}); print(("PASS " if ok else "FAIL ")+name+((" :: "+str(detail)[:200]) if detail else ""))
    S="WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos"; U="https://github.com/winfsp/winfsp"
    L1="WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。"; L2="WinFsp 是独立的第三方组件；完整许可证与第三方声明见安装目录。"; OLD="本项目 WinWebDAV 以 MIT 许可证发布；WinFsp 是独立的第三方组件，其许可证与第三方声明见安装目录。"
    ev["binary_literals"]={x:raw.count(x.encode()) for x in [S,U,L1,L2,OLD,"LGPL-3.0-only","winfsp-sys"]}
    check("hash_e5c1_size_3056128",ev["sha256"]=="e5c1f6b2116e42db51b01616c75b7c6018f8eff3ffa7dc2726fe59f0dc1d9834" and len(raw)==3056128,{"size":len(raw),"sha256":ev["sha256"]})
    for lab,x in [("copyright",S),("url",U),("mit_lgpl_brief",L1),("third_party_line",L2)]: check("binary_utf8_"+lab,raw.count(x.encode())>=1,raw.count(x.encode()))
    check("old_three_line_1119_text_not_in_binary",raw.count(OLD.encode())==0,raw.count(OLD.encode()))
    base=Path(tempfile.mkdtemp(prefix="winwebdav-v2-blk02-gui-")); app=base/"appdata"; app.mkdir(); before=winenv.run_values(); proc=None
    try:
        env=os.environ.copy(); env["APPDATA"]=str(app); proc=subprocess.Popen([str(EXE)],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); ev["pid"]=proc.pid
        main_h=None
        for _ in range(150):
            wins=[]
            def cb(h,_):
                p=wintypes.DWORD(0); u.GetWindowThreadProcessId(h,ctypes.byref(p))
                if p.value==proc.pid and u.IsWindowVisible(h) and text(h).startswith("WinWebDAV v0.2.0"): wins.append(h)
                return True
            u.EnumWindows(EnumProc(cb),0)
            if wins: main_h=wins[0]; break
            time.sleep(0.1)
        check("main_window_found",main_h is not None,proc.pid)
        if main_h:
            kids=[]
            def cb2(h,_):
                kids.append({"id":int(u.GetDlgCtrlID(h)),"class":cls(h),"text":text(h),"visible":bool(u.IsWindowVisible(h))}); return True
            u.EnumChildWindows(main_h,EnumProc(cb2),0)
            ev["title"]=text(main_h); ev["children_count"]=len(kids)
            byid={x["id"]:x for x in kids if x["text"]}
            ev["license_controls"]={str(i):byid.get(i) for i in (1117,1118,1119,1120)}
            for i,exp,lab in [(1117,S,"copyright_sentence"),(1118,U,"official_url"),(1119,L1,"source_mit_binary_lgpl"),(1120,L2,"third_party_install_notice")]:
                check("window_text_id_%d_exact_%s"%(i,lab),i in byid and byid[i]["text"]==exp and byid[i]["visible"],byid.get(i))
            texts=[x["text"] for x in kids if x["text"]]
            check("all_four_license_lines_present_visible_no_old_line",all(e in texts for e in [S,U,L1,L2]) and OLD not in texts,{"texts_count":len(texts)})
            check("source_LGPL_statement_no_longer_says_only_MIT_or_old_wording",all(("仅 MIT" not in x) or ("不能" in x) for x in texts))
        rc=proc.poll(); ev["alive_before_close"]=rc is None
        # Graceful-ish close: ask window to close; dismiss resulting TaskDialog via Escape targeted using SendMessageTimeout? Simpler terminate harness-owned process after observation.
        if proc.poll() is None:
            proc.terminate()
            try: proc.wait(timeout=5)
            except subprocess.TimeoutExpired: proc.kill(); proc.wait(timeout=5)
        time.sleep(0.4)
        app_files=sorted(p.relative_to(app).as_posix() for p in app.rglob("*") if p.is_file()); ev["isolated_appdata_files_after_launch"]=app_files
        check("readonly_startup_leaves_no_appdata_files",app_files==[],app_files)
    except Exception as e:
        check("exception",False,type(e).__name__+": "+str(e))
    finally:
        if proc is not None and proc.poll() is None:
            try: proc.kill()
            except Exception: pass
        shutil.rmtree(base,ignore_errors=True); ev["temp_dir_removed"]=not base.exists()
    after=winenv.run_values(); procs=winenv.snapshot_app_processes(); ev["after"]={"run_key":after,"app_processes":procs,"logical_drives":winenv.logical_drives()}
    check("temp_dir_removed",ev.get("temp_dir_removed") is True); check("hkcu_run_unchanged_absent_before_after",before["has_winwebdav"] is False and after==before,after); check("no_app_process_residue",procs==[],procs); check("drives_baseline_cde",winenv.logical_drives()==["C:","D:","E:"],winenv.logical_drives())
    ev["failed"]=[c for c in ev["checks"] if not c["ok"]]; ev["result"]="PASS" if not ev["failed"] else "FAIL"; ev["checks_total"]=len(ev["checks"])
    OUT.write_text(json.dumps(ev,ensure_ascii=False,indent=2)+"\n",encoding="utf-8"); print("RESULT=%s checks=%d failed=%d"%(ev["result"],len(ev["checks"]),len(ev["failed"]))); return 0 if not ev["failed"] else 1
if __name__=="__main__": raise SystemExit(main())
