use crate::{Cancellation, StopRecording};
use anyhow::{Context, Result, ensure};
use block2::{DynBlock, RcBlock};
use objc2::runtime::Bool;
use objc2_av_foundation::{AVAuthorizationStatus as Status, AVCaptureDevice, AVMediaTypeAudio};
use objc2_core_foundation::CFString;
use std::{
    ffi::c_void,
    mem::transmute,
    ptr::null,
    sync::{LazyLock, mpsc},
    time::Duration,
};

type Answer = DynBlock<dyn Fn(Bool)>;
type Preflight = unsafe extern "C" fn(&CFString, *const c_void) -> i32;
type Request = unsafe extern "C" fn(&CFString, *const c_void, &Answer);

// Keep the framework loaded for outstanding requests, even after cancellation.
static TCC: LazyLock<Option<(Preflight, Request)>> = LazyLock::new(|| unsafe {
    let path = c"/System/Library/PrivateFrameworks/TCC.framework/TCC";
    let handle = libc::dlopen(path.as_ptr(), libc::RTLD_LOCAL | libc::RTLD_LAZY);
    if handle.is_null() {
        return None;
    }
    let preflight = libc::dlsym(handle, c"TCCAccessPreflight".as_ptr());
    let request = libc::dlsym(handle, c"TCCAccessRequest".as_ptr());
    if preflight.is_null() || request.is_null() {
        return None;
    }
    Some((
        transmute::<*mut c_void, Preflight>(preflight),
        transmute::<*mut c_void, Request>(request),
    ))
});

pub(super) fn authorize(cancel: &Cancellation, stop: &StopRecording) -> Result<()> {
    let check = || {
        cancel.check()?;
        ensure!(!stop.is_stopped(), "stopped before recording started");
        Ok(())
    };
    let ask = |request: &dyn Fn(&Answer)| -> Result<bool> {
        let (tx, rx) = mpsc::channel();
        let reply = RcBlock::new(move |allowed: Bool| {
            let _ = tx.send(allowed.as_bool());
        });
        request(&reply);
        drop(reply);
        loop {
            check()?;
            match rx.recv_timeout(Duration::from_millis(50)) {
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                answer => return answer.context("waiting for macOS permission"),
            }
        }
    };

    check()?;
    let audio = unsafe { AVMediaTypeAudio }.context("AVMediaTypeAudio unavailable")?;
    let mic = match unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) } {
        Status::Authorized => true,
        Status::NotDetermined => ask(&|reply| unsafe {
            AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, reply)
        })?,
        _ => false,
    };
    ensure!(
        mic,
        "Enable microphone access in System Settings > Privacy & Security > Microphone."
    );

    check()?;
    if let Some((preflight, request)) = *TCC {
        let service = CFString::from_str("kTCCServiceAudioCapture");
        let playback = match unsafe { preflight(&service, null()) } {
            0 => true,
            1 => false,
            _ => ask(&|reply| unsafe { request(&service, null(), reply) })?,
        };
        ensure!(
            playback,
            "Enable system audio in System Settings > Privacy & Security > Screen & System Audio Recording."
        );
    }
    check()
}
