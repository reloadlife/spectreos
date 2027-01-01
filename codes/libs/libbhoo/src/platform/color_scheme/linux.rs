//! Whether the system is set to light or dark on Linux desktops: the setting the desktop portal
//! shares with every app.
//!
//! It is asked through the system's own D-Bus library, when there is one. The thread sleeps
//! until the setting changes.
use crate::{Background, ColorScheme, Waker};
use libloading::{Library, Symbol};
use std::{
    ffi::{CStr, c_char, c_int, c_uint, c_void},
    path::Path,
    ptr::{null, null_mut},
};

const PORTAL: &CStr = c"org.freedesktop.portal.Desktop";
const PATH: &CStr = c"/org/freedesktop/portal/desktop";
const SETTINGS: &CStr = c"org.freedesktop.portal.Settings";
const APPEARANCE: &CStr = c"org.freedesktop.appearance";
const COLOR_SCHEME: &CStr = c"color-scheme";
const CHANGED: &CStr = c"SettingChanged";
const CHANGES: &CStr = c"type='signal',sender='org.freedesktop.portal.Desktop',\
path='/org/freedesktop/portal/desktop',interface='org.freedesktop.portal.Settings',\
member='SettingChanged',arg0='org.freedesktop.appearance'";

/// The portal may have to start first, and some take long.
const ANSWER_MS: c_int = 5000;
const SESSION_BUS: c_int = 0;
const FOREVER: c_int = -1;
const STRING: c_int = b's' as c_int;
const UINT32: c_int = b'u' as c_int;
const VARIANT: c_int = b'v' as c_int;

/// Reports the setting at once, when there is one, and each time it changes.
pub(super) fn follow(waker: Waker) -> Background<Option<ColorScheme>> {
    Background::start(waker, |reporter| {
        if !has_session_bus() {
            return;
        }
        // SAFETY: loading the system's D-Bus library runs no code of its own.
        let Ok(library) = (unsafe { Library::new("libdbus-1.so.3") }) else {
            return;
        };
        if let Some(bus) = Bus::open(&library) {
            bus.follow(|scheme| reporter.update(scheme));
        }
    })
}

/// Without this check, the library could start a bus of its own.
fn has_session_bus() -> bool {
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|address| !address.is_empty())
        || std::env::var_os("XDG_RUNTIME_DIR")
            .is_some_and(|folder| Path::new(&folder).join("bus").exists())
}

/// The value of `color-scheme`. Anything else means that there is no preference.
fn scheme(value: Option<u32>) -> Option<ColorScheme> {
    match value {
        Some(1) => Some(ColorScheme::Dark),
        Some(2) => Some(ColorScheme::Light),
        _ => None,
    }
}

/// `DBusMessageIter`, which belongs to the caller. The real one is 14 pointers or fewer.
#[repr(C)]
struct Iter([*mut c_void; 16]);

type Connection = *mut c_void;
type Message = *mut c_void;

/// The functions used here. Each `Option<&mut DBusError>` of the library is null.
struct Bus<'a> {
    connection: Connection,
    new_call: Symbol<
        'a,
        unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, *const c_char) -> Message,
    >,
    ask: Symbol<'a, unsafe extern "C" fn(Connection, Message, c_int, *mut c_void) -> Message>,
    add_match: Symbol<'a, unsafe extern "C" fn(Connection, *const c_char, *mut c_void)>,
    read_write: Symbol<'a, unsafe extern "C" fn(Connection, c_int) -> c_uint>,
    pop: Symbol<'a, unsafe extern "C" fn(Connection) -> Message>,
    unref: Symbol<'a, unsafe extern "C" fn(Message)>,
    is_signal: Symbol<'a, unsafe extern "C" fn(Message, *const c_char, *const c_char) -> c_uint>,
    append_to: Symbol<'a, unsafe extern "C" fn(Message, *mut Iter)>,
    append: Symbol<'a, unsafe extern "C" fn(*mut Iter, c_int, *const c_void) -> c_uint>,
    read_from: Symbol<'a, unsafe extern "C" fn(Message, *mut Iter) -> c_uint>,
    kind: Symbol<'a, unsafe extern "C" fn(*mut Iter) -> c_int>,
    enter: Symbol<'a, unsafe extern "C" fn(*mut Iter, *mut Iter)>,
    value: Symbol<'a, unsafe extern "C" fn(*mut Iter, *mut c_void)>,
    next: Symbol<'a, unsafe extern "C" fn(*mut Iter) -> c_uint>,
}

