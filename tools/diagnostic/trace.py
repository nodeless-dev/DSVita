#!/usr/bin/env python3
"""Compare interpreter and JIT traces of the direct-boot diagnostic on ARM32 Linux."""
import contextlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

import build

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from trace_diff import read_inst

TARGET = "thumbv7neon-unknown-linux-gnueabihf"
COUNT = 2000


@contextlib.contextmanager
def isolated(path, threshold):
    """Use HEAD and the submodules already initialized in the calling tree."""
    git = ["git", "-C", ROOT]
    subprocess.run(git + ["worktree", "add", "--detach", path, "HEAD"], check=True)
    try:
        modules = subprocess.check_output(git + ["config", "-f", ".gitmodules", "--get-regexp", r"\.path$"], text=True)
        for line in modules.splitlines():
            module = line.split(maxsplit=1)[1]
            link = path / module
            if link.exists():
                link.rmdir()
            link.symlink_to(ROOT / module, target_is_directory=True)
        source = path / "src/jit/interpreter/mod.rs"
        text = source.read_text()
        default = "pub const INTERP_THRESHOLD: u8 = 100;"
        if text.count(default) != 1:
            raise RuntimeError("Review INTERP_THRESHOLD before updating the trace gate")
        source.write_text(text.replace(default, f"pub const INTERP_THRESHOLD: u8 = {threshold};"))
        yield
    finally:
        subprocess.run(git + ["worktree", "remove", "--force", path], check=True)


def capture(binary, rom, mode, trace):
    env = dict(os.environ, SDL_AUDIODRIVER="dummy", LIBGL_ALWAYS_SOFTWARE="1",
               DSVITA_INST_LOG_MAX=str(COUNT), DSVITA_INST_LOG_TEXT="0")
    command = ["qemu-arm", "-L", env["DSVITA_SYSROOT"], binary,
               rom, "-a", "-e", str(mode), "--inst-log", trace]
    # The diagnostic loops forever. Stop the debug process once the logger has
    # closed a complete recording. A clean shutdown is tested separately.
    with subprocess.Popen(command, cwd=rom.parent, env=env, stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL) as process:
        try:
            end = time.monotonic() + 120
            while time.monotonic() < end:
                if process.poll() is not None:
                    raise RuntimeError(f"Boot failed on {trace.name}, exit {process.returncode}")
                time.sleep(0.2)
                if trace.exists():
                    with trace.open("rb") as stream:
                        prev = [None, None]
                        records = list(iter(lambda: read_inst(stream, prev), None))
                    if len(records) == COUNT:
                        break
            else:
                raise TimeoutError(f"Incomplete instruction log: {trace.name}")
        finally:
            if process.poll() is None:
                process.kill()
    arm9 = [r for r in records if r[0] == 0]
    if not arm9 or arm9[-1][5][10] != 0x51:
        raise RuntimeError(f"WRAM failure in {trace.name}")
    print(f"{trace.name}: {len(arm9)} ARM9 records, WRAM passed", flush=True)
    return arm9


def main():
    target_dir = (ROOT / "target").resolve()
    with tempfile.TemporaryDirectory(prefix="dsvita-trace-") as temp:
        base = Path(temp)
        rom = base / "DSVita-test.nds"
        build.build(rom)
        reference = {}
        for label, threshold in [("interpreter", 255), ("jit", 0)]:
            work = base / label
            with isolated(work, threshold):
                subprocess.run(["cargo", "build", "--locked", "--target", TARGET,
                                "--target-dir", target_dir], cwd=work, check=True)
                for mode in range(3):
                    trace = base / f"{label}-{mode}.ilog"
                    records = capture(target_dir / TARGET / "debug/dsvita", rom, mode, trace)
                    if label == "interpreter":
                        reference[mode] = records
                    else:
                        # ARM7 interleaving affects how many ARM9 records fit in
                        # the budget. Compare the entire common ARM9 prefix.
                        for i, (a, b) in enumerate(zip(reference[mode], records)):
                            if a != b:
                                raise RuntimeError(f"ARM9 divergence mode {mode} #{i}: {a} vs {b}")
                        print(f"mode {mode}: {min(len(records), len(reference[mode]))} matching ARM9 instructions")


if __name__ == "__main__":
    main()
