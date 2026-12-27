#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Independent PE audit for WinWebDAV v2 deliverables (STATIC, read-only).

Parses PE32/PE32+ headers, the regular import table and the delay-load import
table using only the Python standard library. Emits JSON. No files are modified.
"""
from __future__ import annotations
import hashlib
import json
import struct
import sys
from pathlib import Path

FORBIDDEN_STATIC_CRT = (
    "vcruntime140", "vcruntime140_1", "msvcp140", "ucrtbase", "concrt140",
    "vccorlib140", "api-ms-win-crt-", "msvcr", "mfc140",
)


class PE:
    def __init__(self, data: bytes):
        self.d = data
        if data[:2] != b"MZ":
            raise ValueError("not MZ")
        self.pe_off = struct.unpack_from("<I", data, 0x3C)[0]
        if data[self.pe_off:self.pe_off + 4] != b"PE\0\0":
            raise ValueError("not PE")
        coff = self.pe_off + 4
        (self.machine, self.nsec, self.timestamp, _, _, self.opt_size,
         self.characteristics) = struct.unpack_from("<HHIIIHH", data, coff)
        self.opt = coff + 20
        self.magic = struct.unpack_from("<H", data, self.opt)[0]
        if self.magic not in (0x10B, 0x20B):
            raise ValueError("bad optional magic")
        self.subsystem = struct.unpack_from("<H", data, self.opt + 68)[0]
        self.dll_chars = struct.unpack_from("<H", data, self.opt + 70)[0]
        dd_off = self.opt + (112 if self.magic == 0x20B else 96)
        self.datadir = [struct.unpack_from("<II", data, dd_off + i * 8) for i in range(16)]
        sec = self.opt + self.opt_size
        self.sections = []
        for i in range(self.nsec):
            b = sec + i * 40
            name = data[b:b + 8].rstrip(b"\0").decode("ascii", "replace")
            vsize, vaddr, rsize, rptr = struct.unpack_from("<IIII", data, b + 8)
            self.sections.append((name, vsize, vaddr, rsize, rptr))

    def rva_to_off(self, rva: int) -> int:
        for _, vsize, vaddr, rsize, rptr in self.sections:
            if vaddr <= rva < vaddr + max(vsize, rsize):
                return rptr + (rva - vaddr)
        raise ValueError("RVA not mapped: 0x%x" % rva)

    def cstr(self, rva: int) -> str:
        off = self.rva_to_off(rva)
        end = self.d.index(b"\0", off)
        return self.d[off:end].decode("ascii", "replace")

    def imports(self, delay: bool = False):
        idx = 13 if delay else 1
        rva, size = self.datadir[idx]
        if not rva or not size:
            return []
        off = self.rva_to_off(rva)
        out = []
        step = 32 if delay else 20
        while True:
            raw = self.d[off:off + step]
            if len(raw) < step or raw == b"\0" * step:
                break
            if delay:
                attrs, name_rva = struct.unpack_from("<II", raw, 0)
                if not (attrs & 1):
                    # Old-style VA-based descriptor: convert VA to RVA using image base.
                    base = struct.unpack_from("<Q" if self.magic == 0x20B else "<I", self.d, self.opt + (24 if self.magic == 0x20B else 28))[0]
                    name_rva = name_rva - base if name_rva >= base else name_rva
            else:
                name_rva = struct.unpack_from("<I", raw, 12)[0]
            name = self.cstr(name_rva)
            out.append(name)
            off += step
        return out


def audit(path: Path):
    data = path.read_bytes()
    pe = PE(data)
    regular = pe.imports(False)
    delayed = pe.imports(True)
    low = [x.lower() for x in regular]
    crt_hits = sorted({dll for dll in regular if any(tok in dll.lower() for tok in FORBIDDEN_STATIC_CRT)})
    return {
        "path": str(path),
        "bytes": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        "machine": "0x%04x" % pe.machine,
        "is_x64": pe.machine == 0x8664,
        "is_pe32plus": pe.magic == 0x20B,
        "subsystem": pe.subsystem,
        "subsystem_name": {2: "WINDOWS_GUI", 3: "WINDOWS_CUI"}.get(pe.subsystem, str(pe.subsystem)),
        "is_dll": bool(pe.dll_chars & 0x2000),
        "regular_imports": regular,
        "delay_imports": delayed,
        "winfsp_in_regular_imports": any("winfsp" in x for x in low),
        "winfsp_in_delay_imports": any("winfsp" in x.lower() for x in delayed),
        "dynamic_crt_imports": crt_hits,
        "regular_import_count": len(regular),
        "delay_import_count": len(delayed),
    }


def main(argv):
    if len(argv) < 2:
        print("usage: pe_audit.py <exe> [<exe> ...]", file=sys.stderr)
        return 2
    print(json.dumps([audit(Path(p)) for p in argv[1:]], ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
