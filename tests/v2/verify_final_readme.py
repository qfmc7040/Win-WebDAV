#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Read-only audit of the FINAL t10 README (4-page release) against disk artifacts and t9 evidence."""
from __future__ import annotations
import hashlib, json, os, re, sys, time
from pathlib import Path
from collections import Counter

HERE=Path(__file__).resolve().parent; ROOT=HERE.parents[1]
OUT=HERE/"evidence"/"final-ui4"/"readme-final-audit.json"
README=ROOT/"README.md"; REPORT=ROOT/"docs"/"verification-v2.md"
text=README.read_text(encoding="utf-8"); lines=text.splitlines(); raw=README.read_bytes()
EXPECTED_SHA="8f725a62f69af432b9c647130725d3b1a2a257d79f5dd763b1117b78e9c9f1a7"
checks=[]; notes=[]
def add(name,ok,detail=""):
    checks.append({"name":name,"ok":bool(ok),"detail":str(detail)[:1000]})
def sha(p): return hashlib.sha256(Path(p).read_bytes()).hexdigest()
def file_lines(p): return Path(p).read_text(encoding="utf-8").splitlines()

ev={"harness":"tests/v2/verify_final_readme.py","time_local":time.strftime("%Y-%m-%d %H:%M:%S"),"readme":{"bytes":len(raw),"sha256":sha(README),"lines":len(lines),"mtime":time.strftime("%Y-%m-%d %H:%M:%S",time.localtime(README.stat().st_mtime))}}
add("README_identity_sha8f725_150548B_892lines",sha(README)==EXPECTED_SHA and len(raw)==150548 and len(lines)==892,ev["readme"])
# Final artifact hashes + sizes on disk appear verbatim in README
artifacts=[
 ("dist/WinWebDAV.exe","a2704bd79c0a5fc93d021fe8452b8644f785e54993eed7ad7c4a2b7bc3b22039","3,103,232"),
 ("dist/winwebdav-cli.exe","f064eea7f5cdb63416005026c9e8b7d9b8827175c6cd50f6957b972274fc8716","2,791,424"),
 ("dist/WinWebDAV-Setup.exe","baf4d56ac6280caabadb4c32607f8d16bed0b73b54b6f57c4b88e3d8b0e39fa6","4,605,077"),
 ("vendor/winfsp/winfsp-2.2.26323.msi","36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19","2,220,032"),
 ("vendor/winfsp/LICENSE.txt","68ae2fa9d8e6110ebdc9a236beecf118e279f8a26530daf09c9e682c231f7879","36,658"),
 ("LICENSE","a48be30e353c5f93fb1bd21c0b3f4dc7499e9875b78c61f5d02c011e00781436","1,086"),
 ("installer/assets/THIRD-PARTY-NOTICES.txt","da2273c998635ebed7bd878579e606bfb72424350f70863abfde104304871fa9","25,510"),
 ("installer/assets/INSTALL.md","11d8235a6478d806f930ff66f77b65ad84c11a4360a4fc06d3fc76b7756f267c","29,726"),
 ("installer/payload-lock.json","6c2d2aceab7b52d9b972def4da9e17ec2438cd9341cf86050bb2a08608c0c788",""),
]
ev["artifacts"]={}
for rel,h,size in artifacts:
    actual=sha(ROOT/rel); b=(ROOT/rel).stat().st_size
    ev["artifacts"][rel]={"actual_sha256":actual,"bytes":b,"sha_in_readme":h in text,"size_text_in_readme":(size in text if size else True)}
    add("disk_and_readme_"+rel,actual==h and h in text and (not size or (size in text and int(size.replace(",",""))==b)),ev["artifacts"][rel])
# License/structure required statements
required=[
 "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos","https://github.com/winfsp/winfsp","https://github.com/qfmc7040/Win-webdav","https://github.com/qfmc7040","https://github.com/SnowflakePowered/winfsp-rs",
 "GPLv3 + FLOSS","LGPL-3.0-only","winfsp-sys","winfsp 0.13.3+winfsp-2.1","0.12.2+winfsp-2.1","不能将整个二进制描述为仅 MIT","不能称仅 MIT","不代表二进制仅 MIT","不是“全部 MIT/仅 MIT”","本项目 WinWebDAV 自有源码（MIT）","WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。","WinFsp 是独立的第三方组件；完整许可证与第三方声明见安装目录。","不构成法律意见","BLK-01","BLK-03","THIRD-PARTY-NOTICES.txt","Inno Setup","Rust 依赖","对应源码","重链接",
]
ev["required_phrase_counts"]={s:text.count(s) for s in required}
for s in required: add("required_phrase_"+s[:40],text.count(s)>=1,text.count(s))
# Four page topic coverage and navigation names
sections=["## 1. 项目简介与 v2 功能","## 2. 系统要求与运行前提","## 3. 交付产物与冻结哈希","## 4. 安装、升级与卸载","## 5. GUI 快速开始（四页主题界面）","## 6. 挂载模式","## 7. 容量策略 2A","### 7.1 最终实现的严格解析与 D2/M1 修复","## 8. 托盘、关闭弹窗、记住选择与恢复","## 9. 开机自启与 5C 自动重挂","## 10. CLI v2 用法","## 11. 从源码构建与测试","## 12. 本地状态文件与安全边界","## 13. 已知限制与未验证项","## 14. 故障排查","## 15. 许可与第三方声明","## 16. 验证证据、复现与目录结构","## 17. 历史 v1 文档与契约索引"]
for s in sections: add("section_"+s[:46],s in text)
for s in ["首页","挂载","设置","关于","连接 WebDAV","切换到此盘（资源管理器）","刷新","断开","默认挂载方式","开机自启","关闭按钮行为","项目仓库","作者 GitHub 主页","winfsp-rs 上游","内嵌完整"]:
    add("four_page_topic_"+s,text.count(s)>=1,text.count(s))
