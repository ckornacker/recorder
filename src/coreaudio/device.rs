use super::check;
use crate::{AudioDevice, DeviceKind};
use anyhow::{Context, Result, ensure};
use objc2::AnyThread;
use objc2_core_audio::*;
use objc2_core_audio_types::*;
use objc2_core_foundation::{CFArray, CFMutableDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_foundation::{NSArray, NSString, NSUUID};
use std::{
    ffi::CStr,
    mem::MaybeUninit,
    ptr::{NonNull, null},
};

const SYSTEM: u32 = kAudioObjectSystemObject as u32;
const GLOBAL: u32 = kAudioObjectPropertyScopeGlobal;

fn address(selector: u32, scope: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    }
}

fn read<T: Copy>(id: u32, property: &AudioObjectPropertyAddress, out: &mut [T]) -> Result<()> {
    let bytes = size_of_val(out) as u32;
    let mut size = bytes;
    let dest = NonNull::from(out).cast();
    let status = unsafe {
        AudioObjectGetPropertyData(id, property.into(), 0, null(), (&mut size).into(), dest)
    };
    check(status, "reading Core Audio property")
        .with_context(|| format!("object {id}, property {:#x}", property.mSelector))?;
    ensure!(size == bytes, "unexpected property size on device {id}");
    Ok(())
}

fn get<T: Copy>(id: u32, key: u32) -> Result<T> {
    let mut out = [MaybeUninit::uninit()];
    read(id, &address(key, GLOBAL), &mut out)?;
    Ok(unsafe { out[0].assume_init() })
}

fn string(id: u32, key: u32) -> Result<CFRetained<CFString>> {
    let ptr = NonNull::new(get(id, key)?).context("missing Core Audio string")?;
    Ok(unsafe { CFRetained::from_raw(ptr) })
}

fn ids(id: u32, key: u32, scope: u32) -> Result<Vec<u32>> {
    let property = address(key, scope);
    let mut size = 0;
    let status = unsafe {
        AudioObjectGetPropertyDataSize(id, (&property).into(), 0, null(), (&mut size).into())
    };
    check(status, "sizing Core Audio property")?;
    let mut ids = vec![0; size as usize / size_of::<u32>()];
    if !ids.is_empty() {
        read(id, &property, &mut ids)?;
    }
    Ok(ids)
}

pub(crate) fn devices() -> Result<Vec<AudioDevice>> {
    let mut devices = Vec::new();
    for id in ids(SYSTEM, kAudioHardwarePropertyDevices, GLOBAL)? {
        let streams = |scope| ids(id, kAudioDevicePropertyStreams, scope);
        let (Ok(uid), Ok(name), Ok(inputs), Ok(outputs)) = (
            string(id, kAudioDevicePropertyDeviceUID),
            string(id, kAudioObjectPropertyName),
            streams(kAudioObjectPropertyScopeInput),
            streams(kAudioObjectPropertyScopeOutput),
        ) else {
            continue;
        };
        for (kind, streams) in [(DeviceKind::Mic, inputs), (DeviceKind::Sink, outputs)] {
            if !streams.is_empty() {
                devices.push(AudioDevice {
                    name: uid.to_string(),
                    description: name.to_string(),
                    serial: id.into(),
                    kind,
                });
            }
        }
    }
    Ok(devices)
}

fn default_id(kind: DeviceKind) -> Result<u32> {
    let key = match kind {
        DeviceKind::Mic => kAudioHardwarePropertyDefaultInputDevice,
        DeviceKind::Sink => kAudioHardwarePropertyDefaultOutputDevice,
    };
    let id = get(SYSTEM, key)?;
    ensure!(id != 0, "no default {kind} device");
    Ok(id)
}

pub(super) fn select<'a>(
    devices: &'a [AudioDevice],
    target: Option<&str>,
    kind: DeviceKind,
) -> Result<&'a AudioDevice> {
    let mut candidates = devices.iter().filter(|d| d.kind == kind);
    if let Some(name) = target {
        let serial = name.parse::<u64>().ok();
        let mut matches = candidates.filter(|d| d.name == name || Some(d.serial) == serial);
        let selected = matches
            .next()
            .with_context(|| format!("unknown --{kind} {name:?}. Check --list-devices"))?;
        ensure!(matches.next().is_none(), "ambiguous --{kind} {name:?}");
        Ok(selected)
    } else {
        let id = default_id(kind)?;
        candidates
            .find(|d| d.serial == u64::from(id))
            .with_context(|| format!("no default {kind} device"))
    }
}

pub(super) fn default_output() -> Result<String> {
    Ok(string(default_id(DeviceKind::Sink)?, kAudioDevicePropertyDeviceUID)?.to_string())
}

