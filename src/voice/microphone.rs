//! The default microphone, through WASAPI in shared mode. Windows converts
//! whatever the device records to the brain's format (24 kHz mono PCM16),
//! so glide needs no resampler.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient, IAudioClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, eCapture,
    eCommunications,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};

use super::recording::{BYTES_PER_SAMPLE, SAMPLE_RATE};

/// How often captured audio is collected; also the delay it adds.
const POLL: Duration = Duration::from_millis(20);
/// WASAPI's buffer, in 100 ns units: room for several polls.
const BUFFER_100NS: i64 = 2_000_000;

/// Recording from the default microphone until dropped or stopped.
pub struct Microphone {
    stop: Arc<AtomicBool>,
    /// Ends with the error that stopped the recording early, if one did.
    worker: Option<JoinHandle<Result<(), String>>>,
}

impl Microphone {
    /// Start recording; `sink` receives the audio, 16-bit PCM at 24 kHz
    /// mono, on the microphone's own thread. Fails when there is no
    /// microphone or Windows refuses access to it (Privacy settings).
    pub fn start(sink: impl FnMut(&[u8]) + Send + 'static) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (started, result) = channel();
        let worker_stop = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            // SAFETY: COM for this thread only, undone before it ends.
            let joined = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let recorded = match open_default_microphone() {
                Ok(stream) => {
                    let _ = started.send(Ok(()));
                    stream.run(&worker_stop, sink)
                }
                Err(e) => {
                    let _ = started.send(Err(e));
                    Ok(())
                }
            };
            if joined {
                // SAFETY: pairs the successful CoInitializeEx above.
                unsafe { CoUninitialize() };
            }
            recorded
        });
        match result.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                worker: Some(worker),
            }),
            Ok(Err(e)) => {
                let _ = worker.join();
                Err(e)
            }
            Err(_) => Err("the microphone thread ended".into()),
        }
    }

    /// Stop and wait until the last audio has reached the sink. An error
    /// says the microphone failed before (an unplugged headset, say): the
    /// recording ends where it failed.
    pub fn stop(mut self) -> Result<(), String> {
        self.finish()
    }

    fn finish(&mut self) -> Result<(), String> {
        self.stop.store(true, Ordering::SeqCst);
        match self.worker.take().map(JoinHandle::join) {
            Some(Ok(recorded)) => recorded,
            Some(Err(_)) => Err("the microphone thread failed".into()),
            None => Ok(()),
        }
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

struct Stream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
}

/// The communications microphone: the one Windows uses for calls, which is
/// the default microphone unless the user chose otherwise.
fn open_default_microphone() -> Result<Stream, String> {
    let describe =
        |what: &'static str| move |e: windows::core::Error| format!("{what}: {}", e.message());
    // SAFETY: COM calls on a thread that joined the multithreaded apartment.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(describe("cannot list audio devices"))?;
        let device = devices
            .GetDefaultAudioEndpoint(eCapture, eCommunications)
            .map_err(describe("no microphone found"))?;
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(describe("cannot open the microphone"))?;
        let format = brain_format();
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER_100NS,
                0,
                &format,
                None,
            )
            .map_err(describe(
                "Windows refused the microphone (Settings > Privacy & security > Microphone)",
            ))?;
        let capture: IAudioCaptureClient = client
            .GetService()
            .map_err(describe("cannot read the microphone"))?;
        client
            .Start()
            .map_err(describe("cannot start the microphone"))?;
        Ok(Stream { client, capture })
    }
}

pub(super) fn brain_format() -> WAVEFORMATEX {
    let block_align = BYTES_PER_SAMPLE as u16;
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * u32::from(block_align),
        nBlockAlign: block_align,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}

impl Stream {
    fn run(self, stop: &AtomicBool, mut sink: impl FnMut(&[u8])) -> Result<(), String> {
        let mut silence = Vec::new();
        let recorded = loop {
            // Read what is there even when stopping: the last words count.
            let stopping = stop.load(Ordering::SeqCst);
            if let Err(e) = self.drain(&mut sink, &mut silence) {
                break Err(format!("the microphone stopped working: {}", e.message()));
            }
            if stopping {
                break Ok(());
            }
            thread::sleep(POLL);
        };
        // SAFETY: the stream this thread started.
        let _ = unsafe { self.client.Stop() };
        recorded
    }

    /// Hand every waiting packet to `sink`.
    fn drain(
        &self,
        sink: &mut impl FnMut(&[u8]),
        silence: &mut Vec<u8>,
    ) -> windows::core::Result<()> {
        // SAFETY: GetBuffer's pointer is valid for `frames` frames until the
        // matching ReleaseBuffer, and is read only in between.
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let len = frames as usize * BYTES_PER_SAMPLE;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    silence.resize(len, 0);
                    sink(silence);
                } else {
                    sink(std::slice::from_raw_parts(data, len));
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}
