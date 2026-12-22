#!/usr/bin/env python3
"""Check emulated timing, display, SPU, shutdown and state compatibility under Xvfb."""
import os
from pathlib import Path
import re
import socket
import struct
import subprocess
import tempfile
import time

import build

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/thumbv7neon-unknown-linux-gnueabihf/release-debug/dsvita"


def boot(directory, rom, mode, state=None):
    directory.mkdir()
    game = directory / rom.name
    game.write_bytes(rom.read_bytes())
    with socket.socket() as reserve:
        reserve.bind(("127.0.0.1", 0))
        port = reserve.getsockname()[1]
    audio = directory / "audio.raw"
    frame = directory / "frame_3.rgba"
    save = directory / "savestates/DSVita-test-1.sav"
    log = directory / "boot.log"
    env = dict(os.environ, SDL_AUDIODRIVER="dummy", LIBGL_ALWAYS_SOFTWARE="1",
               DSVITA_DBG_PORT=str(port), DSVITA_AUDIO_DUMP=str(audio),
               DSVITA_FRAME_DUMP="3", DSVITA_VBLANK_HASH="1,31")
    command = ["qemu-arm", "-L", env["DSVITA_SYSROOT"], BINARY, game, "-a", "-e", str(mode), "-f", "1"]
    if state:
        command.extend(["-s", state])
    with log.open("wb") as stream, subprocess.Popen(command, env=env, cwd=directory,
                                                     stdout=stream, stderr=stream) as process:
        def wait_until(ready):
            end = time.monotonic() + 120
            while not ready():
                if process.poll() is not None or time.monotonic() > end:
                    raise RuntimeError(log.read_text(errors="replace")[-2000:])
                time.sleep(0.1)

        try:
            wait_until(lambda: b"[dbg_port] listening" in log.read_bytes())
            with socket.create_connection(("127.0.0.1", port), timeout=5) as conn, conn.makefile("rb") as replies:
                def send(cmd):
                    conn.sendall(cmd + b"\n")
                    assert replies.readline() == b"ok\n"
                if not state:
                    send(b"savestate")
                    wait_until(save.exists)
                wait_until(lambda: frame.exists() and b"VBLANKHASH#31 " in log.read_bytes())
                send(b"quit")
            assert process.wait(timeout=15) == 0
        finally:
            if process.poll() is None:
                process.kill()

    text = log.read_text(errors="replace")
    ticks = [int(value) for value in re.findall(r"VBLANKHASH#\d+ .* due=(\d+)", text)]
    assert len(ticks) == 2 and ticks[1] - ticks[0] == 30 * 355 * 6 * 263, ticks
    assert frame.read_bytes().count(bytes([0, 255, 0, 255])) > 100000
    samples = list(struct.iter_unpack("<hh4x", audio.read_bytes()))
    assert len(samples) > 14000
    if mode == 2:
        assert set(samples) == {(0, 0)}
    else:
        assert set(samples) == {(-2048, -2048), (2047, 2047)}
        edges = sum(a != b for a, b in zip(samples, samples[1:]))
        hz = edges * 32768 / (2 * len(samples))
        assert 435 < hz < 445, hz
    if state:
        expected = "Failed to load savestate" if state.suffix == ".bad" else "Savestate loaded, continuing"
        assert expected in text, text[-1500:]
    print(f"{directory.name}: timing, display, sound and clean exit OK", flush=True)
    return save


def main():
    with tempfile.TemporaryDirectory(prefix="dsvita-live-") as temp:
        base = Path(temp)
        rom = base / "DSVita-test.nds"
        build.build(rom)
        state = boot(base / "accurate", rom, 0)
        boot(base / "reload", rom, 0, state)
        data = bytearray(state.read_bytes())
        assert data[:6] == b"DSVS\x04\x00"
        # v3 uses the same payload without the ROM id and checksum.
        offset = 11 + int.from_bytes(data[7:11], "little")
        legacy = state.with_suffix(".v3")
        legacy.write_bytes(data[:4] + b"\x03\x00" + data[6:offset] + data[offset+4:-4])
        boot(base / "legacy", rom, 0, legacy)
        data[-7] ^= 1
        bad = state.with_suffix(".bad")
        bad.write_bytes(data)
        boot(base / "corrupt", rom, 0, bad)
        boot(base / "soundhle", rom, 1)
        boot(base / "hle", rom, 2)


if __name__ == "__main__":
    main()
