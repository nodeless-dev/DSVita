#!/usr/bin/env python3
"""Build a self-contained DS test for DSVita's direct boot path."""
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

def build(output):
    rom = bytearray(128 * 1024)
    rom[:16] = b"DSVITA TEST " + b"DSVT"
    with tempfile.TemporaryDirectory() as temp:
        for n, cpu, addr, offset, header in [(9, "arm946e-s", 0x02000000, 0x4000, 0x20),
                                              (7, "arm7tdmi", 0x03800000, 0x8000, 0x30)]:
            obj = Path(temp) / "main.o"
            binary = Path(temp) / "main.bin"
            source = Path(__file__).with_name(f"arm{n}.s")
            subprocess.run(["clang-21", "--target=arm-none-eabi", f"-mcpu={cpu}",
                            "-c", source, "-o", obj], check=True)
            subprocess.run(["ld.lld-21", "--oformat=binary", f"-Ttext={addr}",
                            obj, "-o", binary], check=True)
            code = binary.read_bytes()
            rom[offset:offset+len(code)] = code
            struct.pack_into("<4I", rom, header, offset, addr, addr, len(code))
    struct.pack_into("<II", rom, 0x80, len(rom), 0x4000)
    Path(output).write_bytes(rom)

if __name__ == "__main__":
    build(sys.argv[1])
