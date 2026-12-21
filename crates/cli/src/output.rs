//! Standard output, kept for this program alone.
//!
//! Some plugins print to standard output while they load (Dexed greets with a banner). That would
//! end up in the middle of `--json` output and of the MCP protocol, so [`claim`] keeps the real
//! output for us and sends whatever plugins print to standard error instead.

use std::fs::File;
use std::io::{self, Write};
use std::sync::OnceLock;

static OUT: OnceLock<File> = OnceLock::new();

unsafe extern "C" {
    #[cfg_attr(windows, link_name = "_dup2")]
    fn dup2(from: i32, to: i32) -> i32;
}

/// Takes standard output over. Call it first thing in `main`, before any plugin is loaded.
pub fn claim() -> io::Result<()> {
    #[cfg(windows)]
    let own = {
        use std::os::windows::io::AsHandle;
        io::stdout().as_handle().try_clone_to_owned()?
    };
    #[cfg(not(windows))]
    let own = {
        use std::os::fd::AsFd;
        io::stdout().as_fd().try_clone_to_owned()?
    };
    if OUT.set(File::from(own)).is_err() {
        return Ok(());
    }
    // Plugins that share our C library write to its descriptor 1.
    // SAFETY: both descriptors belong to this process and nothing else is running yet.
    unsafe { dup2(2, 1) };
    // Those that bring their own ask Windows for the handle when they load.
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        unsafe extern "system" {
            fn SetStdHandle(which: u32, handle: *mut std::ffi::c_void) -> i32;
        }
        const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
        // SAFETY: standard error stays open for the life of the process.
        unsafe { SetStdHandle(STD_OUTPUT_HANDLE, io::stderr().as_raw_handle()) };
    }
    Ok(())
}

/// Where this program's own output goes.
pub fn writer() -> Box<dyn Write> {
    match OUT.get() {
        Some(f) => Box::new(f),
        None => Box::new(io::stdout()),
    }
}
