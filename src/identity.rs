//! Ask macOS to attribute permission prompts to Recorder instead of the terminal.
use anyhow::{Context, Result};
use libc::{_NSGetArgv, _NSGetEnviron, RTLD_DEFAULT, dlsym, posix_spawnattr_t};
use std::{
    env,
    ffi::CString,
    io,
    mem::transmute,
    os::unix::ffi::OsStrExt,
    ptr::{null, null_mut},
};

fn check(code: i32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code))
    }
}

/// Called before installing signal handlers or starting any threads.
pub fn reexec() -> Result<()> {
    // Apps rely on this name to own permission prompts. See docs/integration.md.
    const GUARD: &str = "RECORDER_DISCLAIMED";
    if env::var_os(GUARD).is_some() {
        unsafe { env::remove_var(GUARD) };
        return Ok(());
    }
    let symbol = unsafe {
        dlsym(
            RTLD_DEFAULT,
            c"responsibility_spawnattrs_setdisclaim".as_ptr(),
        )
    };
    if symbol.is_null() {
        return Ok(());
    }
    let path = CString::new(env::current_exe()?.as_os_str().as_bytes())?;
    unsafe {
        let disclaim: unsafe extern "C" fn(*mut posix_spawnattr_t, i32) -> i32 = transmute(symbol);
        let mut attr = null_mut();
        check(libc::posix_spawnattr_init(&mut attr))?;
        let result = (|| {
            check(libc::posix_spawnattr_setflags(
                &mut attr,
                libc::POSIX_SPAWN_SETEXEC as i16,
            ))?;
            check(disclaim(&mut attr, 1))?;
            env::set_var(GUARD, "1");
            check(libc::posix_spawn(
                null_mut(),
                path.as_ptr(),
                null(),
                &attr,
                *_NSGetArgv(),
                *_NSGetEnviron(),
            ))
        })();
        libc::posix_spawnattr_destroy(&mut attr);
        result.context("re-executing Recorder for macOS permissions")
    }
}