pub(super) fn playing() -> bool {
    let Ok(processes) = ids(SYSTEM, kAudioHardwarePropertyProcessObjectList, GLOBAL) else {
        return false;
    };
    processes.into_iter().any(|id| {
        get::<libc::pid_t>(id, kAudioProcessPropertyPID)
            .is_ok_and(|pid| pid != std::process::id() as i32)
            && matches!(get::<u32>(id, kAudioProcessPropertyIsRunningOutput), Ok(1))
    })
}

pub(super) fn rate(id: u32) -> Result<f64> {
    let rate: f64 = get(id, kAudioDevicePropertyNominalSampleRate)?;
    ensure!(
        rate.is_finite() && rate > 0.0,
        "invalid sample rate {rate} on device {id}"
    );
    Ok(rate)
}

pub(super) fn check_mic(id: u32) -> Result<()> {
    // The object of a disconnected device can be gone altogether.
    let alive = get::<u32>(id, kAudioDevicePropertyDeviceIsAlive).is_ok_and(|alive| alive != 0);
    ensure!(alive, "microphone disconnected");
    Ok(())
}

pub(super) fn check_format(id: u32) -> Result<()> {
    let streams = ids(
        id,
        kAudioDevicePropertyStreams,
        kAudioObjectPropertyScopeInput,
    )?;
    ensure!(!streams.is_empty(), "no input streams on device {id}");
    for stream in streams {
        let f: AudioStreamBasicDescription = get(stream, kAudioStreamPropertyVirtualFormat)?;
        let planar = f.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0;
        let channels = if planar { 1 } else { f.mChannelsPerFrame };
        ensure!(
            f.mFormatID == kAudioFormatLinearPCM
                && f.mBitsPerChannel == 32
                && f.mFormatFlags & kAudioFormatFlagIsFloat != 0
                && f.mFormatFlags & kAudioFormatFlagIsBigEndian == 0
                && f.mBytesPerFrame == 4 * channels,
            "expected native Float32 PCM on device {id}, got {f:?}"
        );
    }
    Ok(())
}

fn dictionary(entries: &[(&CStr, &CFType)]) -> CFRetained<CFMutableDictionary<CFString, CFType>> {
    let dict = CFMutableDictionary::<CFString, CFType>::empty();
    for (key, value) in entries {
        dict.set(&CFString::from_str(key.to_str().unwrap()), value);
    }
    dict
}

pub(super) struct Aggregate {
    pub id: u32,
    tap: u32,
}

impl Aggregate {
    pub fn new(sink: Option<&str>) -> Result<Self> {
        let mut device = Self { id: 0, tap: 0 };
        let exclude = NSArray::new();
        unsafe {
            let desc = match sink {
                Some(uid) => CATapDescription::initExcludingProcesses_andDeviceUID_withStream(
                    CATapDescription::alloc(),
                    &exclude,
                    &NSString::from_str(uid),
                    0,
                ),
                None => CATapDescription::initMonoGlobalTapButExcludeProcesses(
                    CATapDescription::alloc(),
                    &exclude,
                ),
            };
            desc.setPrivate(true);
            desc.setMuteBehavior(CATapMuteBehavior::Unmuted);
            check(
                AudioHardwareCreateProcessTap(Some(&desc), &mut device.tap),
                "creating process tap",
            )?;
        }
        let uid = CFString::from_str(&NSUUID::new().UUIDString().to_string());
        let tap = string(device.tap, kAudioTapPropertyUID)?;
        let yes = CFNumber::new_i32(1);
        let sub_tap = dictionary(&[
            (kAudioSubTapUIDKey, &tap),
            (kAudioSubTapDriftCompensationKey, &yes),
        ]);
        let taps = CFArray::from_retained_objects(&[sub_tap]);
        let name = CFString::from_str("Recorder");
        let config = dictionary(&[
            (kAudioAggregateDeviceNameKey, &name),
            (kAudioAggregateDeviceUIDKey, &uid),
            (kAudioAggregateDeviceIsPrivateKey, &yes),
            (kAudioAggregateDeviceTapListKey, &taps),
            (kAudioAggregateDeviceTapAutoStartKey, &yes),
        ]);
        // Adding a real sub-device can silence USB interfaces.
        if let Some(sink) = sink {
            let clock = CFString::from_str(sink);
            for key in [
                kAudioAggregateDeviceMainSubDeviceKey,
                kAudioAggregateDeviceClockDeviceKey,
            ] {
                config.set(&CFString::from_str(key.to_str().unwrap()), &clock);
            }
        }
        let status = unsafe {
            AudioHardwareCreateAggregateDevice(config.as_opaque(), (&mut device.id).into())
        };
        check(status, "creating tap aggregate")?;
        Ok(device)
    }
}

impl Drop for Aggregate {
    fn drop(&mut self) {
        unsafe {
            if self.id != 0 {
                AudioHardwareDestroyAggregateDevice(self.id);
            }
            if self.tap != 0 {
                AudioHardwareDestroyProcessTap(self.tap);
            }
        }
    }
}
