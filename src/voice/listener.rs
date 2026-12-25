//! Windows' own speech engine, listening for the wake phrase.
//!
//! The in-process SAPI recognizer that ships with Windows, offline, with a
//! grammar of glide's wake phrase and decoys (`wake.rs`), each alone or
//! followed by more speech. It keeps the audio of each utterance, so what
//! it heard can go to the brain as a push to talk would. `HandsFree` puts
//! it together with the wake logic: while a lone "Hey glide" waits for its
//! request, dictation is on too, so any speech is an utterance; when the
//! wait ends, it is off again. Runs on the thread that made it, with COM
//! initialized there.

use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::WAVEFORMATEX;
use windows::Win32::Media::Speech::{
    ISpRecoContext, ISpRecoGrammar, ISpRecoResult, ISpRecognizer, ISpStream, SPAO_RETAIN_AUDIO,
    SPEI_END_SR_STREAM, SPEI_FALSE_RECOGNITION, SPEI_PHRASE_START, SPEI_RECOGNITION,
    SPEI_RESERVED1, SPEI_RESERVED2, SPEVENT, SPFM_OPEN_READONLY, SPLO_STATIC, SPRS_ACTIVE,
    SPRS_INACTIVE, SPRST_ACTIVE, SPRST_INACTIVE, SpInprocRecognizer, SpMMAudioIn, SpStream,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::core::{HSTRING, IUnknown, Interface, PWSTR};

use super::recording::SAMPLE_RATE;
use super::wake::{DECOYS, Heard, Next, WAKE_PHRASES, Wake, resample};

/// Silence that ends an utterance. Shorter cut off a request said with a
/// pause in it ("open Notepad ... and type hello").
const END_SILENCE: Duration = Duration::from_millis(800);
const WAKE_GRAMMAR: u64 = 1;
const DICTATION_GRAMMAR: u64 = 2;
/// The grammar is English (United States): its phrases are English words.
const ENGLISH_US: &str = "409";
/// Speech longer than this with no result is taken to have ended. The
/// engine gives every speech start a result or a false one; this is only
/// for one it never gives, so a lost start holds the wait no longer.
const LONGEST_UTTERANCE: Duration = Duration::from_secs(12);
/// WAVEFORMATEX format tags of plain PCM.
const PCM_FORMATS: [u16; 2] = [1, 0xFFFE];

/// What `HandsFree` heard.
pub enum Event {
    /// A request for the brain: 16-bit mono PCM at `SAMPLE_RATE`.
    Request(Vec<u8>),
    /// "Hey glide" alone: the request may follow.
    Woke,
    /// The wait after "Hey glide" alone ran out with no request.
    NoRequest,
    /// A request was heard, but its audio could not be read.
    Unheard(String),
    /// The input ended (a WAV file read to its end).
    Ended,
}

/// The engine and the wake logic together.
pub struct HandsFree {
    listener: Listener,
    wake: Wake,
    /// When the speech now being heard began, until its result comes.
    speaking_since: Option<Instant>,
    /// Whether a request was awaited after the last call.
    awaiting: bool,
}

impl HandsFree {
    /// Listen to the default microphone.
    pub fn on_microphone() -> Result<Self, String> {
        Listener::on_microphone().map(Self::new)
    }

    /// Listen to a WAV file instead, as tests do.
    pub fn on_wav(path: &Path) -> Result<Self, String> {
        Listener::on_wav(path).map(Self::new)
    }

    fn new(listener: Listener) -> Self {
        Self {
            listener,
            wake: Wake::default(),
            speaking_since: None,
            awaiting: false,
        }
    }

    /// The next thing to act on, waiting up to `wait`; None when nothing
    /// was heard for glide in that time. Call it again at once, whatever
    /// was heard: the wait for a request runs on the time each event is
    /// taken here, and dictation switches only here. A file is read faster
    /// than it would be said, so over a WAV the wait is wall-clock time.
    pub fn next(&mut self, wait: Duration) -> Result<Option<Event>, String> {
        let event = match self.listener.next(wait)? {
            Some(Recognized::SpeechStarted) => {
                self.speaking_since = Some(Instant::now());
                None
            }
            Some(Recognized::Unrecognized) => {
                self.speaking_since = None;
                None
            }
            Some(Recognized::Unreadable(why)) => {
                // While a request is awaited it was likely the request;
                // otherwise most likely not for glide.
                let began = self.speech_began();
                if self.wake.is_awaiting(began) {
                    self.wake.stop_waiting();
                    Some(Event::Unheard(why))
                } else {
                    eprintln!("hands-free: skipped an utterance: {why}");
                    None
                }
            }
            Some(Recognized::Utterance { heard, pcm }) => {
                // Judged by when it was said: a request begun in the wait
                // counts, however long it takes to say.
                let said = self.speech_began();
                match (self.wake.heard(&heard, said), pcm) {
                    (Next::Send, Ok(pcm)) => Some(Event::Request(pcm)),
                    (Next::Send, Err(why)) => Some(Event::Unheard(why)),
                    (Next::AwaitRequest, _) => Some(Event::Woke),
                    (Next::Ignore, _) => None,
                }
            }
            Some(Recognized::Ended) => {
                self.speaking_since = None;
                Some(Event::Ended)
            }
            None => None,
        };
        // Dictation is on from here, as soon as the wake phrase is heard.
        // Known limit: a request begun before the engine takes the switch
        // (a moment after the silence that ended "Hey glide") is not
        // heard; the wait then ends with NoRequest, to say it again.
        let awaiting = self.is_awaiting();
        let was_awaiting = std::mem::replace(&mut self.awaiting, awaiting);
        if let Err(e) = self.listener.hear_anything(self.awaiting) {
            // Tried again on the next call; what was heard is not lost.
            eprintln!("hands-free: {e}");
        }
        Ok(event.or_else(|| (was_awaiting && !self.awaiting).then_some(Event::NoRequest)))
    }

    /// Take the next speech as a request, with no wake phrase: a task just
    /// ended. Dictation goes on now; the wait ends as a lone wake phrase's.
    pub fn await_follow_up(&mut self) {
        self.wake.await_follow_up(Instant::now());
        self.awaiting = true;
        if let Err(e) = self.listener.hear_anything(true) {
            // Tried again on the next call to `next`.
            eprintln!("hands-free: {e}");
        }
    }

    /// The follow-up is no longer awaited: dictation goes off, with no
    /// NoRequest for it.
    pub fn end_follow_up(&mut self) {
        self.wake.stop_waiting();
        self.awaiting = false;
        if let Err(e) = self.listener.hear_anything(false) {
            eprintln!("hands-free: {e}");
        }
    }

    /// A request may still come: the wait is on, or speech begun in it
    /// is still being said.
    fn is_awaiting(&self) -> bool {
        self.wake
            .is_awaiting(self.speech_start().unwrap_or_else(Instant::now))
    }

    /// When the utterance just heard began, which ends it.
    fn speech_began(&mut self) -> Instant {
        let began = self.speech_start().unwrap_or_else(Instant::now);
        self.speaking_since = None;
        began
    }

    /// When the speech now being heard began; None after longer than any
    /// utterance takes, as when the engine gave no result for it.
    fn speech_start(&self) -> Option<Instant> {
        self.speaking_since
            .filter(|since| since.elapsed() < LONGEST_UTTERANCE)
    }
}

/// Whether hands-free can listen on this PC: Windows' engine starts with
/// glide's grammar, over a moment of silence rather than the microphone.
/// COM must be initialized on this thread.
pub fn engine_ready() -> Result<(), String> {
    let mut silence = super::Recording::new();
    silence.push(&[0; SAMPLE_RATE as usize / 5]);
    let file = std::env::temp_dir().join(format!("glide-engine-check-{}.wav", std::process::id()));
    std::fs::write(&file, silence.to_wav())
        .map_err(|e| format!("cannot write a test sound: {e}"))?;
    let started = Listener::on_wav(&file).map(drop);
    let _ = std::fs::remove_file(&file);
    started
}

/// What the engine gave.
enum Recognized {
    /// Someone began speaking.
    SpeechStarted,
    /// The speech ended in nothing the engine could make out.
    Unrecognized,
    /// The engine made out something, but its result could not be read.
    Unreadable(String),
    Utterance {
        heard: Heard,
        /// Its audio, or why it could not be read (a wake phrase alone
        /// needs none).
        pcm: Result<Vec<u8>, String>,
    },
    /// The end of the input.
    Ended,
}

struct Listener {
    recognizer: ISpRecognizer,
    context: ISpRecoContext,
    _wake: ISpRecoGrammar,
    dictation: ISpRecoGrammar,
    dictating: bool,
}

impl Listener {
    fn on_microphone() -> Result<Self, String> {
        // SAFETY: COM is initialized on this thread (the caller's duty).
        let audio: IUnknown = unsafe { CoCreateInstance(&SpMMAudioIn, None, CLSCTX_ALL) }
            .map_err(|e| failed("open the microphone", &e))?;
        Self::start(&audio)
    }

    fn on_wav(path: &Path) -> Result<Self, String> {
        // SAFETY: as above; the stream reads the file it is bound to.
        let stream: ISpStream = unsafe {
            let stream: ISpStream = CoCreateInstance(&SpStream, None, CLSCTX_ALL)
                .map_err(|e| failed("make a stream", &e))?;
            stream
                .BindToFile(&HSTRING::from(path), SPFM_OPEN_READONLY, None, None, 0)
                .map_err(|e| failed("read the WAV file", &e))?;
            stream
        };
        Self::start(&stream.cast().map_err(|e| failed("read the WAV file", &e))?)
    }

    fn start(input: &IUnknown) -> Result<Self, String> {
        // SAFETY: COM calls on this thread with objects made here.
        unsafe {
            let recognizer: ISpRecognizer = CoCreateInstance(&SpInprocRecognizer, None, CLSCTX_ALL)
                .map_err(|e| failed("start Windows speech recognition", &e))?;
            recognizer
                .SetInput(input, true)
                .map_err(|e| failed("listen to the input", &e))?;
            // The engine loads with the context: its settings come after.
            let context = recognizer
                .CreateRecoContext()
                .map_err(|e| failed("start Windows speech recognition", &e))?;
            set_end_silence(&recognizer);
            context
                .SetAudioOptions(SPAO_RETAIN_AUDIO, std::ptr::null(), std::ptr::null())
                .map_err(|e| failed("keep the audio", &e))?;
            let interest = event_mask(&[
                SPEI_PHRASE_START.0,
                SPEI_RECOGNITION.0,
                SPEI_FALSE_RECOGNITION.0,
                SPEI_END_SR_STREAM.0,
            ]);
            context
                .SetInterest(interest, interest)
                .map_err(|e| failed("listen for results", &e))?;
            context
                .SetNotifyWin32Event()
                .map_err(|e| failed("listen for results", &e))?;
            let wake = load_wake_grammar(&context)?;
            let dictation = context
                .CreateGrammar(DICTATION_GRAMMAR)
                .and_then(|g| g.LoadDictation(None, SPLO_STATIC).map(|()| g))
                .map_err(|e| failed("load dictation", &e))?;
            dictation
                .SetDictationState(SPRS_INACTIVE)
                .map_err(|e| failed("load dictation", &e))?;
            recognizer
                .SetRecoState(SPRST_ACTIVE)
                .map_err(|e| failed("start listening", &e))?;
            Ok(Self {
                recognizer,
                context,
                _wake: wake,
                dictation,
                dictating: false,
            })
        }
    }

    /// Hear any speech as an utterance (while a request is awaited), or
    /// only the grammar's phrases.
    fn hear_anything(&mut self, on: bool) -> Result<(), String> {
        if on == self.dictating {
            return Ok(());
        }
        let state = if on { SPRS_ACTIVE } else { SPRS_INACTIVE };
        // SAFETY: our own grammar.
        unsafe { self.dictation.SetDictationState(state) }
            .map_err(|e| failed("switch dictation", &e))?;
        self.dictating = on;
        Ok(())
    }

    /// The next utterance or the end of the input, waiting up to `wait`.
    /// An utterance that cannot be read is skipped; listening goes on.
    fn next(&mut self, wait: Duration) -> Result<Option<Recognized>, String> {
        let deadline = Instant::now() + wait;
        loop {
            // SAFETY: our own context; each event is taken once.
            while let Some(event) = unsafe { self.fetch()? } {
                if let Some(heard) = unsafe { read(event) } {
                    return Ok(Some(heard));
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            // SAFETY: as above.
            let _ = unsafe { self.context.WaitForNotifyEvent(left.as_millis() as u32) };
            if Instant::now() >= deadline {
                // SAFETY: as above.
                return Ok(unsafe { self.fetch()? }.and_then(|event| unsafe { read(event) }));
            }
        }
    }

    unsafe fn fetch(&self) -> Result<Option<SPEVENT>, String> {
        let mut event = SPEVENT::default();
        let mut fetched = 0;
        // SAFETY: room for one event.
        unsafe { self.context.GetEvents(1, &mut event, &mut fetched) }
            .map_err(|e| failed("read a result", &e))?;
        Ok((fetched == 1).then_some(event))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: our own recognizer; stops it listening.
        let _ = unsafe { self.recognizer.SetRecoState(SPRST_INACTIVE) };
    }
}

/// An event as `Recognized`: a recognition, read, or the end of the input. None
/// for any other event, and for a result that could not be read.
unsafe fn read(event: SPEVENT) -> Option<Recognized> {
    let id = event._bitfield & 0xFFFF;
    if id == SPEI_PHRASE_START.0 {
        return Some(Recognized::SpeechStarted);
    }
    if id == SPEI_END_SR_STREAM.0 {
        return Some(Recognized::Ended);
    }
    if id == SPEI_FALSE_RECOGNITION.0 {
        if event.lParam.0 != 0 {
            // SAFETY: its lParam is a result too, ours to release.
            drop(unsafe { ISpRecoResult::from_raw(event.lParam.0 as *mut c_void) });
        }
        return Some(Recognized::Unrecognized);
    }
    if id != SPEI_RECOGNITION.0 {
        return None;
    }
    if event.lParam.0 == 0 {
        return Some(Recognized::Unrecognized);
    }
    // SAFETY: a recognition event's lParam is its result, ours to release.
    let result = unsafe { ISpRecoResult::from_raw(event.lParam.0 as *mut c_void) };
    // SAFETY: plain reads of the result.
    match unsafe { utterance(&result) } {
        Ok(heard) => Some(heard),
        Err(why) => Some(Recognized::Unreadable(why)),
    }
}

/// Best effort: an engine that does not take it ends utterances at its own
/// silence, which can cut a request said with a pause in two.
unsafe fn set_end_silence(recognizer: &ISpRecognizer) {
    let silence = END_SILENCE.as_millis() as i32;
    for property in ["ResponseSpeed", "ComplexResponseSpeed"] {
        let name = HSTRING::from(property);
        let mut taken = 0;
        // SAFETY: our own recognizer; `taken` outlives the call.
        let set = unsafe {
            recognizer
                .SetPropertyNum(&name, silence)
                .and_then(|()| recognizer.GetPropertyNum(&name, &mut taken))
        };
        if set.is_err() || taken < silence {
            eprintln!("hands-free: the speech engine kept its own {property} ({taken} ms)");
        }
    }
}

/// SAPI's SPFEI(): the events wanted, plus the two flag bits it checks.
fn event_mask(events: &[i32]) -> u64 {
    let flags = (1u64 << SPEI_RESERVED1.0) | (1u64 << SPEI_RESERVED2.0);
    events.iter().fold(flags, |mask, id| mask | (1u64 << id))
}

/// The wake phrase and decoys, alone or followed by more speech.
fn grammar_xml() -> String {
    let phrases: String = WAKE_PHRASES
        .iter()
        .chain(DECOYS.iter())
        .map(|phrase| format!("<P>{phrase}</P>"))
        .collect();
    format!(
        "<GRAMMAR LANGID=\"{ENGLISH_US}\"><RULE NAME=\"wake\" TOPLEVEL=\"ACTIVE\"><L>{phrases}</L><O><WILDCARD/></O></RULE></GRAMMAR>"
    )
}

unsafe fn load_wake_grammar(context: &ISpRecoContext) -> Result<ISpRecoGrammar, String> {
    static LOADED: AtomicUsize = AtomicUsize::new(0);
    let file = std::env::temp_dir().join(format!(
        "glide-wake-{}-{}.xml",
        std::process::id(),
        LOADED.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&file, grammar_xml())
        .map_err(|e| format!("cannot write the wake grammar: {e}"))?;
    // SAFETY: COM calls with a grammar file this process wrote.
    let loaded = unsafe {
        context.CreateGrammar(WAKE_GRAMMAR).and_then(|grammar| {
            grammar.LoadCmdFromFile(&HSTRING::from(file.as_path()), SPLO_STATIC)?;
            grammar.SetRuleState(None, std::ptr::null_mut(), SPRS_ACTIVE)?;
            Ok(grammar)
        })
    };
    let _ = std::fs::remove_file(&file);
    loaded.map_err(|e| {
        format!(
            "Windows speech recognition could not load \"Hey glide\" ({}): hands-free needs \
             Windows' English (United States) speech recognizer, in Settings > Time & language > Speech",
            e.message()
        )
    })
}

unsafe fn utterance(result: &ISpRecoResult) -> Result<Recognized, String> {
    // SAFETY: the caller's result; each CoTaskMem block is freed once.
    unsafe {
        let phrase = result
            .GetPhrase()
            .map_err(|e| failed("read a result", &e))?;
        if phrase.is_null() {
            return Err("the speech engine gave a result with no phrase".into());
        }
        let grammar = (*phrase).Base.ullGrammarID;
        let confidence = (*phrase).Base.Rule.SREngineConfidence;
        CoTaskMemFree(Some(phrase as *const c_void));
        let mut text = PWSTR::null();
        result
            .GetText(u32::MAX, u32::MAX, false, &mut text, None)
            .map_err(|e| failed("read a result", &e))?;
        let words = if text.is_null() {
            String::new()
        } else {
            let words = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0 as *const c_void));
            words
        };
        Ok(Recognized::Utterance {
            heard: Heard::from_engine(&words, grammar == WAKE_GRAMMAR, confidence),
            pcm: audio(result),
        })
    }
}

/// The utterance's retained audio at the brain's rate.
unsafe fn audio(result: &ISpRecoResult) -> Result<Vec<u8>, String> {
    // SAFETY: the stream is read to its end; its format block is freed once.
    unsafe {
        let stream = result
            .GetAudio(0, 0)
            .map_err(|e| failed("read the audio", &e))?;
        let mut format_id = windows::core::GUID::zeroed();
        // SAPI writes the format id: a pointer from a mutable place, though
        // the binding types it as const.
        let format: *mut WAVEFORMATEX = stream
            .GetFormat((&raw mut format_id).cast_const())
            .map_err(|e| failed("read the audio format", &e))?;
        if format.is_null() {
            return Err("the speech engine gave audio of no known format".into());
        }
        let (tag, rate, channels, bits) = (
            (*format).wFormatTag,
            (*format).nSamplesPerSec,
            (*format).nChannels,
            (*format).wBitsPerSample,
        );
        CoTaskMemFree(Some(format as *const c_void));
        if !PCM_FORMATS.contains(&tag) {
            return Err(format!(
                "the speech engine gave audio of format {tag}, not PCM"
            ));
        }
        let mut pcm = Vec::new();
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let mut read = 0u32;
            let status = stream.Read(
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                Some(&mut read),
            );
            status.ok().map_err(|e| failed("read the audio", &e))?;
            if read == 0 {
                break;
            }
            pcm.extend_from_slice(&buffer[..read as usize]);
        }
        let mono = mono_16_bit(&pcm, channels, bits)?;
        Ok(resample(&mono, rate, SAMPLE_RATE))
    }
}

/// PCM of 8 or 16 bits, of any channel count, as 16-bit mono: the
/// channels' average.
fn mono_16_bit(pcm: &[u8], channels: u16, bits: u16) -> Result<Vec<u8>, String> {
    let sample = |bytes: &[u8]| -> i32 {
        match bits {
            8 => (i32::from(bytes[0]) - 128) << 8,
            _ => i32::from(i16::from_le_bytes([bytes[0], bytes[1]])),
        }
    };
    if !matches!(bits, 8 | 16) || channels == 0 {
        return Err(format!(
            "the speech engine gave {channels}-channel {bits}-bit audio"
        ));
    }
    let frame = usize::from(channels) * usize::from(bits / 8);
    Ok(pcm
        .chunks_exact(frame)
        .flat_map(|frame| {
            let sum: i32 = frame.chunks_exact(usize::from(bits / 8)).map(sample).sum();
            ((sum / i32::from(channels)) as i16).to_le_bytes()
        })
        .collect())
}

fn failed(what: &str, error: &windows::core::Error) -> String {
    format!(
        "Windows speech recognition could not {what}: {}",
        error.message()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grammar_holds_the_wake_phrase_and_every_decoy_with_an_optional_wildcard() {
        let xml = grammar_xml();
        for phrase in WAKE_PHRASES.iter().chain(DECOYS.iter()) {
            assert!(xml.contains(&format!("<P>{phrase}</P>")), "{phrase}");
        }
        assert!(xml.contains("<O><WILDCARD/></O>"));
    }

    #[test]
    fn audio_of_any_channels_and_8_or_16_bits_becomes_16_bit_mono() {
        let samples = |pcm: Vec<u8>| -> Vec<i16> {
            pcm.chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect()
        };
        let stereo: Vec<u8> = [100i16, 300, -50, -150]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        assert_eq!(samples(mono_16_bit(&stereo, 2, 16).unwrap()), [200, -100]);
        assert_eq!(
            samples(mono_16_bit(&[128, 255, 0], 1, 8).unwrap()),
            [0, 127 << 8, -128 << 8]
        );
        assert!(mono_16_bit(&[0; 6], 1, 24).is_err());
    }

    #[test]
    fn the_event_mask_carries_sapi_s_check_bits() {
        assert_eq!(event_mask(&[38]), (1 << 30) | (1 << 33) | (1 << 38));
    }

    /// Windows' engine over Windows' own voice: needs both installed, so
    /// run by hand: `cargo test --lib listener -- --ignored`.
    mod engine {
        use super::super::*;
        use windows::Win32::Media::Speech::{ISpVoice, SPF_IS_XML, SPFM_CREATE_ALWAYS, SpVoice};
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        use windows::core::GUID;

        /// SAPI's SPDFID_WaveFormatEx.
        const WAVE_FORMAT_EX: GUID = GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);

        fn speak(xml: &str, path: &Path) {
            let format = WAVEFORMATEX {
                wFormatTag: 1,
                nChannels: 1,
                nSamplesPerSec: 16_000,
                nAvgBytesPerSec: 32_000,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            // SAFETY: COM objects of this thread, the file closed before use.
            unsafe {
                let stream: ISpStream = CoCreateInstance(&SpStream, None, CLSCTX_ALL).unwrap();
                stream
                    .BindToFile(
                        &HSTRING::from(path),
                        SPFM_CREATE_ALWAYS,
                        Some(&WAVE_FORMAT_EX),
                        Some(&format),
                        0,
                    )
                    .unwrap();
                let voice: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL).unwrap();
                voice.SetOutput(&stream, true).unwrap();
                voice
                    .Speak(&HSTRING::from(xml), SPF_IS_XML.0 as u32, None)
                    .unwrap();
                stream.Close().unwrap();
            }
        }

        #[derive(Debug, PartialEq)]
        enum Got {
            Request(Duration),
            Woke,
            NoRequest,
        }

        /// What hands-free made of `xml`, spoken.
        fn heard(xml: &str) -> Vec<Got> {
            // SAFETY: COM for this test thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let path = std::env::temp_dir().join(format!(
                "glide-wake-test-{}-{:?}.wav",
                std::process::id(),
                std::thread::current().id()
            ));
            speak(xml, &path);
            let mut hands_free = HandsFree::on_wav(&path).unwrap();
            let mut got = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(30);
            while Instant::now() < deadline {
                match hands_free.next(Duration::from_millis(500)).unwrap() {
                    Some(Event::Request(pcm)) => {
                        let samples = pcm.len() as u64 / 2;
                        got.push(Got::Request(Duration::from_millis(
                            samples * 1000 / u64::from(SAMPLE_RATE),
                        )));
                    }
                    Some(Event::Woke) => got.push(Got::Woke),
                    Some(Event::NoRequest) => got.push(Got::NoRequest),
                    Some(Event::Unheard(why)) => panic!("{why}"),
                    Some(Event::Ended) => break,
                    None => {}
                }
            }
            drop(hands_free);
            let _ = std::fs::remove_file(&path);
            got
        }

        fn longer_than(got: &[Got], least: Duration) -> bool {
            matches!(got, [Got::Request(length)] if *length > least)
        }

        #[test]
        #[ignore = "needs Windows' speech engine and voices"]
        fn the_wake_phrase_and_request_are_sent_with_their_audio() {
            let got = heard("Hey glide, open Notepad.");
            assert!(longer_than(&got, Duration::from_millis(1200)), "{got:?}");
        }

        #[test]
        #[ignore = "needs Windows' speech engine and voices"]
        fn a_request_with_a_pause_in_it_stays_whole() {
            let got =
                heard("Hey glide, open Notepad <silence msec=\"600\"/> and type hello world.");
            assert!(longer_than(&got, Duration::from_millis(3000)), "{got:?}");
        }

        #[test]
        #[ignore = "needs Windows' speech engine and voices"]
        fn near_sounding_speech_sends_nothing() {
            for xml in [
                "Hey Clyde, are you coming tonight?",
                "Okay so the plan is to ship it on Friday.",
                "Open Notepad and type hello world.",
            ] {
                assert_eq!(heard(xml), [], "{xml}");
            }
        }

        #[test]
        #[ignore = "needs Windows' speech engine and voices"]
        fn a_lone_wake_phrase_waits_for_the_request() {
            let got = heard("Hey glide. <silence msec=\"1500\"/> Open Notepad.");
            assert!(
                matches!(got.as_slice(), [Got::Woke, Got::Request(_)]),
                "{got:?}"
            );
        }
    }
}
