#!/usr/bin/env python3
"""Run Bhoo's window smoke test on X11 (Linux, in its own Xvfb) or on Windows.

Builds the examples with the `desktop` feature, checks the pixels they draw, and checks that an
endless animation does not draw more often than a display can show and an untouched window rests.
Then it types into text fields, with real keys, clicks and the system clipboard, switches the
system between light and dark, and answers a dialog for folders.

Requires cargo and a font (see BHOO_FONT). On Linux also Xvfb, xdotool, xclip, dbus-daemon, Python's
dbus and gi packages (python3-dbus and python3-gi), and an EGL/GLES implementation. On Windows, set BHOO_ANGLE to a folder with libEGL.dll and libGLESv2.dll to draw with ANGLE, which
also works without a graphics card. Uses only Python's standard library. On Windows it moves the
pointer, replaces the clipboard of the running desktop, and changes its light or dark mode for a
moment.
"""
import contextlib
import ctypes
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
    names = dict.fromkeys([*(name for name, _ in EXAMPLES), "text_edit", "desktop_basics", "file_list",
                           "packing_list"])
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
    for tool in ("xdotool", "xclip", "dbus-daemon"):
        if not shutil.which(tool):
            raise SystemExit(f"{tool} is required for this smoke test")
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


class Portal:
    """The services of a Linux desktop, on a bus of their own: see fake-desktop-portal.py."""

    def __init__(self, log):
        self.bus = subprocess.Popen(["dbus-daemon", "--session", "--nofork", "--print-address"],
                                    stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        self.env = {"DBUS_SESSION_BUS_ADDRESS": self.bus.stdout.readline().strip()}
        self.log = log
        with log.open("wb") as output:
            self.service = subprocess.Popen(
                [self.python(), TOOLS / "fake-desktop-portal.py", "1"],
                env=dict(os.environ, **self.env), stdin=subprocess.PIPE, stdout=output)
        wait_for(lambda: self.lines(), "the desktop portal")

    @staticmethod
    def python():
        """Python's D-Bus packages belong to the system's own Python, which may not be ours."""
        for name in (sys.executable, "/usr/bin/python3", "/usr/bin/python3.12"):
            found = shutil.which(name)
            if found and not subprocess.run([found, "-c", "import dbus, gi"],
                                            stderr=subprocess.DEVNULL).returncode:
                return found
        raise SystemExit("python3-dbus and python3-gi are required for this smoke test")

    def lines(self):
        return self.log.read_text(encoding="utf-8").splitlines()

    def say(self, command):
        self.service.stdin.write(f"{command}\n".encode())
        self.service.stdin.flush()

    def set_dark(self, dark):
        self.say(f"scheme {1 if dark else 2}")

    def dialog(self, number):
        """Wait until an app has asked for its first, second … dialog."""
        line = wait_for(lambda: self.lines()[number:], f"dialog {number}")[0]
        asked = json.loads(line)
        assert asked["directory"] and asked["parent"].startswith("x11:"), asked

    def choose(self, path):
        self.say(f"choose {path}")

    def cancel(self):
        self.say("cancel")

    def close(self):
        for process in (self.service, self.bus):
            process.kill()
            process.wait()


class WindowsShell:
    """The running Windows desktop's own setting and dialogs."""

    env = {}
    PLACE = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
    NAME = "AppsUseLightTheme"
    TITLE = "What fills this folder?"
    # The dialog's controls, and what to tell them.
    NAME_FIELD, OK, CANCEL = ("Edit", 1152, 1148), 1, 2
    SET_TEXT, GET_TEXT, CLICK = 0x0C, 0x0D, 0xF5

    def __init__(self):
        import winreg
        self.registry = winreg
        self.before = self.light()

    def light(self):
        with contextlib.suppress(FileNotFoundError):
            with self.registry.OpenKey(self.registry.HKEY_CURRENT_USER, self.PLACE) as key:
                return self.registry.QueryValueEx(key, self.NAME)[0]
        return 1

    def set_light(self, light):
        with self.registry.CreateKey(self.registry.HKEY_CURRENT_USER, self.PLACE) as key:
            self.registry.SetValueEx(key, self.NAME, 0, self.registry.REG_DWORD, light)
        every_window, setting_changed, unless_hung = 0xFFFF, 0x1A, 2
        ctypes.windll.user32.SendMessageTimeoutW(
            every_window, setting_changed, 0, ctypes.c_wchar_p("ImmersiveColorSet"), unless_hung,
            1000, None)

    def set_dark(self, dark):
        self.set_light(0 if dark else 1)

    def dialog(self, number):
        self.window = WindowsUser({}, self.TITLE).window
        wait_for(lambda: self.part(*self.NAME_FIELD) and self.part("Button", self.OK),
                 "the dialog's name field and buttons", self.describe)

    def parts(self):
        """Each visible control of the dialog: its handle, kind and number."""
        from ctypes import wintypes
        user, found = ctypes.windll.user32, []

        @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        def add(window, _):
            kind = ctypes.create_unicode_buffer(64)
            user.GetClassNameW(wintypes.HWND(window), kind, 64)
            if user.IsWindowVisible(wintypes.HWND(window)):
                found.append((window, kind.value, user.GetDlgCtrlID(wintypes.HWND(window))))
            return True

        user.EnumChildWindows(wintypes.HWND(self.window), add, 0)
        return found

    def part(self, kind, *numbers):
        return next((window for window, its_kind, number in self.parts()
                     if its_kind == kind and number in numbers), None)

    def tell(self, window, message, number=0, text=None):
        from ctypes import wintypes
        ctypes.windll.user32.SendMessageTimeoutW(
            wintypes.HWND(window), message, wintypes.WPARAM(number), text, 2, 5000, None)

    def describe(self):
        user = ctypes.windll.user32
        lines = []
        for window, kind, number in self.parts():
            text = ctypes.create_unicode_buffer(200)
            self.tell(window, self.GET_TEXT, 200, text)
            lines.append(f"{kind} {number} {text.value!r}")
        front = ctypes.create_unicode_buffer(200)
        user.GetWindowTextW(user.GetForegroundWindow(), front, 200)
        return f"In front: {front.value!r}. The dialog has:\n" + "\n".join(lines)

    def gone(self):
        wait_for(lambda: not ctypes.windll.user32.FindWindowW(None, self.TITLE), "the dialog to go",
                 self.describe)

    def choose(self, path):
        self.tell(self.part(*self.NAME_FIELD), self.SET_TEXT, text=ctypes.c_wchar_p(str(path)))
        self.tell(self.part("Button", self.OK), self.CLICK)
        self.gone()

    def cancel(self):
        self.tell(self.part("Button", self.CANCEL), self.CLICK)
        self.gone()

    def close(self):
        self.set_light(self.before)


@contextlib.contextmanager
def desktop(folder):
    """The system around the windows: its light or dark setting, and its dialogs."""
    system = WindowsShell() if WINDOWS else Portal(folder / "portal.txt")
    try:
        yield system
    finally:
        system.close()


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
    import winreg
    from ctypes import wintypes
    # Not GetProcessTimes: that counts whole clock ticks of 16 ms, for whoever runs when one comes.
    # Short work, such as drawing a caret, is then nothing or several times what it was.
    cycles = ctypes.c_uint64()
    if not ctypes.windll.kernel32.QueryProcessCycleTime(
            wintypes.HANDLE(int(process._handle)), ctypes.byref(cycles)):
        raise ctypes.WinError()
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,
                        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") as processor:
        return cycles.value / (winreg.QueryValueEx(processor, "~MHz")[0] * 1e6)


def check_meter():
    """The limits below mean something only if a busy program isn't measured as an idle one."""
    process = subprocess.Popen([sys.executable, "-c", "while True: pass"])
    try:
        time.sleep(0.5)
        before, start = cpu_seconds(process), time.monotonic()
        time.sleep(1)
        share = (cpu_seconds(process) - before) / (time.monotonic() - start)
    finally:
        process.kill()
        process.wait()
    assert share > 0.4, f"A program that never rests was measured at {share:.1%} of a processor"
    print(f"PASS: a program that never rests is measured at {share:.0%} of a processor")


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


class X11User:
    """Somebody at the keyboard and mouse of our own X server."""

    def __init__(self, env, title):
        self.env = env
        self.window = self.run("search", "--sync", "--name", title).split()[0]
        self.run("windowfocus", "--sync", self.window)

    def run(self, *arguments):
        return subprocess.run(["xdotool", *arguments], env=self.env, check=True, timeout=20,
                              stdout=subprocess.PIPE, text=True).stdout

    def click(self, x, y):
        self.run("mousemove", "--window", self.window, str(x), str(y), "click", "1")

    def type(self, text):
        self.run("type", "--delay", "15", text)

    # By its place on the keyboard: xdotool looks for it with other keys held too, and with the
    # keyboard data of Ubuntu 26.04 it presses Alt+F5.
    KEYS = {"F5": "71"}

    def press(self, *keys):
        self.run("key", "+".join(self.KEYS.get(key, key) for key in keys))

    def leave(self):
        """The keyboard goes to no window at all."""
        x11 = ctypes.CDLL("libX11.so.6")
        x11.XOpenDisplay.restype = ctypes.c_void_p
        x11.XSetInputFocus.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_ulong]
        x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
        display = x11.XOpenDisplay(self.env["DISPLAY"].encode())
        x11.XSetInputFocus(display, 0, 0, 0)
        x11.XCloseDisplay(display)

    def come_back(self):
        self.run("windowfocus", "--sync", self.window)

    def close(self):
        """What a window manager sends for the cross in the title bar."""
        class Message(ctypes.Structure):
            _fields_ = [("type", ctypes.c_int), ("serial", ctypes.c_ulong),
                        ("sent", ctypes.c_int), ("display", ctypes.c_void_p),
                        ("window", ctypes.c_ulong), ("kind", ctypes.c_ulong),
                        ("format", ctypes.c_int), ("data", ctypes.c_long * 5),
                        ("rest", ctypes.c_long * 24)]
        x11 = ctypes.CDLL("libX11.so.6")
        x11.XOpenDisplay.restype = ctypes.c_void_p
        x11.XInternAtom.restype = ctypes.c_ulong
        x11.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
        x11.XSendEvent.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_long,
                                   ctypes.POINTER(Message)]
        x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
        display = x11.XOpenDisplay(self.env["DISPLAY"].encode())
        window = int(self.window)
        message = Message(type=33, window=window, format=32,
                          kind=x11.XInternAtom(display, b"WM_PROTOCOLS", 0))
        message.data[0] = x11.XInternAtom(display, b"WM_DELETE_WINDOW", 0)
        x11.XSendEvent(display, window, 0, 0, ctypes.byref(message))
        x11.XCloseDisplay(display)

    def copied(self):
        result = subprocess.run(["xclip", "-o", "-selection", "clipboard"], env=self.env,
                                timeout=10, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        return result.stdout.decode()

    def copy(self, text):
        # xclip stays behind to hand the text out, so it must not hold on to our output.
        subprocess.run(["xclip", "-i", "-selection", "clipboard"], env=self.env, check=True,
                       timeout=10, input=text.encode(), stdout=subprocess.DEVNULL,
                       stderr=subprocess.DEVNULL)


class WindowsUser:
    """Somebody at the keyboard and mouse of the running Windows desktop."""

    KEYS = {"ctrl": 0x11, "shift": 0x10, "Return": 0x0D, "Left": 0x25, "End": 0x23,
            "Home": 0x24, "Escape": 0x1B, "BackSpace": 0x08, "Tab": 0x09, "space": 0x20, "Down": 0x28,
            "F5": 0x74}
    EXTENDED, UP = 1, 2
    UNICODE_TEXT, MOVABLE = 13, 2

    def __init__(self, env, title):
        from ctypes import wintypes
        self.user, self.kernel = ctypes.windll.user32, ctypes.windll.kernel32
        self.user.FindWindowW.restype = wintypes.HWND
        self.user.GetClipboardData.restype = wintypes.HANDLE
        self.user.SetClipboardData.argtypes = [wintypes.UINT, wintypes.HANDLE]
        self.kernel.GlobalAlloc.restype = wintypes.HGLOBAL
        self.kernel.GlobalAlloc.argtypes = [wintypes.UINT, ctypes.c_size_t]
        self.kernel.GlobalLock.restype = wintypes.LPVOID
        self.kernel.GlobalLock.argtypes = self.kernel.GlobalUnlock.argtypes = [wintypes.HGLOBAL]
        self.point = wintypes.POINT
        self.window = wait_for(lambda: self.user.FindWindowW(None, title), "the window")
        self.come_back()

    def come_back(self):
        from ctypes import wintypes
        self.user.SetForegroundWindow(wintypes.HWND(self.window))

    def leave(self):
        """The keyboard goes to the desktop behind the windows."""
        from ctypes import wintypes
        self.user.GetShellWindow.restype = wintypes.HWND
        self.user.SetForegroundWindow(wintypes.HWND(self.user.GetShellWindow()))

    def click(self, x, y):
        from ctypes import wintypes
        place = self.point(x, y)
        self.user.ClientToScreen(wintypes.HWND(self.window), ctypes.byref(place))
        self.user.SetCursorPos(place.x, place.y)
        time.sleep(0.1)
        for button in (2, 4):  # Left button down and up.
            self.user.mouse_event(button, 0, 0, 0, 0)

    def key(self, code, up=False):
        flags = (self.EXTENDED if 0x21 <= code <= 0x2E else 0) | (self.UP if up else 0)
        self.user.keybd_event(code, self.user.MapVirtualKeyW(code, 0), flags, 0)
        time.sleep(0.015)

    def type(self, text):
        for letter in text:
            self.press(letter)

    def press(self, *keys):
        codes = [self.KEYS.get(key) or ord(key.upper()) for key in keys]
        for code in codes:
            self.key(code)
        for code in reversed(codes):
            self.key(code, up=True)

    def close(self):
        from ctypes import wintypes
        self.user.PostMessageW(wintypes.HWND(self.window), 0x0010, 0, 0)  # WM_CLOSE

    @contextlib.contextmanager
    def clipboard(self):
        wait_for(lambda: self.user.OpenClipboard(None), "the clipboard")
        try:
            yield
        finally:
            self.user.CloseClipboard()

    def copied(self):
        with self.clipboard():
            handle = self.user.GetClipboardData(self.UNICODE_TEXT)
            if not handle:
                return ""
            text = ctypes.wstring_at(self.kernel.GlobalLock(handle))
            self.kernel.GlobalUnlock(handle)
            return text

    def copy(self, text):
        data = text.encode("utf-16-le") + b"\0\0"
        handle = self.kernel.GlobalAlloc(self.MOVABLE, len(data))
        ctypes.memmove(self.kernel.GlobalLock(handle), data, len(data))
        self.kernel.GlobalUnlock(handle)
        with self.clipboard():
            self.user.EmptyClipboard()
            if not self.user.SetClipboardData(self.UNICODE_TEXT, handle):
                raise ctypes.WinError()


def wait_for(ready, what, describe=lambda: "", seconds=10):
    """The first true answer. Fails when there is none in time, and says what there is instead."""
    end = time.monotonic() + seconds
    while True:
        answer = ready()
        if answer:
            return answer
        assert time.monotonic() < end, f"Waited {seconds} seconds for {what}. {describe()}"
        time.sleep(0.05)


@contextlib.contextmanager
def reporting(program, env, folder, *arguments):
    """Run an example, and give a function that waits for a line it prints."""
    report = folder / "report.txt"
    with report.open("wb") as output:
        process = subprocess.Popen([program, "--report", *arguments], env=env, stdout=output)

    def shows(line):
        """Wait until this is the last line that begins with the same word."""
        def last():
            lines = report.read_text(encoding="utf-8").splitlines()
            lines = [text for text in lines if text.split(" ")[0] == line.split(" ")[0]]
            return bool(lines) and lines[-1] == line
        try:
            wait_for(last, line)
        except AssertionError as error:
            raise AssertionError(f"{error}. It printed:\n{report.read_text(encoding='utf-8')}")

    try:
        yield process, shows
    finally:
        process.kill()
        process.wait()


def check_editing(program, env, folder, backend):
    """Typing, moving, copying, pasting and undoing, and a quiet window afterwards."""
    with reporting(program, env, folder) as (process, shows):
        user = (WindowsUser if WINDOWS else X11User)(env, "Bhoo text")
        time.sleep(1)
        user.click(200, 95)
        time.sleep(0.3)
        user.type("one two")
        user.press("ctrl", "Left")
        user.type("and ")
        shows('name "one and two"')
        user.press("ctrl", "shift", "Left")
        user.press("ctrl", "c")
        wait_for(lambda: user.copied() == "and ", "the copied word")
        user.copy("سلام")
        user.press("End")
        user.press("ctrl", "v")
        shows('name "one and twoسلام"')
        user.press("ctrl", "z")
        shows('name "one and two"')
        user.press("Return")
        shows('submitted "one and two"')
        user.click(200, 170)
        time.sleep(0.3)
        user.type("secret")
        shows('password "secret"')
        user.press("ctrl", "a")
        user.press("ctrl", "c")
        time.sleep(0.5)
        assert user.copied() == "سلام", "A password was copied"
        before = cpu_seconds(process)
        time.sleep(4)
        share = (cpu_seconds(process) - before) / 4
        assert process.poll() is None, "The window closed by itself"
        assert share < 0.05, f"A blinking caret used {share:.1%} of a processor"
    print(f"PASS: text editing on {backend}, and a blinking caret uses {share:.1%} of a processor")


def check_desktop(program, env, folder, system, backend):
    """Light and dark, a dialog for folders, work on another thread, and a click on the map."""
    first, disk = folder / "first", folder / "disk"
    sizes = {"videos/holiday": 6_000_000, "music/song": 2_000_000, "notes": 1_000_000}
    for name, size in sizes.items():
        (disk / name).parent.mkdir(parents=True, exist_ok=True)
        with (disk / name).open("wb") as file:
            file.truncate(size)
    first.mkdir()
    system.set_dark(True)
    with reporting(program, env, folder, str(first)) as (process, shows):
        user = (WindowsUser if WINDOWS else X11User)(env, "Bhoo desktop")
        shows("scheme Dark")
        shows("activated")
        shows("front true")
        shows("scanned 0 0")
        user.leave()
        shows("front false")
        user.come_back()
        shows("front true")
        system.set_dark(False)
        shows("scheme Light")
        time.sleep(0.5)
        user.click(360, 45)
        system.dialog(1)
        system.choose(disk)
        shows(f"chosen {disk}")
        shows("scanned 3 5")
        # Two thirds of the map, which begins on the left, are the videos.
        user.click(150, 250)
        shows(f"opened {disk / 'videos'}")
        shows("scanned 1 1")
        user.click(360, 45)
        system.dialog(2)
        system.cancel()
        shows("cancelled")
        system.set_dark(True)
        shows("scheme Dark")
        time.sleep(1)  # The colors fade.
        before = cpu_seconds(process)
        time.sleep(4)
        share = (cpu_seconds(process) - before) / 4
        assert process.poll() is None, "The window closed by itself"
        assert share < 0.02, f"Listening for changes used {share:.1%} of a processor"
    print(f"PASS: light and dark, a folder dialog, background work and a map on {backend}, "
          f"and {share:.1%} of a processor afterwards")


def check_list(program, env, folder, backend):
    """Selecting and opening rows with mouse and keyboard, copying, and a window Escape leaves."""
    files = folder / "files"
    (files / "a folder" / "inside").mkdir(parents=True)
    for number in range(40):
        (files / f"file {number:02}").touch()
    with reporting(program, env, folder, str(files)) as (process, shows):
        user = (WindowsUser if WINDOWS else X11User)(env, "Bhoo files")
        time.sleep(1)
        user.click(200, 160)
        shows("selected 2")
        user.press("End")
        shows("selected 40")
        user.click(80, 35)
        wait_for(lambda: user.copied() == str(files / "file 39"), "the copied path")
        user.click(200, 88)
        user.press("Home")
        shows("selected 0")
        user.press("Return")
        shows(f"folder {files / 'a folder'}")
        user.press("BackSpace")
        shows(f"folder {files}")
        user.click(200, 88)
        user.click(200, 88)
        shows(f"folder {files / 'a folder'}")
        user.press("Escape")
        time.sleep(0.5)
        assert process.poll() is None, "Escape closed the window"
    print(f"PASS: a list with mouse and keyboard, and an app's own fonts and icons on {backend}")


def check_window(program, env, folder, backend):
    """Boxes in a list, shortcuts, a question, and a window that finishes before it closes."""
    with reporting(program, env, folder) as (process, shows):
        user = (WindowsUser if WINDOWS else X11User)(env, "Bhoo packing")
        time.sleep(1)
        user.click(45, 168)
        shows("packed 1")
        user.press("Down")  # Onto the first row, past its title.
        user.press("space")
        shows("packed 2")
        user.press("F5")
        shows("packed 0")
        user.press("ctrl", "a")
        shows("packed 6")
        user.click(220, 45)
        shows("asked")
        user.click(45, 168)  # Under the question: it is only left.
        shows("left")
        user.click(220, 45)
        time.sleep(0.5)
        user.press("F5")  # Not while it asks.
        user.press("Tab")
        user.press("Tab")
        user.press("Return")
        shows("unpacking")
        shows("packed 6")
        user.close()
        shows("closing")
        assert process.poll() is None, "The window closed in the middle of its work"
        wait_for(lambda: process.poll() is not None, "the window to close")
        shows("unpacked")
        assert process.returncode == 0
    print(f"PASS: boxes in a list, shortcuts, a question, and closing after the work on {backend}")


def main():
    programs = build()
    backend = "Windows" if WINDOWS else "X11 + GLES"
    angle = os.environ.get("BHOO_ANGLE")
    if WINDOWS and angle:
        backend = "Windows + ANGLE"
        for folder in {program.parent for program in programs.values()}:
            for name in ("libEGL.dll", "libGLESv2.dll"):
                shutil.copy2(Path(angle) / name, folder / name)
    with (display() as server, tempfile.TemporaryDirectory(prefix="bhoo-desktop-") as directory,
          contextlib.ExitStack() as running):
        # Windows can give a short name here, and its dialogs answer with the full one.
        folder = Path(directory).resolve()
        capture = folder / "frame.ppm"
        system = running.enter_context(desktop(folder))
        env = dict(os.environ, **server, **system.env)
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
        check_meter()
        check_idle(programs["launcher"], env)
        check_editing(programs["text_edit"], env, folder, backend)
        check_desktop(programs["desktop_basics"], env, folder, system, backend)
        check_list(programs["file_list"], env, folder, backend)
        check_window(programs["packing_list"], env, folder, backend)


if __name__ == "__main__":
    main()