# Counts + history labeling
for token in ["246 passed / 0 failed","**105**","**24**","**80**","fs 37","93 checks PASS","8/8","6/6","49/49 PASS","73/73 PASS","17 PASS / 1 BLOCKED","230","226","96"]:
    add("count_or_history_token_"+token,text.count(token)>=1,text.count(token))
for token in ["f914478f","d33a1743","2876a993","811fb71c","纯 PASS 13","PASS（受限）16","FAIL 0"]:
    add("historical_or_prior_count_present_"+token,text.count(token)>=1,text.count(token))
# Risk/unverified disclosure (final wording)
risks=["不是“全部通过”","t9-S4","最终源码已修复","M1","D2","被工具自动审查拒绝","经 WebClient 盘符读写内容、真实授权服务 WebClient 读写未验证","真实 WinFsp 成功自动重挂端到端","Known 仅合成受控夹具/单测验证","未做 Authenticode 代码签名","尚未实际公开交付","不能视为已履行 LGPLv3 义务","未用真实选中驱动器数据","未实际点击关于页外部链接","未人工逐像素审美评审","无法做真实值字面匹配","不得把本 README 当作“全部 AC 通过”的证明","最终发布结论由谁给出","最终 <code>a270…/f064…</code> 未重跑真实服务","未真实执行 msiexec"]
for s in risks: add("risk_keyword_"+s[:38],s in text,s in text)
# Link and fence integrity
link_rx=re.compile(r"\[([^\]]+)\]\(([^)\s]+)\)"); links=[]; broken=[]
for m in link_rx.finditer(text):
    target=m.group(2)
    if target.startswith(("http://","https://","#","mailto:")): continue
    path=target.split("#",1)[0]
    if not path: continue
    links.append(target)
    if not (ROOT/path).exists(): broken.append({"line":text.count("\n",0,m.start())+1,"target":target})
add("all_relative_markdown_links_resolve",not broken,{"count":len(links),"broken":broken})
img_count=len(re.findall(r"!\[[^\]]*\]\(([^)]+)\)",text)); add("embedded_screenshot_images_exist_count5",img_count==5 and all((ROOT/p).exists() for p in re.findall(r"!\[[^\]]*\]\(([^)]+)\)",text)),img_count)
fences=[i+1 for i,l in enumerate(lines) if l.lstrip().startswith("~~~")]
add("tilde_fences_even",len(fences)%2==0,{"count":len(fences),"lines":fences})
# Attribution notes: README was frozen before t9-S4 landed; it attributes some verifier S4 work to S3, and says S4 not yet on disk.
if "verifier t9-S3 已记录四页候选独立 105" in text or "verifier t9-S3 在最终源码树独立实跑" in text:
    notes.append({"id":"D3-attribution","severity":"low","where":"README §13.2 lines 667/669","problem":"README attributes verifier final-tree gates / four-page a270 independent105 results to t9-S3; original §15 S3 was appended 14:16 before a270 frozen (14:43) and did not contain four-page results. Those verifier runs were actually performed and are recorded in t9-S4 §16.","effect":"Attribution/version label only; facts themselves independently confirmed in t9-S4. No product defect."})
if "t9-S4 尚未落盘" in text or "t9-S4/t11 尚待完成" in text:
    notes.append({"id":"D4-pre-S4-freeze","severity":"info","where":"README header lines10 and §13.2 line663","problem":"README was frozen before t9-S4 was appended, so it says verifier final binding not yet on disk.","effect":"Expected temporal snapshot; t9-S4 appendix closes verifier-side gap; t11 remains."})
ev["notes"]=notes; ev["checks"]=checks; ev["failed"]=[c for c in checks if not c["ok"]]; ev["checks_total"]=len(checks); ev["result"]="PASS" if not ev["failed"] else "FAIL"
OUT.parent.mkdir(parents=True,exist_ok=True); OUT.write_text(json.dumps(ev,ensure_ascii=False,indent=2)+"\n",encoding="utf-8")
print("README",ev["readme"]); print("checks",len(checks),"failed",len(ev["failed"]))
for c in ev["failed"]: print(" FAIL",c)
print("relative links",len(links),"broken",broken,"images",img_count,"fences",len(fences)); print("notes",[(n["id"],n["where"]) for n in notes]); print("RESULT",ev["result"])
