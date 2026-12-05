"""List direct x64 imports from the locally built synthetic kit, without loading it."""
import argparse
import struct
from pathlib import Path


def imports(path):
    data = path.read_bytes()
    if not 64 <= len(data) <= 64 * 1024**2 or data[:2] != b"MZ":
        raise ValueError("invalid DOS header")
    u16 = lambda i: struct.unpack_from("<H", data, i)[0]
    u32 = lambda i: struct.unpack_from("<I", data, i)[0]
    pe = u32(60)
    if data[pe:pe+4] != b"PE\0\0" or u16(pe+4) != 0x8664 or u16(pe+24) != 0x20b:
        raise ValueError("expected Windows x64 PE")
    sections = u16(pe+6)
    size_opt = u16(pe+20)
    if not 1 <= sections <= 64 or size_opt < 224 or u32(pe+24+108) < 14:
        raise ValueError("invalid section table")
    table = pe+24+size_opt

    def offset(rva, size=1):
        for i in range(sections):
            row = table+i*40
            v, count, off = u32(row+12), u32(row+16), u32(row+20)
            j = rva-v
            if 0 <= j <= count-size and off+j+size <= len(data):
                return off+j
        raise ValueError("RVA not backed by file bytes")

    def read_names(rva, count, stride, name_index):
        if rva == 0:
            return []
        names = []
        for i in range(min(count//stride, 1024)):
            off = offset(rva+i*stride, stride)
            if data[off:off+stride] == bytes(stride):
                return sorted(set(names))
            name = offset(u32(off+name_index))
            end = data.find(b"\0", name, name+260)
            if end < 0:
                raise ValueError("unterminated library name")
            dll = data[name:end].decode("ascii").lower()
            if not dll.endswith(".dll") or not all(c.isascii() and (c.isalnum() or c in ".-_") for c in dll):
                raise ValueError("invalid library name")
            names.append(dll)
        raise ValueError("unterminated import table")

    directory = pe+24+112
    regular = read_names(u32(directory+8), u32(directory+12), 20, 12)
    delay = u32(directory+13*8)
    return regular, bool(delay)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kit", type=Path)
    args = parser.parse_args()
    for name in ("pseudocraft-lpac-bootstrap.exe", "pseudocraft-lpac-bootstrap-exit.exe",
                 "pseudocraft-windows-sandbox-probe.exe",
                 "pseudocraft-pdfium-worker.exe", "pdfium.dll"):
        libs, delay = imports(args.kit / name)
        print(f"{name}: {','.join(libs)}; delay_imports={int(delay)}")
        if name.startswith("pseudocraft-lpac-bootstrap") and (libs != ["kernel32.dll"] or delay):
            raise SystemExit("bootstrap is not Kernel32-only")


if __name__ == "__main__":
    main()