impl<'a> Bus<'a> {
    fn open(library: &'a Library) -> Option<Self> {
        // SAFETY: the types are those in the library's headers, which never change.
        unsafe {
            let open: Symbol<'_, unsafe extern "C" fn(c_int, *mut c_void) -> Connection> =
                library.get(b"dbus_bus_get_private\0").ok()?;
            let exit_with_bus: Symbol<'_, unsafe extern "C" fn(Connection, c_uint)> = library
                .get(b"dbus_connection_set_exit_on_disconnect\0")
                .ok()?;
            let mut bus = Self {
                connection: null_mut(),
                new_call: library.get(b"dbus_message_new_method_call\0").ok()?,
                ask: library
                    .get(b"dbus_connection_send_with_reply_and_block\0")
                    .ok()?,
                add_match: library.get(b"dbus_bus_add_match\0").ok()?,
                read_write: library.get(b"dbus_connection_read_write\0").ok()?,
                pop: library.get(b"dbus_connection_pop_message\0").ok()?,
                unref: library.get(b"dbus_message_unref\0").ok()?,
                is_signal: library.get(b"dbus_message_is_signal\0").ok()?,
                append_to: library.get(b"dbus_message_iter_init_append\0").ok()?,
                append: library.get(b"dbus_message_iter_append_basic\0").ok()?,
                read_from: library.get(b"dbus_message_iter_init\0").ok()?,
                kind: library.get(b"dbus_message_iter_get_arg_type\0").ok()?,
                enter: library.get(b"dbus_message_iter_recurse\0").ok()?,
                value: library.get(b"dbus_message_iter_get_basic\0").ok()?,
                next: library.get(b"dbus_message_iter_next\0").ok()?,
            };
            bus.connection = open(SESSION_BUS, null_mut());
            if bus.connection.is_null() {
                return None;
            }
            // The library would otherwise end the program together with the session.
            exit_with_bus(bus.connection, 0);
            Some(bus)
        }
    }

    /// Goes on until the session ends. The window's program ends before that.
    fn follow(&self, mut report: impl FnMut(Option<ColorScheme>)) {
        // SAFETY: the connection is open and only used here. Each message is let go of once.
        unsafe {
            // First, so that no change is missed between the two.
            (self.add_match)(self.connection, CHANGES.as_ptr(), null_mut());
            let message = (self.new_call)(
                PORTAL.as_ptr(),
                PATH.as_ptr(),
                SETTINGS.as_ptr(),
                c"Read".as_ptr(),
            );
            if message.is_null() {
                return;
            }
            let mut arguments = Iter([null_mut(); 16]);
            (self.append_to)(message, &mut arguments);
            for text in [APPEARANCE, COLOR_SCHEME] {
                let text = text.as_ptr();
                (self.append)(&mut arguments, STRING, (&raw const text).cast());
            }
            let answer = (self.ask)(self.connection, message, ANSWER_MS, null_mut());
            (self.unref)(message);
            if !answer.is_null() {
                let mut values = Iter([null_mut(); 16]);
                if (self.read_from)(answer, &mut values) != 0 {
                    report(scheme(self.number(values)));
                }
                (self.unref)(answer);
            }
            loop {
                loop {
                    let message = (self.pop)(self.connection);
                    if message.is_null() {
                        break;
                    }
                    if (self.is_signal)(message, SETTINGS.as_ptr(), CHANGED.as_ptr()) != 0
                        && let Some(value) = self.changed(message)
                    {
                        report(scheme(value));
                    }
                    (self.unref)(message);
                }
                if (self.read_write)(self.connection, FOREVER) == 0 {
                    return;
                }
            }
        }
    }

    /// The new value, when the message is about this setting.
    unsafe fn changed(&self, message: Message) -> Option<Option<u32>> {
        // SAFETY: as in `follow`. The texts are only read while the message is there.
        unsafe {
            let mut values = Iter([null_mut(); 16]);
            if (self.read_from)(message, &mut values) == 0 {
                return None;
            }
            for expected in [APPEARANCE, COLOR_SCHEME] {
                if (self.kind)(&mut values) != STRING {
                    return None;
                }
                let mut text: *const c_char = null();
                (self.value)(&mut values, (&raw mut text).cast());
                if text.is_null() || CStr::from_ptr(text) != expected {
                    return None;
                }
                (self.next)(&mut values);
            }
            Some(self.number(values))
        }
    }

    /// The number in a variant. `Read` puts one variant in another.
    unsafe fn number(&self, mut values: Iter) -> Option<u32> {
        // SAFETY: as in `follow`. What is read has the type that was asked for.
        unsafe {
            for _ in 0..3 {
                match (self.kind)(&mut values) {
                    VARIANT => {
                        let mut inside = Iter([null_mut(); 16]);
                        (self.enter)(&mut values, &mut inside);
                        values = inside;
                    }
                    UINT32 => {
                        let mut number = 0_u32;
                        (self.value)(&mut values, (&raw mut number).cast());
                        return Some(number);
                    }
                    _ => return None,
                }
            }
            None
        }
    }
}
