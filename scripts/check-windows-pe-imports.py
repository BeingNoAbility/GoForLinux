#!/usr/bin/env python3
"""PE32/PE32+ import-table regression gate for Windows release binaries (Article V).

Ensures shipped Windows executables (`goforlinux-desktop.exe`, `gfl.exe`) never dynamically
depend on non-inbox runtimes such as `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`, `MSVCP140.dll`,
or MinGW runtime DLLs that are absent on clean consumer Windows 10/11 installations.

Pure Python 3 stdlib (works identically on Windows, Linux, and macOS).
"""

from __future__ import annotations

import pathlib
import struct
import sys

FORBIDDEN_PREFIXES = (
    "vcruntime140",
    "msvcp140",
    "concrt140",
    "vcomp140",
    "ucrtbased",
    "libgcc_s",
    "libwinpthread",
    "libstdc++",
)


def parse_pe_imports(path: pathlib.Path) -> list[str]:
    data = path.read_bytes()
    if len(data) < 0x40 or data[:2] != b"MZ":
        raise ValueError(f"{path}: not a valid PE file (missing MZ header)")
    pe_off = struct.unpack_from("<I", data, 0x3C)[0]
    if pe_off + 24 > len(data) or data[pe_off : pe_off + 4] != b"PE\x00\x00":
        raise ValueError(f"{path}: invalid PE signature at 0x{pe_off:x}")

    num_sections = struct.unpack_from("<H", data, pe_off + 6)[0]
    opt_hdr_size = struct.unpack_from("<H", data, pe_off + 20)[0]
    opt_off = pe_off + 24
    magic = struct.unpack_from("<H", data, opt_off)[0]
    if magic == 0x20B:  # PE32+
        data_dir_off = opt_off + 112
    elif magic == 0x10B:  # PE32
        data_dir_off = opt_off + 96
    else:
        raise ValueError(f"{path}: unknown PE optional header magic 0x{magic:x}")

    # Import Table is DataDirectory[1] (offset +8 from data_dir_off)
    import_rva, import_size = struct.unpack_from("<II", data, data_dir_off + 8)
    if import_rva == 0 or import_size == 0:
        return []

    sec_off = opt_off + opt_hdr_size
    sections: list[tuple[int, int, int, int]] = []
    for idx in range(num_sections):
        off = sec_off + idx * 40
        vsize, va, rsize, rptr = struct.unpack_from("<IIII", data, off + 8)
        sections.append((va, max(vsize, rsize), rptr, rsize))

    def rva_to_offset(rva: int) -> int:
        for va, span, rptr, rsize in sections:
            if va <= rva < va + span:
                delta = rva - va
                if delta >= rsize:
                    break
                return rptr + delta
        raise ValueError(f"{path}: RVA 0x{rva:x} not mapped in any PE section")

    dlls: list[str] = []
    cur = rva_to_offset(import_rva)
    while cur + 20 <= len(data):
        orig_first_thunk, _ts, _fwd, name_rva, first_thunk = struct.unpack_from("<IIIII", data, cur)
        if orig_first_thunk == 0 and name_rva == 0 and first_thunk == 0:
            break
        if name_rva != 0:
            name_off = rva_to_offset(name_rva)
            end = data.find(b"\x00", name_off)
            if end != -1:
                dlls.append(data[name_off:end].decode("ascii", errors="replace"))
        cur += 20
    return dlls


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print("Usage: check-windows-pe-imports.py <pe-binary> [<pe-binary>...]", file=sys.stderr)
        return 2

    failures: list[str] = []
    for raw_path in argv[1:]:
        p = pathlib.Path(raw_path)
        if not p.is_file():
            failures.append(f"Missing Windows PE binary: {p}")
            continue
        try:
            imports = parse_pe_imports(p)
        except Exception as exc:
            failures.append(str(exc))
            continue

        bad = [
            dll
            for dll in imports
            if dll.lower().startswith(FORBIDDEN_PREFIXES)
        ]
        if bad:
            failures.append(
                f"{p} dynamically imports forbidden non-inbox runtime DLL(s): {', '.join(bad)} "
                f"(enable `-C target-feature=+crt-static` for x86_64-pc-windows-msvc)"
            )
        else:
            print(f"[PASS] {p.name}: {len(imports)} inbox Windows DLL imports, 0 forbidden runtime DLLs")

    if failures:
        print("WINDOWS PE IMPORT GATE FAILED:", file=sys.stderr)
        for msg in failures:
            print(f"  - {msg}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
