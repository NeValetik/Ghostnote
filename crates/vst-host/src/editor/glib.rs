//! GLib's main loop, which GTK and so the app run on Linux. It is looked up in the running system
//! rather than linked, so that programs without windows, like the command line, don't need it.

use std::ffi::{c_int, c_uint, c_void};
use std::sync::OnceLock;

use libloading::Library;

type Destroy = unsafe extern "C" fn(*mut c_void);
type TimeoutCall = unsafe extern "C" fn(*mut c_void) -> c_int;
type FdCall = unsafe extern "C" fn(c_int, c_uint, *mut c_void) -> c_int;

struct Glib {
    timeout_add: unsafe extern "C" fn(c_int, c_uint, TimeoutCall, *mut c_void, Destroy) -> c_uint,
    fd_add: unsafe extern "C" fn(c_int, c_int, c_uint, FdCall, *mut c_void, Destroy) -> c_uint,
    source_remove: unsafe extern "C" fn(c_uint) -> c_int,
}

const PRIORITY_DEFAULT: c_int = 0;
/// Something to read, an error, or the other side hung up.
const IO_IN_ERR_HUP: c_uint = 1 | 8 | 16;

fn glib() -> Result<&'static Glib, String> {
    static GLIB: OnceLock<Result<Glib, String>> = OnceLock::new();
    let load = || unsafe {
        let lib = Library::new("libglib-2.0.so.0")?;
        let glib = Glib {
            timeout_add: *lib.get(b"g_timeout_add_full\0")?,
            fd_add: *lib.get(b"g_unix_fd_add_full\0")?,
            source_remove: *lib.get(b"g_source_remove\0")?,
        };
        // Stays loaded.
        std::mem::forget(lib);
        Ok(glib)
    };
    GLIB.get_or_init(|| load().map_err(|e: libloading::Error| format!("Plugin windows need GLib: {e}")))
        .as_ref()
        .map_err(Clone::clone)
}

/// Something the main loop calls again and again, until this is dropped. It may be dropped during
/// its own call.
pub struct Source(c_uint);

type Call = Box<dyn Fn()>;

impl Source {
    pub fn timer(milliseconds: u32, call: impl Fn() + 'static) -> Result<Self, String> {
        unsafe extern "C" fn run(data: *mut c_void) -> c_int {
            unsafe { (*(data as *const Call))() };
            1
        }
        let add = glib()?.timeout_add;
        // GLib frees the call, once it is over.
        Ok(Self(unsafe { add(PRIORITY_DEFAULT, milliseconds.max(1), run, boxed(call), free) }))
    }

    /// Calls whenever there is something to read from `fd`.
    pub fn reader(fd: c_int, call: impl Fn() + 'static) -> Result<Self, String> {
        unsafe extern "C" fn run(_fd: c_int, _condition: c_uint, data: *mut c_void) -> c_int {
            unsafe { (*(data as *const Call))() };
            1
        }
        let add = glib()?.fd_add;
        Ok(Self(unsafe { add(PRIORITY_DEFAULT, fd, IO_IN_ERR_HUP, run, boxed(call), free) }))
    }
}

fn boxed(call: impl Fn() + 'static) -> *mut c_void {
    let call: Call = Box::new(call);
    Box::into_raw(Box::new(call)) as *mut c_void
}

unsafe extern "C" fn free(data: *mut c_void) {
    drop(unsafe { Box::from_raw(data as *mut Call) });
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Ok(glib) = glib() {
            unsafe { (glib.source_remove)(self.0) };
        }
    }
}
