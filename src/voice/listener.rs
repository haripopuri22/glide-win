//! Windows' own speech engine, listening for the wake phrase.
//!
//! The in-process SAPI recognizer that ships with Windows, offline, with a
//! grammar of glide's wake phrases and decoys (`wake.rs`), each alone or
//! followed by more speech. It keeps the audio of each utterance, so what
//! it heard can go to the brain as a push to talk would. While a lone
//! "Hey glide" waits for its request, dictation is on too, so any speech is
//! an utterance. Runs on the thread that made it, with COM initialized
//! there.

use std::ffi::c_void;
use std::path::Path;
use std::time::Duration;

use windows::Win32::Media::Audio::WAVEFORMATEX;
use windows::Win32::Media::Speech::{
    ISpRecoContext, ISpRecoGrammar, ISpRecoResult, ISpRecognizer, ISpStream, SPAO_RETAIN_AUDIO,
    SPEI_END_SR_STREAM, SPEI_RECOGNITION, SPEI_RESERVED1, SPEI_RESERVED2, SPEVENT,
    SPFM_OPEN_READONLY, SPLO_STATIC, SPRS_ACTIVE, SPRS_INACTIVE, SPRST_ACTIVE, SpInprocRecognizer,
    SpMMAudioIn, SpStream,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::core::{HSTRING, IUnknown, Interface, PWSTR};

use super::recording::SAMPLE_RATE;
use super::wake::{DECOYS, Heard, WAKE_PHRASES, resample};

/// Silence that ends an utterance. Shorter cut off a request said with a
/// pause in it ("open Notepad ... and type hello").
const END_SILENCE: Duration = Duration::from_millis(800);
const WAKE_GRAMMAR: u64 = 1;
const DICTATION_GRAMMAR: u64 = 2;

/// One utterance the engine recognized, with its audio at the brain's rate.
pub struct Utterance {
    pub heard: Heard,
    /// 16-bit mono PCM at `SAMPLE_RATE`.
    pub pcm: Vec<u8>,
}

pub enum Event {
    Heard(Utterance),
    /// The input ended (a WAV file read to its end).
    Ended,
}

pub struct Listener {
    recognizer: ISpRecognizer,
    context: ISpRecoContext,
    _wake: ISpRecoGrammar,
    dictation: ISpRecoGrammar,
}

impl Listener {
    /// Listen to the default microphone.
    pub fn on_microphone() -> Result<Self, String> {
        // SAFETY: COM is initialized on this thread (the caller's duty).
        let audio: IUnknown = unsafe { CoCreateInstance(&SpMMAudioIn, None, CLSCTX_ALL) }
            .map_err(|e| failed("open the microphone", &e))?;
        Self::start(&audio)
    }

    /// Listen to a WAV file instead, as tests do.
    pub fn on_wav(path: &Path) -> Result<Self, String> {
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
            let silence = END_SILENCE.as_millis() as i32;
            for property in ["ResponseSpeed", "ComplexResponseSpeed"] {
                let _ = recognizer.SetPropertyNum(&HSTRING::from(property), silence);
            }
            let context = recognizer
                .CreateRecoContext()
                .map_err(|e| failed("start Windows speech recognition", &e))?;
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
            })
        }
    }

    /// Hear any speech as an utterance (while a request is awaited), or
    /// only the grammar's phrases.
    pub fn hear_anything(&mut self, on: bool) -> Result<(), String> {
        let state = if on { SPRS_ACTIVE } else { SPRS_INACTIVE };
        // SAFETY: our own grammar.
        unsafe { self.dictation.SetDictationState(state) }
            .map_err(|e| failed("switch dictation", &e))
    }

    /// The next result, waiting up to `wait`; None when there was none.
    pub fn next(&mut self, wait: Duration) -> Result<Option<Event>, String> {
        // SAFETY: our own context; each fetched event is consumed once.
        unsafe {
            let mut event = self.fetch()?;
            if event.is_none() {
                let _ = self.context.WaitForNotifyEvent(wait.as_millis() as u32);
                event = self.fetch()?;
            }
            event.map(|event| self.read(event)).transpose()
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

    unsafe fn read(&self, event: SPEVENT) -> Result<Event, String> {
        let id = event._bitfield & 0xFFFF;
        if id == SPEI_END_SR_STREAM.0 {
            return Ok(Event::Ended);
        }
        // SAFETY: a recognition event's lParam is its result, ours to release.
        let result = unsafe { ISpRecoResult::from_raw(event.lParam.0 as *mut c_void) };
        if id != SPEI_RECOGNITION.0 {
            return Ok(Event::Ended);
        }
        // SAFETY: plain reads of the result.
        unsafe { utterance(&result) }.map(Event::Heard)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: our own recognizer; stops it listening.
        let _ = unsafe {
            self.recognizer
                .SetRecoState(windows::Win32::Media::Speech::SPRST_INACTIVE)
        };
    }
}

/// SAPI's SPFEI(): the events wanted, plus the two flag bits it checks.
fn event_mask(events: &[i32]) -> u64 {
    let flags = (1u64 << SPEI_RESERVED1.0) | (1u64 << SPEI_RESERVED2.0);
    events.iter().fold(flags, |mask, id| mask | (1u64 << id))
}

/// The wake phrases and decoys, alone or followed by more speech.
fn grammar_xml() -> String {
    let phrases: String = WAKE_PHRASES
        .iter()
        .chain(DECOYS.iter())
        .map(|phrase| format!("<P>{phrase}</P>"))
        .collect();
    format!(
        "<GRAMMAR LANGID=\"409\"><RULE NAME=\"wake\" TOPLEVEL=\"ACTIVE\"><L>{phrases}</L><O><WILDCARD/></O></RULE></GRAMMAR>"
    )
}

unsafe fn load_wake_grammar(context: &ISpRecoContext) -> Result<ISpRecoGrammar, String> {
    let file = std::env::temp_dir().join(format!("glide-wake-{}.xml", std::process::id()));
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
    loaded.map_err(|e| failed("load the wake phrase", &e))
}

unsafe fn utterance(result: &ISpRecoResult) -> Result<Utterance, String> {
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
        let words = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as *const c_void));
        Ok(Utterance {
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
    fn the_grammar_holds_every_wake_phrase_and_decoy_with_an_optional_wildcard() {
        let xml = grammar_xml();
        for phrase in WAKE_PHRASES.iter().chain(DECOYS.iter()) {
            assert!(xml.contains(&format!("<P>{phrase}</P>")), "{phrase}");
        }
        assert!(xml.contains("<O><WILDCARD/></O>"));
    }

    /// Windows' engine over Windows' own voice: needs both installed, so
    /// run by hand: `cargo test --lib listener -- --ignored`.
    mod engine {
        use super::super::*;
        use crate::voice::wake::{Next, Wake};
        use std::time::Instant;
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

        /// What the wake logic made of each utterance in `xml`, spoken.
        fn nexts(xml: &str) -> Vec<(Next, Duration)> {
            // SAFETY: COM for this test thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let path = std::env::temp_dir().join(format!(
                "glide-wake-test-{}-{:?}.wav",
                std::process::id(),
                std::thread::current().id()
            ));
            speak(xml, &path);
            let mut listener = Listener::on_wav(&path).unwrap();
            let mut wake = Wake::default();
            let mut out = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(30);
            while Instant::now() < deadline {
                match listener.next(Duration::from_millis(500)).unwrap() {
                    Some(Event::Heard(utterance)) => {
                        let next = wake.heard(&utterance.heard, Instant::now());
                        listener.hear_anything(next == Next::AwaitRequest).unwrap();
                        let samples = utterance.pcm.len() as u64 / 2;
                        let length = Duration::from_millis(samples * 1000 / u64::from(SAMPLE_RATE));
                        out.push((next, length));
                    }
                    Some(Event::Ended) => break,
                    None => {}
                }
            }
            drop(listener);
            let _ = std::fs::remove_file(&path);
            out
        }

        #[test]
        #[ignore = "needs Windows' speech engine and voices"]
        fn the_wake_phrase_and_request_are_sent_with_their_audio() {
            let heard = nexts("Hey glide, open Notepad.");
            assert_eq!(heard.len(), 1, "{heard:?}");
            assert_eq!(heard[0].0, Next::Send);
            assert!(heard[0].1 > Duration::from_millis(1200), "{heard:?}");
        }

        #[test]
        #[ignore = "needs Windows' speech engine and voices"]
        fn near_sounding_speech_sends_nothing() {
            for xml in [
                "Hey Clyde, are you coming tonight?",
                "Okay so the plan is to ship it on Friday.",
                "Open Notepad and type hello world.",
            ] {
                let heard = nexts(xml);
                assert!(
                    heard.iter().all(|(next, _)| *next == Next::Ignore),
                    "{xml}: {heard:?}"
                );
            }
        }

        #[test]
        #[ignore = "needs Windows' speech engine and voices"]
        fn a_lone_wake_phrase_waits_for_the_request() {
            let heard = nexts("Hey glide. <silence msec=\"1500\"/> Open Notepad.");
            assert_eq!(
                heard.first().map(|h| h.0),
                Some(Next::AwaitRequest),
                "{heard:?}"
            );
            assert_eq!(heard.last().map(|h| h.0), Some(Next::Send), "{heard:?}");
        }
    }

    #[test]
    fn the_event_mask_carries_sapi_s_check_bits() {
        assert_eq!(event_mask(&[38]), (1 << 30) | (1 << 33) | (1 << 38));
    }
}
