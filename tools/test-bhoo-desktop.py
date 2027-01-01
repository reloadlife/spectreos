#!/usr/bin/env python3
"""Run Bhoo's window smoke test on X11 (Linux, in its own Xvfb) or on Windows.

Builds the examples with the `desktop` feature, checks the pixels they draw, and checks that an
endless animation does not draw more often than a display can show and an untouched window rests.

Requires cargo and a font (see BHOO_FONT). On Linux also Xvfb and an EGL/GLES implementation. On
Windows, set BHOO_ANGLE to a folder with libEGL.dll and libGLESv2.dll to draw with ANGLE, which
also works without a graphics card. Uses only Python's standard library and does not alter the
desktop session.
"""
import contextlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

TOOLS = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("bhoo_wayland", TOOLS / "test-bhoo-wayland.py")
wayland = importlib.util.module_from_spec(spec)
spec.loader.exec_module(wayland)
CRATE, EXAMPLES, check_capture = wayland.CRATE, wayland.EXAMPLES, wayland.check_capture
WINDOWS = sys.platform == "win32"


def build():
    """Build each example once and return where cargo put it."""
    names = dict.fromkeys(name for name, _ in EXAMPLES)
    command = ["cargo", "build", "--locked", "--features", "desktop", "--message-format=json"]
    command += [part for name in names for part in ("--example", name)]
    output = subprocess.run(command, cwd=CRATE, check=True, stdout=subprocess.PIPE, text=True)
    programs = {}
    for line in output.stdout.splitlines():
        message = json.loads(line)
        if message.get("executable") and message["target"]["name"] in names:
            programs[message["target"]["name"]] = Path(message["executable"])
    return programs


@contextlib.contextmanager
def display():
    """An X server of our own on Linux, and the running desktop on Windows."""
    if WINDOWS:
        yield {}
        return
    if not shutil.which("Xvfb"):
        raise SystemExit("Xvfb is required for this smoke test")
    read, write = os.pipe()
    server = subprocess.Popen(
        ["Xvfb", "-displayfd", str(write), "-screen", "0", "2000x1600x24", "-nolisten", "tcp"],
        pass_fds=[write], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    os.close(write)
    try:
        with os.fdopen(read) as number:
            name = number.readline().strip()
        if not name:
            raise RuntimeError("Xvfb did not start")
        yield {"DISPLAY": f":{name}", "LIBGL_ALWAYS_SOFTWARE": "1"}
    finally:
        server.terminate()
        try:
            server.wait(timeout=5)
        except subprocess.TimeoutExpired:
            server.kill()
            server.wait()


def check_pace(program, env, folder):
    """An animation that always wants another frame must still keep to the display's rate."""
    trace = folder / "trace.json"
    script = folder / "script.txt"
    script.write_text("0 tag animation\n2.0 exit\n")
    env = dict(env, BHOO_PROFILE=str(trace), BHOO_INPUT_SCRIPT=str(script), BHOO_ENDLESS="1")
    subprocess.run([program], env=env, check=True, timeout=60)
    starts = [frame["ds"] for frame in json.loads(trace.read_text())["frames"]]
    starts = [at for at in starts if at >= starts[0] + 500_000_000]
    rate = (len(starts) - 1) / ((starts[-1] - starts[0]) / 1e9)
    # Displays here run at 60 Hz. The limit leaves room for the head start each frame gets.
    assert 2 < rate < 75, f"An endless animation drew {rate:.0f} frames per second"
    print(f"PASS: an endless animation draws {rate:.0f} frames per second")


def cpu_seconds(process):
    """Processor time a running program has used, in the program and in the system for it."""
    if not WINDOWS:
        fields = Path(f"/proc/{process.pid}/stat").read_text().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
    import ctypes
    from ctypes import wintypes
    created, exited, kernel, user = (wintypes.FILETIME() for _ in range(4))
    if not ctypes.windll.kernel32.GetProcessTimes(
            wintypes.HANDLE(int(process._handle)), *map(ctypes.byref, (created, exited, kernel, user))):
        raise ctypes.WinError()
    return sum((time.dwHighDateTime << 32) + time.dwLowDateTime for time in (kernel, user)) / 1e7


def check_idle(program, env):
    """A window that nobody touches must use next to no processor time."""
    process = subprocess.Popen([program], env=env)
    try:
        time.sleep(3)
        before = cpu_seconds(process)
        time.sleep(5)
        assert process.poll() is None, "The window closed by itself"
        share = (cpu_seconds(process) - before) / 5
    finally:
        process.kill()
        process.wait()
    assert share < 0.02, f"An untouched window used {share:.1%} of a processor"
    print(f"PASS: an untouched window uses {share:.1%} of a processor")


def main():
    programs = build()
    backend = "Windows" if WINDOWS else "X11 + GLES"
    angle = os.environ.get("BHOO_ANGLE")
    if WINDOWS and angle:
        backend = "Windows + ANGLE"
        for folder in {program.parent for program in programs.values()}:
            for name in ("libEGL.dll", "libGLESv2.dll"):
                shutil.copy2(Path(angle) / name, folder / name)
    with display() as server, tempfile.TemporaryDirectory(prefix="bhoo-desktop-") as directory:
        folder = Path(directory)
        capture = folder / "frame.ppm"
        env = dict(os.environ, **server)
        env.pop("WAYLAND_DISPLAY", None)
        env.pop("WAYLAND_SOCKET", None)
        # A Windows desktop has one scale for every program.
        for scale in (1,) if WINDOWS else (1, 2):
            scaled = dict(env, BHOO_CAPTURE=str(capture), WINIT_X11_SCALE_FACTOR=str(scale))
            for example, extra in EXAMPLES:
                capture.unlink(missing_ok=True)
                subprocess.run([programs[example], "--smoke-test", *extra],
                               env=scaled, check=True, timeout=60)
                check_capture(capture, scale, example, backend)
        check_pace(programs["launcher"], env, folder)
        check_idle(programs["launcher"], env)


if __name__ == "__main__":
    main()
