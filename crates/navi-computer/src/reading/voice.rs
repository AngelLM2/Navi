//! The voices of Windows (SAPI): the system's own, and those of other makers that a person installed. They
//! speak by themselves, in their own threads, and tell which word they are at.
#![allow(unsafe_code)]

use windows::Win32::Globalization::LCIDToLocaleName;
use windows::Win32::Media::Speech::{
    ISpObjectToken, ISpObjectTokenCategory, ISpVoice, SPCAT_VOICES, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK,
    SPRS_DONE, SPVOICESTATUS, SpObjectTokenCategory, SpVoice,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::core::{HRESULT, HSTRING, PCWSTR, PWSTR, w};

use super::{Manner, Tongue, Voice, VoiceInfo, text};

/// Where Windows keeps the voices it got since version 10: there are more of them than in the old place.
const NEW_ONES: PCWSTR = w!(r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech_OneCore\Voices");
const NO_SOUND: HRESULT = HRESULT(0x8004_503A_u32.cast_signed());

pub(super) struct WindowsVoice {
    voice: ISpVoice,
    voices: Vec<(VoiceInfo, ISpObjectToken)>,
    /// The one in use, by its place in that list.
    chosen: Option<usize>,
    /// The letter each unit of the text being said belongs to: Windows counts in units of 16 bits.
    letters: Vec<usize>,
    stream: u32,
    paused: bool,
}

impl WindowsVoice {
    pub(super) fn new() -> Result<Self, String> {
        // SAFETY: COM was started in this thread.
        let voice: ISpVoice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL) }
            .map_err(|error| format!("este Windows não tem voz para ler: {error}"))?;
        Ok(Self { voice, voices: Vec::new(), chosen: None, letters: Vec::new(), stream: 0, paused: false })
    }

    /// As they are now: one may have been added since the last time.
    pub(super) fn voices(&mut self) -> Vec<VoiceInfo> {
        let mut found: Vec<(VoiceInfo, ISpObjectToken)> = Vec::new();
        for place in [SPCAT_VOICES, NEW_ONES] {
            // What is not there has no voices.
            for (voice, token) in list(place).unwrap_or_default() {
                if !found.iter().any(|(other, _)| other.name == voice.name && other.language == voice.language) {
                    found.push((voice, token));
                }
            }
        }
        self.voices = found;
        self.chosen = None;
        self.voices.iter().map(|(voice, _)| voice.clone()).collect()
    }

    /// Before a new reading: the voices that are there now, in what the person hears by now.
    pub(super) fn begin(&mut self) {
        self.voices();
        // SAFETY: without an object, it is the sound output that Windows uses. If there is none, speaking says so.
        let _ = unsafe { self.voice.SetOutput(None, true) };
    }

    fn choose(&mut self, tongue: Tongue, manner: &Manner) -> Result<(), String> {
        let voices: Vec<&VoiceInfo> = self.voices.iter().map(|(voice, _)| voice).collect();
        let wanted = tongue.voice(&voices, &manner.voice)?;
        if self.chosen != Some(wanted) {
            // SAFETY: a voice that Windows itself listed.
            unsafe { self.voice.SetVoice(&self.voices[wanted].1) }.map_err(|error| error.message())?;
            self.chosen = Some(wanted);
        }
        Ok(())
    }

    fn resume(&mut self) {
        if std::mem::take(&mut self.paused) {
            // SAFETY: an order to a voice of ours. Without sound there is nothing to resume.
            let _ = unsafe { self.voice.Resume() };
        }
    }
}

impl Voice for WindowsVoice {
    fn say(&mut self, words: &str, tongue: Tongue, manner: &Manner) -> Result<(), String> {
        self.choose(tongue, manner)?;
        self.hurry(manner.speed);
        self.resume();
        self.letters = words.chars().enumerate().flat_map(|(at, letter)| vec![at; letter.len_utf16()]).collect();
        let said = HSTRING::from(text::speakable(words));
        let how = SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0 | SPF_IS_NOT_XML.0;
        let mut stream = 0;
        // SAFETY: speaking by itself, the voice keeps a copy of the text; the number is written during the call.
        unsafe { self.voice.Speak(&said, how.cast_unsigned(), Some(&raw mut stream)) }.map_err(|error| why(&error))?;
        self.stream = stream;
        Ok(())
    }

