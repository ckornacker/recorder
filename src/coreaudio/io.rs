use super::{
    check,
    device::{self, Aggregate},
    timeline::Timeline,
};
use anyhow::{Context, Result};
use block2::RcBlock;
use objc2_core_audio::*;
use objc2_core_audio_types::*;
use rtrb::{Consumer, Producer, RingBuffer};
use std::{cell::RefCell, ptr::NonNull, slice, sync::mpsc, thread};

struct Packet {
    host: u64,
    frames: usize,
}

struct Input {
    packets: Producer<Packet>,
    samples: Producer<f32>,
}

impl Input {
    unsafe fn push(&mut self, time: &AudioTimeStamp, buffers: &[AudioBuffer]) {
        if self.packets.is_full() || !time.mFlags.contains(AudioTimeStampFlags::HostTimeValid) {
            return;
        }
        let active = buffers
            .iter()
            .filter(|b| !b.mData.is_null() && b.mNumberChannels > 0);
        let Some(first) = active.clone().next() else {
            return;
        };
        let frames = first.mDataByteSize as usize / 4 / first.mNumberChannels as usize;
        if frames == 0 {
            return;
        }
        let Ok(mut chunk) = self.samples.write_chunk(frames) else {
            return;
        };
        let (a, b) = chunk.as_mut_slices();
        let mut channels = 0;
        for buffer in active {
            let width = buffer.mNumberChannels as usize;
            let n = buffer.mDataByteSize as usize / 4;
            if n != frames * width {
                return;
            }
            let data = unsafe { slice::from_raw_parts(buffer.mData.cast::<f32>(), n) };
            for (out, frame) in a
                .iter_mut()
                .chain(b.iter_mut())
                .zip(data.chunks_exact(width))
            {
                *out += frame.iter().sum::<f32>();
            }
            channels += width;
        }
        for sample in a.iter_mut().chain(b) {
            *sample /= channels as f32;
        }
        // Only this producer can use the packet slot checked above.
        chunk.commit_all();
        let _ = self.packets.push(Packet {
            host: time.mHostTime,
            frames,
        });
    }
}

pub(super) struct Stream {
    device: u32,
    proc: AudioDeviceIOProcID,
    aggregate: Option<Aggregate>,
    packets: Consumer<Packet>,
    samples: Consumer<f32>,
    buffer: Vec<f32>,
    rate: f64,
}

impl Stream {
    pub fn microphone(id: u32) -> mpsc::Receiver<Result<Self>> {
        Self::spawn(move || Self::start(id, None).context("starting microphone"))
    }

    pub fn tap(sink: Option<&str>) -> mpsc::Receiver<Result<Self>> {
        let sink = sink.map(str::to_owned);
        Self::spawn(move || {
            let aggregate = Aggregate::new(sink.as_deref())?;
            Self::start(aggregate.id, Some(aggregate)).context("starting system audio")
        })
    }

    // Starting a device can block in the HAL. Keep draining the microphone
    // during route changes, and let stop abandon a pending start.
    fn spawn(
        start: impl FnOnce() -> Result<Self> + Send + 'static,
    ) -> mpsc::Receiver<Result<Self>> {
        let (tx, rx) = mpsc::sync_channel(0);
        thread::spawn(move || {
            let _ = tx.send(objc2::rc::autoreleasepool(|_| start()));
        });
        rx
    }

    fn start(device: u32, aggregate: Option<Aggregate>) -> Result<Self> {
        device::check_format(device)?;
        let rate = device::rate(device)?;
        let (headers, packets) = RingBuffer::new(4096);
        let (audio, samples) = RingBuffer::new(3 * rate as usize);
        let input = RefCell::new(Input {
            packets: headers,
            samples: audio,
        });
        let callback = RcBlock::new(
            move |_, list: NonNull<AudioBufferList>, time: NonNull<AudioTimeStamp>, _, _| {
                // The SDK declares one buffer at the end of a variable-length list.
                unsafe {
                    let ptr = list.as_ptr();
                    let data = (&raw const (*ptr).mBuffers).cast();
                    let buffers = slice::from_raw_parts(data, (*ptr).mNumberBuffers as usize);
                    input.borrow_mut().push(time.as_ref(), buffers);
                }
            },
        );
        let mut stream = Self {
            device,
            proc: None,
            aggregate,
            packets,
            samples,
            buffer: Vec::new(),
            rate,
        };
        // A null queue runs the IOProc directly. HAL retains the block and its
        // rings until deregistration, even if a stop stalls or fails.
        unsafe {
            check(
                AudioDeviceCreateIOProcIDWithBlock(
                    (&mut stream.proc).into(),
                    device,
                    None,
                    RcBlock::as_ptr(&callback),
                ),
                "registering IOProc",
            )?;
            stream.proc.context("missing Core Audio IOProc")?;
            check(AudioDeviceStart(device, stream.proc), "starting IOProc")?;
        }
        Ok(stream)
    }

    pub fn poll(&mut self) -> Result<()> {
        if self.aggregate.is_none() {
            device::check_mic(self.device)?;
        }
        self.rate = device::rate(self.device)?;
        Ok(())
    }

    pub fn drain(&mut self, epoch: u64, track: &mut Timeline) -> Result<(bool, bool)> {
        let count = self.packets.slots();
        let mut sound = false;
        for _ in 0..count {
            let packet = self.packets.pop()?;
            self.buffer.resize(packet.frames, 0.0);
            self.samples.pop_entire_slice(&mut self.buffer)?;
            sound |= self.buffer.iter().any(|&v| v != 0.0);
            let seconds = (packet.host as i128 - epoch as i128) as f64
                / unsafe { AudioGetHostClockFrequency() };
            track.packet(seconds, self.rate, &self.buffer)?;
        }
        Ok((count > 0, sound))
    }

    pub fn close(&mut self) -> mpsc::Receiver<Result<()>> {
        let device = self.device;
        let proc = self.proc.take();
        let aggregate = self.aggregate.take();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let stop = unsafe { AudioDeviceStop(device, proc) };
            let destroy = unsafe { AudioDeviceDestroyIOProcID(device, proc) };
            drop(aggregate);
            let result = [(stop, "stopping IOProc"), (destroy, "removing IOProc")]
                .into_iter()
                // A disconnected device has already stopped.
                .filter(|&(status, _)| status != kAudioHardwareBadDeviceError)
                .try_for_each(|(status, action)| check(status, action));
            let _ = tx.send(result);
        });
        rx
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if self.proc.is_some() {
            self.close();
        }
    }
}
