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
    SPEI_END_SR_STREAM, SPEI_RECOGNITION, SPEI_RESERVED1, SPEI_RESERVED2, SPEVENT,
    SPFM_OPEN_READONLY, SPLO_STATIC, SPRS_ACTIVE, SPRS_INACTIVE, SPRST_ACTIVE, SPRST_INACTIVE,
    SpInprocRecognizer, SpMMAudioIn, SpStream,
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

/// What `HandsFree` heard.
pub enum Event {
    /// A request for the brain: 16-bit mono PCM at `SAMPLE_RATE`.
    Request(Vec<u8>),
    /// "Hey glide" alone: the request may follow.
    Woke,
    /// The input ended (a WAV file read to its end).
    Ended,
}

/// The engine and the wake logic together.
pub struct HandsFree {
    listener: Listener,
    wake: Wake,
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
        }
    }

    /// The next thing to act on, waiting up to `wait`; None when nothing
    /// was heard for glide in that time.
    pub fn next(&mut self, wait: Duration) -> Result<Option<Event>, String> {
        let heard = self.listener.next(wait)?;
        let now = Instant::now();
        let event = match heard {
            Some(Recognized::Ended) => Some(Event::Ended),
            Some(Recognized::Utterance { heard, pcm }) => match self.wake.heard(&heard, now) {
                Next::Send => Some(Event::Request(pcm)),
                Next::AwaitRequest => Some(Event::Woke),
                Next::Ignore => None,
            },
            None => None,
        };
        self.listener.hear_anything(self.wake.is_awaiting(now))?;
        Ok(event)
    }
}

/// What the engine gave: one utterance, or the end of its input.
enum Recognized {
    Utterance { heard: Heard, pcm: Vec<u8> },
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
            set_end_silence(&recognizer)?;
            context
                .SetAudioOptions(SPAO_RETAIN_AUDIO, std::ptr::null(), std::ptr::null())
                .map_err(|e| failed("keep the audio", &e))?;
            let interest = event_mask(&[SPEI_RECOGNITION.0, SPEI_END_SR_STREAM.0]);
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
    if id == SPEI_END_SR_STREAM.0 {
        return Some(Recognized::Ended);
    }
    if id != SPEI_RECOGNITION.0 || event.lParam.0 == 0 {
        return None;
    }
    // SAFETY: a recognition event's lParam is its result, ours to release.
    let result = unsafe { ISpRecoResult::from_raw(event.lParam.0 as *mut c_void) };
    // SAFETY: plain reads of the result.
    match unsafe { utterance(&result) } {
        Ok(heard) => Some(heard),
        Err(e) => {
            eprintln!("hands-free: skipped an utterance: {e}");
            None
        }
    }
}

unsafe fn set_end_silence(recognizer: &ISpRecognizer) -> Result<(), String> {
    let silence = END_SILENCE.as_millis() as i32;
    for property in ["ResponseSpeed", "ComplexResponseSpeed"] {
        let name = HSTRING::from(property);
        let mut now = 0;
        // SAFETY: our own recognizer; `now` outlives the call.
        let set = unsafe {
            recognizer
                .SetPropertyNum(&name, silence)
                .and_then(|()| recognizer.GetPropertyNum(&name, &mut now))
        };
        if set.is_err() || now != silence {
            return Err(format!(
                "Windows speech recognition did not take its {property} setting"
            ));
        }
    }
    Ok(())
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
            pcm: audio(result)?,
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
        let (rate, channels, bits) = (
            (*format).nSamplesPerSec,
            (*format).nChannels,
            (*format).wBitsPerSample,
        );
        CoTaskMemFree(Some(format as *const c_void));
        if channels != 1 || bits != 16 {
            return Err(format!(
                "the speech engine gave {channels}-channel {bits}-bit audio"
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
            if status.is_err() || read == 0 {
                break;
            }
            pcm.extend_from_slice(&buffer[..read as usize]);
        }
        Ok(resample(&pcm, rate, SAMPLE_RATE))
    }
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