    fn at(&mut self) -> Result<Option<usize>, String> {
        let mut status = SPVOICESTATUS::default();
        // SAFETY: `status` is written during the call; the other is not asked for.
        unsafe { self.voice.GetStatus(&raw mut status, std::ptr::null_mut()) }.map_err(|error| why(&error))?;
        if status.ulCurrentStream < self.stream {
            // It is still getting ready.
            return Ok(Some(0));
        }
        status.hrLastResult.ok().map_err(|error| why(&error))?;
        if status.dwRunningState & SPRS_DONE.0.cast_unsigned() != 0 {
            return Ok(None);
        }
        Ok(Some(self.letters.get(status.ulInputWordPos as usize).copied().unwrap_or(0)))
    }

    fn pause(&mut self, on: bool) {
        if !on {
            return self.resume();
        }
        if !std::mem::replace(&mut self.paused, true) {
            // SAFETY: an order to a voice of ours; it stops at the end of the word.
            let _ = unsafe { self.voice.Pause() };
        }
    }

    fn hush(&mut self) {
        let how = SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0;
        // SAFETY: no text is how the documentation says to throw away what was still to be said.
        let _ = unsafe { self.voice.Speak(PCWSTR::null(), how.cast_unsigned(), None) };
        self.resume();
    }

    fn hurry(&mut self, speed: f32) {
        // From -10, three times as slow, to 10, three times as fast.
        let rate = (10.0 * speed.clamp(0.33, 3.0).log(3.0)).round() as i32;
        // SAFETY: a number for a voice of ours.
        let _ = unsafe { self.voice.SetRate(rate) };
    }
}

fn why(error: &windows::core::Error) -> String {
    if error.code() == NO_SOUND {
        "não achei alto-falante nem fone neste computador".to_owned()
    } else {
        format!("a voz do Windows falhou: {}", error.message())
    }
}

fn list(place: PCWSTR) -> windows::core::Result<Vec<(VoiceInfo, ISpObjectToken)>> {
    let mut found = Vec::new();
    // SAFETY: COM was started in this thread, and `next` holds what each call writes.
    unsafe {
        let category: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
        category.SetId(place, false)?;
        let tokens = category.EnumTokens(PCWSTR::null(), PCWSTR::null())?;
        loop {
            let mut next = None;
            tokens.Next(1, &raw mut next, None)?;
            let Some(token) = next else { break };
            if let Ok(info) = describe(&token) {
                found.push((info, token));
            }
        }
    }
    Ok(found)
}

fn describe(token: &ISpObjectToken) -> windows::core::Result<VoiceInfo> {
    // SAFETY: each of the texts is ours to read once, which `taken` does.
    unsafe {
        let id = taken(token.GetId()?);
        // "Microsoft Maria Desktop - Portuguese(Brazil)".
        let whole = taken(token.GetStringValue(PCWSTR::null())?);
        let about = token.OpenKey(w!("Attributes"))?;
        let name = about.GetStringValue(w!("Name")).map(|name| taken(name)).unwrap_or(whole);
        let name = name.trim().trim_start_matches("Microsoft ").trim_end_matches(" Desktop").to_owned();
        // "416", or several: "409;9".
        let codes = about.GetStringValue(w!("Language")).map(|codes| taken(codes)).unwrap_or_default();
        let code = codes.split(';').next().and_then(|code| u32::from_str_radix(code.trim(), 16).ok());
        Ok(VoiceInfo { id, name, language: code.map(language).unwrap_or_default() })
    }
}

/// "pt-BR" for 0x416.
fn language(code: u32) -> String {
    let mut letters = [0; 85];
    // SAFETY: the buffer is written up to its size.
    let count = unsafe { LCIDToLocaleName(code, Some(&mut letters), 0) };
    // The zero at the end is counted too.
    let count = usize::try_from(count).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(&letters[..count])
}

/// # Safety
/// The text came from a call that leaves it to whoever asked, and is not used after this.
unsafe fn taken(text: PWSTR) -> String {
    // SAFETY: as said above.
    unsafe {
        let own = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as *const _));
        own
    }
}
