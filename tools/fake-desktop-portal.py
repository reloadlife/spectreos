#!/usr/bin/python3
"""A stand-in for a Linux desktop's portal, for tests: its light or dark setting and its dialogs
for files. Run it on a session bus of its own, for example with `dbus-run-session`.

It takes commands on its standard input, one in each line:

    scheme 1                the setting becomes dark (2 is light, and 0 is no preference)
    choose /a/folder        answer the open dialog with this path
    cancel                  close the open dialog

and prints `ready`, and a line with JSON for each dialog an app asks for.
"""

import json
import sys

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

NAME = "org.freedesktop.portal.Desktop"
PATH = "/org/freedesktop/portal/desktop"
SETTINGS = "org.freedesktop.portal.Settings"
CHOOSER = "org.freedesktop.portal.FileChooser"
REQUEST = "org.freedesktop.portal.Request"
APPEARANCE = ("org.freedesktop.appearance", "color-scheme")


class Request(dbus.service.Object):
    @dbus.service.signal(REQUEST, signature="ua{sv}")
    def Response(self, response, results):
        pass


class Portal(dbus.service.Object):
    def __init__(self, bus: dbus.Bus, scheme: int) -> None:
        super().__init__(bus, PATH)
        self.bus = bus
        self.scheme = scheme
        self.request = None

    @dbus.service.method(SETTINGS, in_signature="ss", out_signature="v")
    def Read(self, namespace, key):
        if (namespace, key) != APPEARANCE:
            raise dbus.DBusException("no such setting", name="org.freedesktop.portal.Error.NotFound")
        return dbus.UInt32(self.scheme, variant_level=1)

    @dbus.service.signal(SETTINGS, signature="ssv")
    def SettingChanged(self, namespace, key, value):
        pass

    def dialog(self, kind, parent, title, options, sender):
        token = options.get("handle_token", "none")
        client = sender.removeprefix(":").replace(".", "_")
        path = f"{PATH}/request/{client}/{token}"
        self.request = Request(self.bus, path)
        folder = bytes(options.get("current_folder", b"")).rstrip(b"\0").decode()
        asked = {
            "kind": kind,
            "parent": str(parent),
            "title": str(title),
            "directory": bool(options.get("directory", False)),
            "multiple": bool(options.get("multiple", False)),
            "folder": folder,
            "name": str(options.get("current_name", "")),
        }
        print(json.dumps(asked), flush=True)
        return dbus.ObjectPath(path)

    @dbus.service.method(CHOOSER, in_signature="ssa{sv}", out_signature="o", sender_keyword="sender")
    def OpenFile(self, parent, title, options, sender=None):
        return self.dialog("open", parent, title, options, sender)

    @dbus.service.method(CHOOSER, in_signature="ssa{sv}", out_signature="o", sender_keyword="sender")
    def SaveFile(self, parent, title, options, sender=None):
        return self.dialog("save", parent, title, options, sender)

    def answer(self, response, paths):
        if self.request is None:
            return
        uris = [GLib.filename_to_uri(path) for path in paths]
        results = {"uris": dbus.Array(uris, signature="s")}
        self.request.Response(dbus.UInt32(response), results)
        self.request.remove_from_connection()
        self.request = None

    def command(self, line: str) -> None:
        word, _, rest = line.strip().partition(" ")
        if word == "scheme":
            self.scheme = int(rest)
            # Other settings change too, and have to be ignored.
            self.SettingChanged(APPEARANCE[0], "contrast", dbus.UInt32(1, variant_level=1))
            self.SettingChanged(*APPEARANCE, dbus.UInt32(self.scheme, variant_level=1))
        elif word == "choose":
            self.answer(0, [rest])
        elif word == "cancel":
            self.answer(1, [])


def main() -> None:
    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    portal = Portal(bus, int(sys.argv[1]) if len(sys.argv) > 1 else 0)
    # Keep the name for as long as the program runs.
    portal.name = dbus.service.BusName(NAME, bus)
    loop = GLib.MainLoop()

    def read(source, condition) -> bool:
        line = sys.stdin.readline()
        if not line:
            loop.quit()
            return False
        portal.command(line)
        return True

    GLib.io_add_watch(sys.stdin, GLib.IO_IN | GLib.IO_HUP, read)
    print("ready", flush=True)
    loop.run()


if __name__ == "__main__":
    main()
