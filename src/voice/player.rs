//! The agent's voice in Live mode: PCM16 24 kHz mono from the brain, played
//! on the default speakers through WASAPI in shared mode. Windows converts it
//! to the device's format, as it does for the microphone.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};

use super::microphone::brain_format;
use super::recording::BYTES_PER_SAMPLE;

/// How often the speakers' buffer is topped up.
const POLL: Duration = Duration::from_millis(10);
/// WASAPI's buffer, in 100 ns units: 200 ms, also the most a hush lets play.
const BUFFER_100NS: i64 = 2_000_000;
/// The room still echoes the voice this long after the last sample.
const ECHO_TAIL: Duration = Duration::from_millis(300);

/// Plays what it is given until dropped.
pub struct Player {
    voice: Voice,
    worker: Option<JoinHandle<()>>,
}

/// A handle on the player, for the threads that feed or watch it.
#[derive(Clone)]
pub struct Voice(Arc<Playing>);

struct Playing {
    queue: Mutex<VecDeque<u8>>,
    stop: AtomicBool,
    started: Instant,
    /// When a sample last reached the speakers, in ms since `started`.
    last_sound_ms: AtomicU64,
}

impl Player {
    /// Open the default speakers. Fails when there are none.
    pub fn start() -> Result<Self, String> {
        let voice = Voice(Arc::new(Playing {
            queue: Mutex::new(VecDeque::new()),
            stop: AtomicBool::new(false),
            started: Instant::now(),
            last_sound_ms: AtomicU64::new(0),
        }));
        let (opened, result) = channel();
        let playing = voice.clone();
        let worker = thread::spawn(move || {
            // SAFETY: COM for this thread only, undone before it ends.
            let joined = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            match open_default_speakers() {
                Ok(stream) => {
                    let _ = opened.send(Ok(()));
                    stream.run(&playing);
                }
                Err(e) => {
                    let _ = opened.send(Err(e));
                }
            }
            if joined {
                // SAFETY: pairs the successful CoInitializeEx above.
                unsafe { CoUninitialize() };
            }
        });
        match result.recv() {
            Ok(Ok(())) => Ok(Self {
                voice,
                worker: Some(worker),
            }),
            Ok(Err(e)) => {
                let _ = worker.join();
                Err(e)
            }
            Err(_) => Err("the speaker thread ended".into()),
        }
    }

    pub fn voice(&self) -> Voice {
        self.voice.clone()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.voice.0.stop.store(true, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Voice {
    /// Queue `pcm` after what is already playing.
    pub fn play(&self, pcm: &[u8]) {
        if let Ok(mut queue) = self.0.queue.lock() {
            queue.extend(pcm);
        }
    }

    /// Drop what is queued: the user spoke over the agent.
    pub fn hush(&self) {
        if let Ok(mut queue) = self.0.queue.lock() {
            queue.clear();
        }
    }

    /// Whether the speakers are playing the agent, or just were: what the
    /// microphone hears now may be the agent's own voice.
    pub fn sounding(&self) -> bool {
        let queued = self.0.queue.lock().is_ok_and(|queue| !queue.is_empty());
        let now_ms = self.0.started.elapsed().as_millis() as u64;
        let last = self.0.last_sound_ms.load(Ordering::SeqCst);
        queued || (last > 0 && now_ms.saturating_sub(last) < ECHO_TAIL.as_millis() as u64)
    }

    fn take(&self, most_bytes: usize) -> Vec<u8> {
        self.0
            .queue
            .lock()
            .map(|mut queue| take_whole_samples(&mut queue, most_bytes))
            .unwrap_or_default()
    }

    fn sounded(&self) {
        let now_ms = self.0.started.elapsed().as_millis() as u64;
        self.0.last_sound_ms.store(now_ms.max(1), Ordering::SeqCst);
    }
}

/// At most `most_bytes` from the front of `queue`, whole samples only.
fn take_whole_samples(queue: &mut VecDeque<u8>, most_bytes: usize) -> Vec<u8> {
    let whole = most_bytes.min(queue.len()) / BYTES_PER_SAMPLE * BYTES_PER_SAMPLE;
    queue.drain(..whole).collect()
}

struct Stream {
    client: IAudioClient,
    render: IAudioRenderClient,
    buffer_frames: u32,
}

fn open_default_speakers() -> Result<Stream, String> {
    let describe =
        |what: &'static str| move |e: windows::core::Error| format!("{what}: {}", e.message());
    // SAFETY: COM calls on a thread that joined the multithreaded apartment.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(describe("cannot list audio devices"))?;
        let device = devices
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(describe("no speakers found"))?;
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(describe("cannot open the speakers"))?;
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
            .map_err(describe("Windows refused the speakers"))?;
        let render: IAudioRenderClient = client
            .GetService()
            .map_err(describe("cannot write to the speakers"))?;
        let buffer_frames = client
            .GetBufferSize()
            .map_err(describe("cannot size the speakers' buffer"))?;
        client
            .Start()
            .map_err(describe("cannot start the speakers"))?;
        Ok(Stream {
            client,
            render,
            buffer_frames,
        })
    }
}

impl Stream {
    fn run(self, voice: &Voice) {
        while !voice.0.stop.load(Ordering::SeqCst) {
            if self.top_up(voice).is_err() {
                break; // speakers unplugged: the conversation goes on in text
            }
            thread::sleep(POLL);
        }
        // SAFETY: the stream this thread started.
        let _ = unsafe { self.client.Stop() };
    }

    /// Fill the free part of the buffer with queued voice.
    fn top_up(&self, voice: &Voice) -> windows::core::Result<()> {
        // SAFETY: GetBuffer's pointer is valid for `frames` frames until the
        // matching ReleaseBuffer, and is written only in between.
        unsafe {
            let padding = self.client.GetCurrentPadding()?;
            if padding > 0 {
                voice.sounded();
            }
            let free = self.buffer_frames.saturating_sub(padding) as usize;
            let pcm = voice.take(free * BYTES_PER_SAMPLE);
            if pcm.is_empty() {
                return Ok(());
            }
            let frames = (pcm.len() / BYTES_PER_SAMPLE) as u32;
            let data = self.render.GetBuffer(frames)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr(), data, pcm.len());
            self.render.ReleaseBuffer(frames, 0)?;
            voice.sounded();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_samples_leave_the_queue() {
        let mut queue: VecDeque<u8> = (0..5).collect();
        assert_eq!(take_whole_samples(&mut queue, 3), vec![0, 1]);
        assert_eq!(take_whole_samples(&mut queue, 10), vec![2, 3]);
        assert_eq!(queue, [4]);
        assert!(take_whole_samples(&mut queue, 10).is_empty());
    }
}
