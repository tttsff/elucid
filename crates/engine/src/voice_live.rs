//! The conversation loop of voice mode.
//!
//! One microphone stays open for the whole conversation. Speech is recognized
//! while it is being said, the recognizer's own end-of-turn head tells a finished
//! sentence from a pause for thought, plain commands run without a model, and
//! replies are read sentence by sentence and stop as soon as somebody talks over
//! them. All of it runs here, next to the sound, and only events reach the
//! interface: nothing waits for a webview timer.

use crate::desktop::{Desktop, Done, Speech, Step, Target, VoiceControl};
use crate::engine::Engine;
use crate::error::EngineError;
use crate::fast_voice::FastVoice;
use crate::tinyasr::{TinyAsrRuntime, append_words, language_hint, preferred_languages};
use engine_speech::{
    ECHO_FRAME, EchoCanceller, MicStream, Player, SpeechError, StreamResampler, SttRequest,
    TtsRequest, decode_wav, prepare_for_stt,
};
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

const RATE: u32 = 16_000;
/// One Silero frame: 32 ms.
const FRAME: usize = ECHO_FRAME;
const FRAME_MS: u32 = 32;
/// Kept from before speech was noticed, so that no first sound is lost.
const LEAD_MS: u32 = 480;
/// Speech that is long enough to tell its language from.
const LANGUAGE_MS: u32 = 900;
const LONGEST_MS: u32 = 55_000;
/// Less than this was a click or a cough.
const SHORTEST_VOICED_MS: u32 = 96;
const DUCKED: f32 = 0.25;
/// How strongly known names are preferred. At 3 the recognizer already writes
/// names nobody said, below 1 it changes nothing.
const NAME_BOOST: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoicePhase {
    /// Whatever is said is the next command.
    Idle,
    /// The agent works: only a stop is urgent.
    Busy,
    /// The agent waits for a yes or a no.
    Approval,
}

impl VoicePhase {
    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Busy,
            2 => Self::Approval,
            _ => Self::Idle,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum VoiceLiveEvent {
    Ready {
        device: String,
        /// Words show while they are being said.
        streaming: bool,
        /// Empty: listening always. Otherwise say this to start.
        wake_word: String,
        wake_minutes: u32,
        voice_id: bool,
    },
    /// Whether Elucid is waiting for its name or listening freely.
    Wake {
        dormant: bool,
    },
    /// Heard, but not the enrolled voice.
    Rejected,
    Level {
        level: f32,
    },
    Hearing,
    Partial {
        text: String,
    },
    /// What was heard was no speech, or not meant as a command.
    Nothing,
    /// Something was opened while the sentence was still going on.
    Early {
        label: String,
    },
    Heard {
        text: String,
        language: String,
        /// What is left for the agent. Empty when everything is done.
        rest: String,
        done: Vec<String>,
        failed: Option<String>,
        control: Option<VoiceControl>,
        phase: VoicePhase,
        /// Silence that ended the sentence.
        pause_ms: u32,
        /// From that decision to this event.
        recognized_ms: u32,
    },
    Speaking {
        text: String,
    },
    /// The reply is over, or somebody talked over it.
    Quiet {
        interrupted: bool,
    },
    Problem {
        message: String,
    },
    Stopped {
        error: Option<String>,
    },
}

type Sink = UnboundedSender<VoiceLiveEvent>;

struct SayJob {
    text: String,
    language: String,
    turn: u64,
}

/// What the interface, the listener and the voice share.
struct Shared {
    stop: AtomicBool,
    muted: AtomicBool,
    phase: AtomicU8,
    /// Counts up when a reply is cut off: older sentences are dropped.
    turn: AtomicU64,
    /// Sentences on their way from text to sound.
    pending: AtomicUsize,
    /// More of the reply is still being written.
    more: AtomicBool,
    speaking: AtomicBool,
    reply: Mutex<String>,
    /// Held while a sentence starts to play or a reply is cut off, so that a
    /// reply cut off meanwhile never starts.
    playing: Mutex<()>,
    /// When the last reply ended.
    ended: Mutex<Option<Instant>>,
    player: Option<Player>,
    wake_word: String,
    wake_minutes: u32,
    dormant: AtomicBool,
    /// When the wake word's session ends.
    until: Mutex<Option<Instant>>,
    sink: Sink,
}

impl Shared {
    fn emit(&self, event: VoiceLiveEvent) {
        let _ = self.sink.send(event);
    }

    fn wake_enabled(&self) -> bool {
        !self.wake_word.is_empty()
    }

    fn dormant(&self) -> bool {
        self.wake_enabled() && self.dormant.load(Ordering::SeqCst)
    }

    fn wake_up(&self) {
        self.dormant.store(false, Ordering::SeqCst);
        self.touch();
        self.emit(VoiceLiveEvent::Wake { dormant: false });
    }

    fn go_dormant(&self) {
        if !self.wake_enabled() || self.dormant.swap(true, Ordering::SeqCst) {
            return;
        }
        *self.until.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.hush(true);
        self.emit(VoiceLiveEvent::Wake { dormant: true });
    }

    /// Keep the session open after use.
    fn touch(&self) {
        if self.wake_enabled() && !self.dormant() {
            *self.until.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(Instant::now() + Duration::from_secs(u64::from(self.wake_minutes) * 60));
        }
    }

    fn wake_expired(&self) -> bool {
        self.wake_enabled()
            && !self.dormant()
            && self
                .until
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some_and(|until| Instant::now() >= until)
    }

    fn phase(&self) -> VoicePhase {
        VoicePhase::from_u8(self.phase.load(Ordering::SeqCst))
    }

    fn reply(&self) -> std::sync::MutexGuard<'_, String> {
        self.reply.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn set_gain(&self, gain: f32) {
        if let Some(player) = &self.player {
            player.set_gain(gain);
        }
    }

    fn sounding(&self) -> bool {
        self.player.as_ref().is_some_and(Player::is_playing)
    }

    fn hush(&self, interrupted: bool) {
        {
            let _playing = self.playing.lock().unwrap_or_else(|e| e.into_inner());
            self.turn.fetch_add(1, Ordering::SeqCst);
            self.more.store(false, Ordering::SeqCst);
            if let Some(player) = &self.player {
                player.clear();
            }
        }
        if self.speaking.swap(false, Ordering::SeqCst) {
            self.end();
            self.emit(VoiceLiveEvent::Quiet { interrupted });
        }
    }

    fn end(&self) {
        *self.ended.lock().unwrap_or_else(|error| error.into_inner()) = Some(Instant::now());
    }

    /// The last words may still be in the room, and on their way through the
    /// sound system.
    fn just_ended(&self) -> bool {
        self.ended
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_some_and(|ended| ended.elapsed() < Duration::from_millis(1_200))
    }

    /// Notice that the last sentence has been heard to its end.
    fn settle(&self) {
        if self.speaking.load(Ordering::SeqCst)
            && !self.more.load(Ordering::SeqCst)
            && self.pending.load(Ordering::SeqCst) == 0
            && !self.sounding()
            && self.speaking.swap(false, Ordering::SeqCst)
        {
            self.end();
            // The time for an answer starts when the reply is over.
            self.touch();
            self.emit(VoiceLiveEvent::Quiet { interrupted: false });
        }
    }
}

// ---------------------------------------------------------------------------
// Decisions, without sound
// ---------------------------------------------------------------------------

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|character: char| !character.is_alphanumeric() && character != '\'')
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn edit_distance(left: &str, right: &str) -> usize {
    let (left, right) = (
        left.chars().collect::<Vec<_>>(),
        right.chars().collect::<Vec<_>>(),
    );
    let mut row = (0..=right.len()).collect::<Vec<_>>();
    for (at, a) in left.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = at + 1;
        for (place, b) in right.iter().enumerate() {
            let above = row[place + 1];
            row[place + 1] = (diagonal + usize::from(a != b))
                .min(above + 1)
                .min(row[place] + 1);
            diagonal = above;
        }
    }
    row[right.len()]
}

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
}

fn wake_token_matches(heard: &str, wanted: &str) -> bool {
    if heard == wanted {
        return true;
    }
    let wlen = wanted.chars().count();
    if wlen < 5 {
        return false;
    }
    // Common TinyASR mishearings of "elucid" ("lucid", "alucid", "ilucid", "elusive", "elusid").
    if wanted == "elucid"
        && matches!(
            heard,
            "lucid" | "elusid" | "elucit" | "elusive" | "illucid" | "ilucid" | "alucid" | "elucida"
        )
    {
        return true;
    }
    let first_ok = match (heard.chars().next(), wanted.chars().next()) {
        (Some(a), Some(b)) => a == b || (is_vowel(a) && is_vowel(b)),
        _ => false,
    };
    let max_dist = if wlen >= 6 { 2 } else { 1 };
    first_ok && edit_distance(heard, wanted) <= max_dist
}

/// Words people put before a name without saying anything else.
const WAKE_LEAD_INS: &[&str] = &[
    "hey", "hej", "ok", "okay", "okej", "hi", "hello", "hallå", "du", "alltså", "so", "um", "äh",
    "öh", "eh",
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum WakeHeard {
    None,
    /// Only the name.
    Bare,
    /// The name and then what was asked.
    Command(String),
}

/// Tokenize keeping byte positions, lowercased.
fn words_at(text: &str) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, character) in text.char_indices() {
        if character.is_alphanumeric() || character == '\'' {
            start.get_or_insert(at);
        } else if let Some(begin) = start.take() {
            out.push((text[begin..at].to_lowercase(), begin, at));
        }
    }
    if let Some(begin) = start {
        out.push((text[begin..].to_lowercase(), begin, text.len()));
    }
    out
}

/// Did the user say the wake word, and what followed it?
fn wake_heard(text: &str, wake: &str) -> WakeHeard {
    let wanted = words(wake);
    if wanted.is_empty() {
        return WakeHeard::None;
    }
    let tokens = words_at(text);
    for start in 0..tokens.len() {
        if start + wanted.len() > tokens.len() {
            break;
        }
        let matched = wanted
            .iter()
            .enumerate()
            .all(|(offset, want)| wake_token_matches(&tokens[start + offset].0, want));
        if !matched {
            continue;
        }
        let direct = start == 0
            || tokens[..start]
                .iter()
                .all(|(word, _, _)| WAKE_LEAD_INS.contains(&word.as_str()))
            || tokens[..start].iter().all(|(word, _, _)| {
                WAKE_LEAD_INS.contains(&word.as_str()) || word == "hey" || word == "hej"
            })
            || {
                let before = text[..tokens[start].1].trim_end();
                before.ends_with(['.', '!', '?', ';', '…'])
            };
        if !direct {
            // Not addressed: "the Elucid team".
            continue;
        }
        let command = text[tokens[start + wanted.len() - 1].2..]
            .trim_start_matches(|c: char| c.is_whitespace() || ",;:.-—".contains(c))
            .trim()
            .to_owned();
        return if command.is_empty() {
            WakeHeard::Bare
        } else {
            WakeHeard::Command(command)
        };
    }
    WakeHeard::None
}

/// What the recognizer is told to expect while waiting for the wake word.
fn wake_phrases(wake: &str) -> Vec<String> {
    vec![
        wake.to_owned(),
        format!("hey {wake}"),
        format!("hej {wake}"),
        format!("okay {wake}"),
        format!("okej {wake}"),
        format!("hi {wake}"),
    ]
}

/// Whether the words so far stop where people stop to think.
fn is_mid_thought(text: &str) -> bool {
    let text = text.trim_end();
    if text.ends_with([',', ':', ';', '-', '–', '—', '…']) || text.ends_with("...") {
        return true;
    }
    // A question or an exclamation is finished, whatever its last word.
    if text.ends_with(['?', '!']) {
        return false;
    }
    if awaits_more(text) {
        return true;
    }
    words(text).last().is_some_and(|word| {
        [
            "and", "or", "but", "then", "to", "the", "a", "an", "with", "for", "of", "in", "on",
            "my", "is", "that", "actually", "wait", "och", "eller", "men", "sedan", "sen", "till",
            "en", "ett", "med", "för", "av", "i", "på", "min", "mitt", "är", "att", "som", "vänta",
            "alltså", "typ",
        ]
        .contains(&word.as_str())
    })
}

/// A short opener that is still waiting for its object: "Open", "Can you",
/// "Sök efter". Finished questions and whole commands are left alone.
fn awaits_more(text: &str) -> bool {
    let said = words(text);
    if said.is_empty() || said.len() > 4 {
        return false;
    }
    if matches!(
        said.first().map(String::as_str),
        Some(
            "what"
                | "who"
                | "where"
                | "when"
                | "why"
                | "how"
                | "which"
                | "whose"
                | "vad"
                | "vem"
                | "var"
                | "när"
                | "hur"
                | "vilken"
                | "vilket"
                | "vilka"
        )
    ) {
        return false;
    }
    let joined = said.join(" ");
    const WHOLE: &[&str] = &[
        "open",
        "search",
        "find",
        "type",
        "write",
        "create",
        "launch",
        "click",
        "switch",
        "rename",
        "install",
        "download",
        "show",
        "tell",
        "ask",
        "call",
        "öppna",
        "sök",
        "hitta",
        "skriv",
        "skapa",
        "starta",
        "klicka",
        "byt",
        "visa",
        "säg",
        "ring",
        "please",
        "snälla",
        "can you",
        "could you",
        "would you",
        "will you",
        "kan du",
        "skulle du",
        "i want you to",
        "jag vill att du",
        "search for",
        "look for",
        "look up",
        "sök efter",
        "switch to",
        "byt till",
        "go to",
        "gå till",
        "rename to",
        "click on",
        "klicka på",
    ];
    if WHOLE.contains(&joined.as_str()) {
        return true;
    }
    said.len() >= 2
        && [
            "search for",
            "look for",
            "look up",
            "sök efter",
            "switch to",
            "byt till",
            "go to",
            "gå till",
            "rename to",
            "click on",
            "klicka på",
        ]
        .contains(&format!("{} {}", said[said.len() - 2], said[said.len() - 1]).as_str())
}

/// How long it must be quiet before the sentence counts as finished.
fn pause_needed(
    text: &str,
    finished: Option<f32>,
    phase: VoicePhase,
    is_command: bool,
    streaming: bool,
) -> u32 {
    if !streaming {
        return if phase == VoicePhase::Approval {
            450
        } else {
            700
        };
    }
    let count = words(text).len();
    if is_command || (phase != VoicePhase::Idle && (1..=3).contains(&count)) {
        return 224;
    }
    if is_mid_thought(text) {
        return 1_200;
    }
    match finished {
        Some(sure) if sure >= 0.6 => 288,
        Some(sure) if sure >= 0.35 => 640,
        Some(_) => 1_100,
        // Not every language has an end-of-turn head: the punctuation helps.
        None if text.ends_with(['?', '!']) => 320,
        None if text.ends_with('.') => 448,
        None => 640,
    }
}

/// Sounds people make while they think, and what a recognizer makes of a noise.
fn is_filler(text: &str) -> bool {
    words(text).iter().all(|word| {
        [
            "mm", "mhm", "hm", "hmm", "uh", "um", "eh", "ah", "oh", "öh", "äh", "öhm", "ehm", "åh",
            "huh",
        ]
        .contains(&word.as_str())
    })
}

/// Whether what was heard is the reply itself, coming back from the speakers:
/// most of its words are in the reply, in the same order.
fn is_own_voice(heard: &str, reply: &str) -> bool {
    let (heard, reply) = (words(heard), words(reply));
    if heard.is_empty() || reply.is_empty() {
        return false;
    }
    let mut row = vec![0_usize; reply.len() + 1];
    for word in &heard {
        let mut diagonal = 0;
        for (at, said) in reply.iter().enumerate() {
            let above = row[at + 1];
            row[at + 1] = if word == said {
                diagonal + 1
            } else {
                above.max(row[at])
            };
            diagonal = above;
        }
    }
    row[reply.len()] * 10 >= heard.len() * 6 || sounds_like_part(&heard.concat(), &reply.concat())
}

/// Whether the letters of `heard` are a stretch of `reply`, give or take a third:
/// what the recognizer makes of "photosynthesis" is "photos in this".
fn sounds_like_part(heard: &str, reply: &str) -> bool {
    let (heard, reply) = (
        heard.chars().collect::<Vec<_>>(),
        reply.chars().collect::<Vec<_>>(),
    );
    if heard.len() < 6 {
        return false;
    }
    // Edits from `heard` to the best stretch, wherever it begins and ends.
    let mut row = vec![0_usize; reply.len() + 1];
    for (at, letter) in heard.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = at + 1;
        for (place, said) in reply.iter().enumerate() {
            let above = row[place + 1];
            row[place + 1] = (diagonal + usize::from(letter != said))
                .min(above + 1)
                .min(row[place] + 1);
            diagonal = above;
        }
    }
    row.iter()
        .min()
        .is_some_and(|edits| edits * 3 <= heard.len())
}

/// What was heard over a reply without the words that are the reply's.
fn beyond_reply(heard: &str, reply: &str) -> String {
    let reply = words(reply);
    words(heard)
        .into_iter()
        .filter(|word| !reply.contains(word))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Cut the part of a transcript that is the spoken reply coming back through
/// the microphone. The recognizer often returns `reply tail + the new words`
/// when somebody talks over a reply before the echo canceller has learned the
/// room; the echoed stretch is removed so only what the person said remains.
fn strip_reply_echo(heard: &str, reply: &str) -> String {
    let heard_words: Vec<&str> = heard.split_whitespace().collect();
    if heard_words.len() < 4 || reply.trim().is_empty() {
        return heard.to_owned();
    }
    let heard_keys: Vec<String> = heard_words.iter().map(|word| word_key(word)).collect();
    let reply_keys: Vec<String> = reply.split_whitespace().map(word_key).collect();
    let letters_in = |words: &[&str]| -> usize {
        words
            .iter()
            .map(|word| word_key(word).chars().count())
            .sum()
    };
    let echo_prefix = |start_reply: usize| -> usize {
        // Greedy in-order match from `start_reply`, allowing up to two
        // unrecognised words inside the echo (the recognizer drops or adds a
        // small word in a sentence).
        let mut ri = start_reply;
        let mut end = 1;
        let mut matched = 1;
        let mut skipped = 0;
        for (k, key) in heard_keys.iter().enumerate().skip(1) {
            if let Some(offset) = reply_keys[ri..]
                .iter()
                .position(|reply_key| word_matches(key, reply_key))
            {
                ri += offset + 1;
                end = k + 1;
                matched += 1;
                skipped = 0;
            } else {
                skipped += 1;
                if skipped > 2 {
                    break;
                }
            }
        }
        if matched >= 2 && end < heard_words.len() && letters_in(&heard_words[..end]) >= 10 {
            end
        } else {
            0
        }
    };
    let mut best_prefix = 0;
    for (j, reply_key) in reply_keys.iter().enumerate() {
        if word_matches(&heard_keys[0], reply_key) {
            let end = echo_prefix(j);
            if end > best_prefix {
                best_prefix = end;
            }
        }
    }
    if best_prefix > 0 {
        let rest: Vec<&str> = heard_words[best_prefix..].to_vec();
        return rest.join(" ");
    }
    // The reply may instead have come in after the person's words: match from
    // the end of the transcript backwards.
    let mut best_suffix = heard_words.len();
    for (j, reply_key) in reply_keys.iter().enumerate() {
        if !word_matches(
            heard_keys.last().map(String::as_str).unwrap_or(""),
            reply_key,
        ) {
            continue;
        }
        let mut ri = j;
        let mut start = heard_words.len() - 1;
        let mut matched = 1;
        let mut skipped = 0;
        for k in (0..heard_words.len() - 1).rev() {
            let found = (0..ri)
                .rev()
                .find(|place| word_matches(&heard_keys[k], &reply_keys[*place]));
            if let Some(place) = found {
                ri = place;
                start = k;
                matched += 1;
                skipped = 0;
            } else {
                skipped += 1;
                if skipped > 2 {
                    break;
                }
            }
        }
        if matched >= 2
            && start > 0
            && start < best_suffix
            && letters_in(&heard_words[start..]) >= 10
        {
            best_suffix = start;
        }
    }
    if best_suffix < heard_words.len() {
        return heard_words[..best_suffix].join(" ");
    }
    heard.to_owned()
}

/// Lowercase letters and digits of one word (apostrophes and punctuation out).
fn word_key(word: &str) -> String {
    word.chars()
        .filter(|letter| letter.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn word_matches(heard: &str, reply: &str) -> bool {
    if heard.is_empty() || reply.is_empty() {
        return false;
    }
    if heard == reply {
        return true;
    }
    let (a, b) = (heard.chars().count(), reply.chars().count());
    let distance = char_edit_distance(heard, reply);
    let longest = a.max(b);
    (longest >= 5 && distance <= 2) || (longest == 4 && distance <= 1)
}

fn char_edit_distance(left: &str, right: &str) -> usize {
    let (left, right) = (
        left.chars().collect::<Vec<_>>(),
        right.chars().collect::<Vec<_>>(),
    );
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (at, a) in left.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = at + 1;
        for (place, b) in right.iter().enumerate() {
            let above = row[place + 1];
            row[place + 1] = (diagonal + usize::from(a != b))
                .min(above + 1)
                .min(row[place] + 1);
            diagonal = above;
        }
    }
    row[right.len()]
}

/// Stop and cancel still count when voice ID is on, whoever said them.
fn stops_for_anyone(desktop: &Desktop, text: &str) -> bool {
    asks_for_quiet(text)
        || desktop
            .plan(text)
            .steps
            .iter()
            .any(|step| matches!(step, Step::Control(VoiceControl::Stop)))
}

fn asks_for_quiet(text: &str) -> bool {
    let words = words(text);
    let core = [
        "stop", "stopp", "stoppa", "quiet", "tyst", "sluta", "enough", "cancel", "avbryt", "hush",
        "shut", "wait", "vänta", "hold", "hang", "scratch",
    ];
    let around = [
        "elucid", "ok", "okay", "okej", "please", "now", "talking", "speaking", "be", "it", "that",
        "prata", "nu", "var", "hey", "hej", "up", "just", "snälla", "det", "on", "a", "second",
        "moment", "minute", "lite", "ett", "tag", "this",
    ];
    (1..=5).contains(&words.len())
        && words.iter().any(|word| core.contains(&word.as_str()))
        && words
            .iter()
            .all(|word| core.contains(&word.as_str()) || around.contains(&word.as_str()))
}

/// How loud the reply comes back through the microphone, learned while it plays.
#[derive(Default)]
struct Echo {
    share: Option<f32>,
    learned: u32,
}

impl Echo {
    /// Whether a sound this loud can only partly be the reply.
    fn is_louder(&self, heard: f32, played: f32) -> bool {
        const AUDIBLE: f32 = 0.004;
        if played < AUDIBLE {
            return true;
        }
        match self.share {
            Some(share) if self.learned >= 12 => heard > played * share * 1.8 + 0.006,
            _ => false,
        }
    }

    fn learn(&mut self, heard: f32, played: f32) {
        if played < 0.01 {
            return;
        }
        let now = heard / played;
        let share = self.share.get_or_insert(now);
        // Quick to rise and slow to fall: the loud moments are what counts.
        *share += (now - *share) * if now > *share { 0.25 } else { 0.02 };
        self.learned = self.learned.saturating_add(1);
    }
}

#[derive(Default)]
struct Transcript {
    settled: String,
    open: String,
    finished: Option<f32>,
}

impl Transcript {
    /// True when the words changed.
    fn apply(&mut self, events: Vec<tinyasr::Event>) -> bool {
        let before = self.text();
        for event in events {
            match event {
                tinyasr::Event::Commit(words) => {
                    append_words(&mut self.settled, &words);
                    self.open.clear();
                }
                tinyasr::Event::Replace(words) => {
                    self.settled.clear();
                    append_words(&mut self.settled, &words);
                }
                tinyasr::Event::Partial { open, tail } => {
                    self.open.clear();
                    append_words(&mut self.open, &open);
                    append_words(&mut self.open, &tail);
                }
                tinyasr::Event::Eou { p, .. } => self.finished = Some(p),
            }
        }
        self.text() != before
    }

    fn text(&self) -> String {
        [self.settled.trim(), self.open.trim()]
            .iter()
            .filter(|part| !part.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ")
    }
}

// ---------------------------------------------------------------------------
// Listening
// ---------------------------------------------------------------------------

/// Where sound comes from. The tests read files.
trait Source: Send {
    fn rate(&self) -> u32;
    /// None: nothing yet.
    fn next(&mut self, timeout: Duration) -> Result<Option<Vec<f32>>, SpeechError>;
}

impl Source for MicStream {
    fn rate(&self) -> u32 {
        self.info().sample_rate
    }

    fn next(&mut self, timeout: Duration) -> Result<Option<Vec<f32>>, SpeechError> {
        self.next_block(timeout)
    }
}

/// What the speakers played, in step with the microphone.
struct Reference {
    resampler: StreamResampler,
    waiting: VecDeque<f32>,
    /// Samples that were not there in time and were taken for silence.
    owed: usize,
}

impl Reference {
    fn new(rate: u32) -> Result<Self, SpeechError> {
        Ok(Self {
            resampler: StreamResampler::new(rate, RATE)?,
            waiting: VecDeque::new(),
            owed: 0,
        })
    }

    fn add(&mut self, played: &[f32]) -> Result<(), SpeechError> {
        self.waiting.extend(self.resampler.push(played)?);
        let late = self.owed.min(self.waiting.len());
        self.waiting.drain(..late);
        self.owed -= late;
        Ok(())
    }

    fn frame(&mut self) -> Vec<f32> {
        let there = self.waiting.len().min(ECHO_FRAME);
        let mut frame = self.waiting.drain(..there).collect::<Vec<_>>();
        self.owed += ECHO_FRAME - there;
        // Speakers that stopped leave nothing to wait for.
        self.owed = self.owed.min(RATE as usize);
        frame.resize(ECHO_FRAME, 0.0);
        frame
    }
}

/// The speakers play on a clock of their own, which may run a little faster or
/// slower than the microphone's. What was played is stretched or squeezed to
/// the microphone's count, slowly, so that the reply stays in step with its echo.
#[derive(Default)]
struct Drift {
    ratio: f64,
    position: f64,
    last: f32,
}

impl Drift {
    /// `played`, as many samples as the microphone gave meanwhile.
    fn follow(&mut self, played: &[f32], heard: usize) -> Vec<f32> {
        if heard == 0 {
            return Vec::new();
        }
        if self.ratio == 0.0 {
            self.ratio = 1.0;
        }
        let seen = (played.len() as f64 / heard as f64).clamp(0.9, 1.1);
        // About a minute to follow a change: sentences come and go faster.
        self.ratio += (seen - self.ratio) * 0.002;
        let mut source = Vec::with_capacity(played.len() + 1);
        source.push(self.last);
        source.extend_from_slice(played);
        if let Some(last) = played.last() {
            self.last = *last;
        }
        let mut out = Vec::with_capacity(heard);
        let mut position = self.position;
        while out.len() < heard && position < (source.len() - 1) as f64 {
            let at = position as usize;
            let share = (position - at as f64) as f32;
            out.push(source[at] * (1.0 - share) + source[at + 1] * share);
            position += self.ratio;
        }
        // Not enough played yet: silence, and start from the newest sample.
        if out.len() < heard {
            out.resize(heard, 0.0);
            position = (source.len() - 1) as f64;
        }
        self.position = position - (source.len() - 1) as f64;
        out
    }
}

type OpenSource = Box<dyn Fn() -> Result<Box<dyn Source>, SpeechError> + Send>;
type Act = Box<dyn Fn(&Step, Speech) -> Result<Done, String> + Send>;
type Scheduler = Box<dyn Fn(&str, Speech) -> Option<Done> + Send>;

enum Recognizer {
    /// In this process, word by word.
    Local(Arc<TinyAsrRuntime>),
    /// An endpoint that gets the whole sentence.
    Remote(SttRequest, tokio::runtime::Handle),
}

struct Frame {
    samples: Vec<f32>,
    voiced: bool,
}

struct Listener {
    shared: Arc<Shared>,
    open: OpenSource,
    source: Option<(Box<dyn Source>, StreamResampler)>,
    waiting: VecDeque<f32>,
    detector: Option<(tinyasr::Vad, tinyasr::VadState)>,
    noise: f32,
    reference: Option<Reference>,
    drift: Drift,
    /// Microphone samples since the speakers were last asked what they played.
    heard_since: usize,
    canceller: EchoCanceller,
    echo: Echo,
    level_frames: u32,
    level: f32,
    recognizer: Recognizer,
    languages: Vec<String>,
    /// A language the user chose: nothing is guessed then.
    fixed_language: Option<String>,
    language: String,
    desktop: Arc<Desktop>,
    act: Act,
    schedule: Scheduler,
    verifier: Option<Arc<crate::voice_id::VoiceIdRuntime>>,
    store: Arc<engine_store::Store>,
    say: Sender<SayJob>,
}

impl Listener {
    fn run(mut self) {
        let error = loop {
            if self.shared.stop.load(Ordering::SeqCst) {
                break None;
            }
            if self.shared.muted.load(Ordering::SeqCst) {
                // The microphone is really off while listening is paused.
                self.source = None;
                self.waiting.clear();
                self.shared.settle();
                std::thread::sleep(Duration::from_millis(25));
                continue;
            }
            match self.wait_for_speech() {
                Ok(Some(lead)) => {
                    if let Err(error) = self.sentence(lead) {
                        if matches!(error, EngineError::Speech(SpeechError::Capture(_))) {
                            break Some(error.to_string());
                        }
                        self.shared.set_gain(1.0);
                        self.shared.emit(VoiceLiveEvent::Problem {
                            message: error.to_string(),
                        });
                        self.shared.emit(VoiceLiveEvent::Nothing);
                    }
                }
                Ok(None) => {}
                Err(error) => break Some(error.to_string()),
            }
        };
        self.shared.hush(true);
        self.shared.emit(VoiceLiveEvent::Stopped { error });
    }

    fn is_off(&self) -> bool {
        self.shared.stop.load(Ordering::SeqCst) || self.shared.muted.load(Ordering::SeqCst)
    }

    /// The next 32 ms, or none when nothing came or listening was turned off.
    fn frame(&mut self) -> Result<Option<Frame>, EngineError> {
        self.shared.settle();
        while self.waiting.len() < FRAME {
            if self.is_off() {
                return Ok(None);
            }
            if self.source.is_none() {
                let source = (self.open)()?;
                let resampler = StreamResampler::new(source.rate(), RATE)?;
                self.source = Some((source, resampler));
                if let Some(player) = &self.shared.player {
                    let _ = player.take_played();
                    self.reference = Some(Reference::new(player.sample_rate())?);
                    self.drift = Drift::default();
                    self.heard_since = 0;
                }
            }
            let Some((source, resampler)) = self.source.as_mut() else {
                return Ok(None);
            };
            match source.next(Duration::from_millis(40))? {
                Some(block) => self.waiting.extend(resampler.push(&block)?),
                None => return Ok(None),
            }
        }
        let mut samples = self.waiting.drain(..FRAME).collect::<Vec<_>>();
        if let (Some(player), Some(reference)) = (&self.shared.player, self.reference.as_mut()) {
            if player.lost() {
                // The speakers went away: nothing is playing any more, and the
                // next reply goes to the speakers there are now.
                player.clear();
                let _ = player.take_played();
                self.reference = None;
            } else {
                self.heard_since += FRAME;
                let mut played = player.take_played();
                // The speakers report in blocks as well: the last one may be on
                // its way.
                for _ in 0..6 {
                    let due = self.heard_since * player.sample_rate() as usize / RATE as usize;
                    if played.len() >= due {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                    played.extend(player.take_played());
                }
                // Counted in the speakers' own samples.
                let due = self.heard_since * player.sample_rate() as usize / RATE as usize;
                let played = self.drift.follow(&played, due);
                reference.add(&played)?;
                samples = self.canceller.clean(&samples, &reference.frame());
            }
        }
        let rms = (samples.iter().map(|sample| sample * sample).sum::<f32>() / FRAME as f32).sqrt();
        let mut voiced = match self.detector.as_mut() {
            Some((detector, state)) => detector.chunk(state, &samples) > 0.5,
            None => rms > (self.noise * 3.0).max(0.012),
        };
        if !voiced {
            self.noise = self.noise * 0.97 + rms * 0.03;
        }
        if self.shared.sounding() {
            let played = self.shared.player.as_ref().map_or(0.0, Player::level);
            if !(voiced && self.echo.is_louder(rms, played)) {
                self.echo.learn(rms, played);
                voiced = false;
            }
        }
        self.level = self.level.max(rms);
        self.level_frames += 1;
        if self.level_frames >= 3 {
            self.shared.emit(VoiceLiveEvent::Level {
                level: (self.level * 6.0).min(1.0),
            });
            self.level = 0.0;
            self.level_frames = 0;
        }
        Ok(Some(Frame { samples, voiced }))
    }

    /// Sound from just before speech began, or none to look around again.
    fn wait_for_speech(&mut self) -> Result<Option<Vec<f32>>, EngineError> {
        let keep = (LEAD_MS / FRAME_MS) as usize;
        let mut lead: VecDeque<Frame> = VecDeque::with_capacity(keep + 1);
        loop {
            let Some(frame) = self.frame()? else {
                if self.is_off() {
                    return Ok(None);
                }
                continue;
            };
            // Between sentences, never in the middle of one or of a reply.
            if self.shared.wake_expired()
                && !self.shared.speaking.load(Ordering::SeqCst)
                && self.shared.pending.load(Ordering::SeqCst) == 0
            {
                self.shared.go_dormant();
            }
            lead.push_back(frame);
            if lead.len() > keep {
                lead.pop_front();
            }
            let recent = lead
                .iter()
                .rev()
                .take(5)
                .filter(|frame| frame.voiced)
                .count();
            if recent >= 3 {
                return Ok(Some(
                    lead.into_iter().flat_map(|frame| frame.samples).collect(),
                ));
            }
        }
    }

    fn detect_language(&self, asr: &TinyAsrRuntime, audio: &[f32]) -> String {
        self.fixed_language
            .clone()
            .or_else(|| asr.detect_language(audio, &self.languages))
            .unwrap_or_else(|| self.language.clone())
    }

    /// Whether words over a reply are enough to be somebody's. One or two are
    /// often what the recognizer makes of a leftover of the reply.
    fn is_said(&self, text: &str) -> bool {
        words(text).len() >= 3 || self.desktop.is_complete(text)
    }

    /// A single word over a reply is too short to tell its language from, and it
    /// is mostly the word that counts most.
    fn stop_word(&self, asr: &TinyAsrRuntime, audio: &[f32]) -> Option<String> {
        const STOP_WORDS: &[&str] = &["stop", "stopp", "sluta", "tyst", "avbryt", "quiet"];
        let reply = self.shared.reply().clone();
        self.languages.iter().find_map(|language| {
            let text = asr
                .transcribe_in(
                    asr.pack_for(language)?,
                    language,
                    audio,
                    STOP_WORDS,
                    NAME_BOOST,
                )
                .ok()?
                .text;
            let new = beyond_reply(&text, &reply);
            asks_for_quiet(&new).then_some(new)
        })
    }

    /// Something short that is no command as it was heard may still be one with
    /// a name the recognizer does not know. Listened to again with those names in
    /// mind, it counts only when a command comes out: everywhere else the names
    /// would push out what was really said.
    fn command_meant(
        &self,
        asr: &TinyAsrRuntime,
        language: &str,
        text: &str,
        audio: &[f32],
    ) -> Option<String> {
        const LONGEST_COMMAND: usize = 8;
        let count = words(text).len();
        if count == 0 || count > LONGEST_COMMAND || !self.desktop.plan(text).steps.is_empty() {
            return None;
        }
        let phrases = self.desktop.expected_phrases(Speech::of(language));
        let phrases = phrases.iter().map(String::as_str).collect::<Vec<_>>();
        let again = asr
            .transcribe_in(
                asr.pack_for(language)?,
                language,
                audio,
                &phrases,
                NAME_BOOST,
            )
            .ok()?
            .text;
        (!self.desktop.plan(&again).steps.is_empty()).then_some(again)
    }

    fn sentence(&mut self, lead: Vec<f32>) -> Result<(), EngineError> {
        let over_reply = self.shared.speaking.load(Ordering::SeqCst) && !self.shared.dormant();
        let after_reply = !over_reply && self.shared.just_ended();
        if over_reply {
            // Speak softer at once; whether to stop, the words will tell.
            self.shared.set_gain(DUCKED);
        }
        let asr = match &self.recognizer {
            Recognizer::Local(asr) => Some(Arc::clone(asr)),
            Recognizer::Remote(..) => None,
        };
        let models = OnceCell::new();
        let mut session: Option<tinyasr::Session<'_>> = None;
        let mut audio = lead;
        let mut transcript = Transcript::default();
        let mut heard_ms = 96;
        let (mut quiet_ms, mut voiced_ms) = (0, 96);
        let mut shown = false;
        let mut language = self.language.clone();
        let mut language_from_ms = 0;
        let mut early: Option<Target> = None;
        let mut nearly: Option<Target> = None;
        let mut is_command = false;
        // The words that stopped the reply.
        let mut stopped_by = String::new();
        let mut interrupted = false;
        let mut idle_since = Instant::now();
        loop {
            let Some(frame) = self.frame()? else {
                if self.is_off() {
                    self.shared.set_gain(1.0);
                    self.shared.emit(VoiceLiveEvent::Nothing);
                    return Ok(());
                }
                // A device that went silent ends the sentence as a pause would.
                if idle_since.elapsed() > Duration::from_millis(1_500) {
                    break;
                }
                continue;
            };
            idle_since = Instant::now();
            heard_ms += FRAME_MS;
            if frame.voiced {
                quiet_ms = 0;
                voiced_ms += FRAME_MS;
                transcript.finished = None;
            } else {
                quiet_ms += FRAME_MS;
            }
            audio.extend_from_slice(&frame.samples);
            // A cough does not make the bar jump.
            if !shown && voiced_ms >= 192 && !over_reply && !self.shared.dormant() {
                shown = true;
                self.shared.emit(VoiceLiveEvent::Hearing);
            }
            let mut changed = false;
            if let Some(asr) = &asr {
                if let Some(session) = session.as_mut() {
                    changed = transcript.apply(session.push(&frame.samples));
                } else if heard_ms >= LANGUAGE_MS || quiet_ms >= 160 {
                    language = self.detect_language(asr, &audio);
                    language_from_ms = heard_ms;
                    let pack = asr
                        .pack_for(&language)
                        .or_else(|| asr.pack_for("en"))
                        .ok_or_else(|| {
                            EngineError::Voice("no speech model for this language".to_owned())
                        })?;
                    let loaded = asr.models(pack)?;
                    let models: &Arc<tinyasr::Models> = models.get_or_init(|| loaded);
                    let mut started =
                        tinyasr::Session::new(models, &language, tinyasr::Options::default())
                            .map_err(EngineError::Voice)?;
                    if self.shared.dormant() {
                        // The name is not in the recognizer's vocabulary: expect it.
                        let wake = wake_phrases(&self.shared.wake_word);
                        let wake = wake.iter().map(String::as_str).collect::<Vec<_>>();
                        started.set_context_phrases(&wake, 3.0);
                    }
                    changed = transcript.apply(started.push(&audio));
                    session = Some(started);
                }
            }
            if changed {
                let text = transcript.text();
                let dormant = self.shared.dormant();
                if over_reply && !interrupted && !dormant {
                    let reply = self.shared.reply().clone();
                    let own = is_own_voice(&text, &reply);
                    let new = beyond_reply(&text, &reply);
                    if asks_for_quiet(&new) || (!own && !is_filler(&new) && self.is_said(&new)) {
                        interrupted = true;
                        stopped_by.clone_from(if asks_for_quiet(&new) { &new } else { &text });
                        self.shared.hush(true);
                    }
                }
                if dormant {
                    // Nothing is shown or done until the name is in the sentence.
                    let heard = wake_heard(&text, &self.shared.wake_word);
                    is_command = match &heard {
                        WakeHeard::Bare => true,
                        WakeHeard::Command(command) => self.desktop.is_complete(command),
                        WakeHeard::None => false,
                    };
                    if !matches!(heard, WakeHeard::None) {
                        if !shown {
                            shown = true;
                            self.shared.emit(VoiceLiveEvent::Hearing);
                        }
                        let shown_text = match heard {
                            WakeHeard::Command(command) => command,
                            _ => text.clone(),
                        };
                        self.shared
                            .emit(VoiceLiveEvent::Partial { text: shown_text });
                    }
                } else {
                    if !over_reply || interrupted {
                        self.shared
                            .emit(VoiceLiveEvent::Partial { text: text.clone() });
                    }
                    let is_idle = self.shared.phase() == VoicePhase::Idle;
                    is_command = is_idle && self.desktop.is_complete(&text);
                    if is_idle
                        && self.verifier.is_none()
                        && early.is_none()
                        && (!over_reply || interrupted)
                    {
                        // The same name twice in a row: the recognizer is sure of it.
                        let target = self.desktop.early(&text);
                        if target.is_some() && target == nearly {
                            if let Some(target) = target
                                && let Ok(done) =
                                    (self.act)(&Step::Open(target.clone()), Speech::of(&language))
                            {
                                self.shared
                                    .emit(VoiceLiveEvent::Early { label: done.label });
                                early = Some(target);
                            }
                        } else {
                            nearly = target;
                        }
                    }
                }
            }
            let needed = pause_needed(
                &transcript.text(),
                transcript.finished,
                self.shared.phase(),
                is_command,
                asr.is_some(),
            );
            if quiet_ms >= needed || heard_ms >= LONGEST_MS {
                break;
            }
        }
        let decided = Instant::now();
        if voiced_ms < SHORTEST_VOICED_MS {
            self.shared.set_gain(1.0);
            self.shared.emit(VoiceLiveEvent::Nothing);
            return Ok(());
        }
        let text = match (&self.recognizer, session.as_mut()) {
            (Recognizer::Local(asr), Some(session)) => {
                transcript.apply(session.finish());
                let mut text = transcript.text();
                // The first second may have pointed to a neighbouring language.
                if heard_ms > language_from_ms + 700 {
                    let whole = self.detect_language(asr, &audio);
                    if whole != language
                        && let Some(pack) = asr.pack_for(&whole)
                    {
                        let again = asr.transcribe_in(pack, &whole, &audio, &[], 0.0)?.text;
                        if !again.trim().is_empty() {
                            text = again;
                            language = whole;
                        }
                    }
                }
                if self.shared.phase() == VoicePhase::Idle
                    && early.is_none()
                    && let Some(command) = self.command_meant(asr, &language, &text, &audio)
                {
                    text = command;
                }
                text
            }
            (Recognizer::Local(_), None) => String::new(),
            (Recognizer::Remote(request, runtime), _) => {
                let (wav, _) = match prepare_for_stt(audio.clone(), RATE, LONGEST_MS / 1000 + 5) {
                    Ok(wav) => wav,
                    Err(SpeechError::RecordingTooShort | SpeechError::RecordingSilent) => {
                        self.shared.set_gain(1.0);
                        self.shared.emit(VoiceLiveEvent::Nothing);
                        return Ok(());
                    }
                    Err(error) => return Err(error.into()),
                };
                let text = runtime.block_on(engine_speech::transcribe(request, wav))?;
                language = spoken_language(&text, &self.language).to_owned();
                text
            }
        };
        let mut text = text.trim().trim_end_matches("...").trim().to_owned();
        // A reply can start playing after the listener already began hearing
        // somebody, so a transcript that started outside `over_reply` can still
        // contain the reply's own voice. Compare with what was being spoken
        // now, not only what the state was when the sentence began.
        let speaking_now = self.shared.speaking.load(Ordering::SeqCst);
        let reply_now = self.shared.reply().clone();
        if (over_reply || speaking_now || self.shared.just_ended())
            && !reply_now.is_empty()
            && is_own_voice(&text, &reply_now)
        {
            self.shared.set_gain(1.0);
            self.shared.emit(VoiceLiveEvent::Nothing);
            return Ok(());
        }
        if (over_reply || speaking_now)
            && !reply_now.is_empty()
            && !asks_for_quiet(&text)
            && !stops_for_anyone(&self.desktop, &text)
        {
            let cleaned = strip_reply_echo(&text, &reply_now);
            if cleaned != text {
                if cleaned.trim().is_empty() {
                    self.shared.set_gain(1.0);
                    self.shared.emit(VoiceLiveEvent::Nothing);
                    return Ok(());
                }
                text = cleaned;
            }
        }
        if text.is_empty() || asks_for_quiet(&stopped_by) && words(&text).len() < 4 {
            // Mixed with the end of the reply the last pass may lose what the
            // reply was stopped for.
            text = stopped_by;
        }

        // The wake word: spoken alone it opens a session; before a command it is
        // set aside. While Elucid is dormant nothing else is listened to.
        let was_dormant = self.shared.dormant();
        let wake_word = self.shared.wake_word.clone();
        let interrupted_reply = interrupted;
        if !wake_word.is_empty() {
            match wake_heard(&text, &wake_word) {
                WakeHeard::None if was_dormant => {
                    self.shared.set_gain(1.0);
                    self.shared.emit(VoiceLiveEvent::Nothing);
                    return Ok(());
                }
                WakeHeard::None => {}
                WakeHeard::Bare => {
                    self.shared.wake_up();
                    self.shared.set_gain(1.0);
                    let speech = Speech::of(&language);
                    let answer = match speech {
                        Speech::English => "Yes?".to_owned(),
                        Speech::Swedish => "Ja?".to_owned(),
                    };
                    self.shared.emit(VoiceLiveEvent::Heard {
                        text: "…".to_owned(),
                        language: language.clone(),
                        rest: String::new(),
                        done: Vec::new(),
                        failed: None,
                        control: None,
                        phase: self.shared.phase(),
                        pause_ms: quiet_ms,
                        recognized_ms: 0,
                    });
                    say(&self.shared, &self.say, answer, language, false);
                    return Ok(());
                }
                WakeHeard::Command(command) => {
                    self.shared.wake_up();
                    text = command;
                    // A command woke it: it is a command, not a reply overrun.
                    if interrupted_reply && self.shared.speaking.load(Ordering::SeqCst) {
                        self.shared.hush(true);
                    }
                }
            }
        }
        if over_reply
            && !interrupted
            && voiced_ms < 1_600
            && !asks_for_quiet(&text)
            && let Recognizer::Local(asr) = &self.recognizer
            && let Some(word) = self.stop_word(asr, &audio)
        {
            text = word;
        }
        let is_echo = (after_reply && is_own_voice(&text, &self.shared.reply()))
            || over_reply && !interrupted && {
                let reply = self.shared.reply().clone();
                let is_approval = self.shared.phase() == VoicePhase::Approval;
                let is_denial = {
                    let lower = text.to_lowercase();
                    [
                        "no", "nope", "deny", "cancel", "stop", "nej", "nä", "avbryt", "neka",
                        "stopp",
                    ]
                    .iter()
                    .any(|w| {
                        lower
                            .split_whitespace()
                            .any(|tok| tok.trim_matches(|c: char| !c.is_alphanumeric()) == *w)
                    })
                };
                // Never let a spoken "yes" over our own approval prompt auto-approve it.
                if is_approval && !is_denial && !asks_for_quiet(&text) {
                    true
                } else {
                    !asks_for_quiet(&text)
                        && (!self.is_said(&beyond_reply(&text, &reply))
                            || is_own_voice(&text, &reply))
                }
            };
        if text.is_empty() || is_filler(&text) || is_echo {
            self.shared.set_gain(1.0);
            self.shared.emit(VoiceLiveEvent::Nothing);
            return Ok(());
        }
        if let Some(verifier) = &self.verifier
            && !stops_for_anyone(&self.desktop, &text)
        {
            match verifier.matches(&self.store, &audio) {
                Ok(true) => {}
                Ok(false) => {
                    self.shared.set_gain(1.0);
                    self.shared.emit(VoiceLiveEvent::Rejected);
                    return Ok(());
                }
                Err(error) => {
                    self.shared.set_gain(1.0);
                    self.shared.emit(VoiceLiveEvent::Problem {
                        message: error.to_string(),
                    });
                    self.shared.emit(VoiceLiveEvent::Nothing);
                    return Ok(());
                }
            }
        }
        if over_reply || speaking_now {
            self.shared.hush(true);
        }
        self.shared.set_gain(1.0);
        self.language.clone_from(&language);
        self.finish(text, language, early, quiet_ms, decided);
        Ok(())
    }

    /// Do what needs no model and report the rest.
    fn finish(
        &mut self,
        text: String,
        language: String,
        early: Option<Target>,
        pause_ms: u32,
        decided: Instant,
    ) {
        let phase = self.shared.phase();
        let speech = Speech::of(&language);
        self.shared.touch();
        if let Some(done) = (self.schedule)(&text, speech) {
            let spoken = done.spoken.clone();
            self.shared.emit(VoiceLiveEvent::Heard {
                text,
                language: language.clone(),
                rest: String::new(),
                done: vec![done.label],
                failed: None,
                control: None,
                phase,
                pause_ms,
                recognized_ms: u32::try_from(decided.elapsed().as_millis()).unwrap_or(u32::MAX),
            });
            if !spoken.is_empty() {
                say(&self.shared, &self.say, spoken, language, false);
            }
            return;
        }
        let mut outcome = carry_out(
            &self.desktop,
            &self.act,
            &text,
            speech,
            phase,
            early.as_ref(),
        );
        if outcome.control == Some(VoiceControl::Sleep) && self.shared.wake_enabled() {
            // With a wake word, "sleep" ends the session; it does not turn the
            // microphone off.
            outcome.control = None;
            outcome.done.push(match speech {
                Speech::English => "Sleeping".to_owned(),
                Speech::Swedish => "Sover".to_owned(),
            });
            outcome.spoken = match speech {
                Speech::English => "Going to sleep.".to_owned(),
                Speech::Swedish => "Jag sover.".to_owned(),
            };
            self.shared.go_dormant();
        }
        self.shared.emit(VoiceLiveEvent::Heard {
            text,
            language: language.clone(),
            rest: outcome.rest,
            done: outcome.done,
            failed: outcome.failed,
            control: outcome.control,
            phase,
            pause_ms,
            recognized_ms: u32::try_from(decided.elapsed().as_millis()).unwrap_or(u32::MAX),
        });
        if !outcome.spoken.is_empty() {
            say(&self.shared, &self.say, outcome.spoken, language, false);
        }
    }
}

/// What came of a command before any model was asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceOutcome {
    /// What is left for the agent. Empty when everything is done.
    pub rest: String,
    pub done: Vec<String>,
    pub failed: Option<String>,
    pub control: Option<VoiceControl>,
    /// Said aloud when nothing is left to do.
    #[serde(skip)]
    pub(crate) spoken: String,
}

pub(crate) fn carry_out(
    desktop: &Desktop,
    act: &dyn Fn(&Step, Speech) -> Result<Done, String>,
    text: &str,
    speech: Speech,
    phase: VoicePhase,
    early: Option<&Target>,
) -> VoiceOutcome {
    let plan = desktop.plan(text);
    let mut outcome = VoiceOutcome {
        rest: text.to_owned(),
        control: plan.steps.iter().find_map(|step| match step {
            Step::Control(control) => Some(*control),
            _ => None,
        }),
        ..VoiceOutcome::default()
    };
    if phase != VoicePhase::Idle && outcome.control.is_none() && asks_for_quiet(text) {
        outcome.control = Some(VoiceControl::Stop);
    }
    if outcome.control.is_some() {
        outcome.rest.clear();
    } else if phase == VoicePhase::Idle && !plan.steps.is_empty() {
        outcome.rest = plan.rest;
        let mut spoken = Vec::new();
        for step in &plan.steps {
            if let (Step::Open(target), Some(early)) = (step, early)
                && target == early
            {
                outcome.done.push(speech_label(target, speech));
                continue;
            }
            match act(step, speech) {
                Ok(result) => {
                    outcome.done.push(result.label);
                    if !result.spoken.is_empty() {
                        spoken.push(result.spoken);
                    }
                }
                Err(message) => outcome.failed = Some(message),
            }
        }
        if outcome.rest.is_empty() {
            outcome.spoken = spoken.join(" ");
        }
    } else if let Some(early) = early {
        // Opened on words that were corrected later: the rest still counts.
        outcome.done.push(speech_label(early, speech));
        if let Some(after) = crate::desktop::after_first(text) {
            outcome.rest = after;
        }
    }
    outcome
}

fn speech_label(target: &Target, speech: Speech) -> String {
    match speech {
        Speech::English => format!("Opening {}.", target.label()),
        Speech::Swedish => format!("Öppnar {}.", target.label()),
    }
}

/// Swedish or English, by the words only one of them has. For replies, and for
/// recognizers that do not say.
pub(crate) fn spoken_language<'a>(text: &str, otherwise: &'a str) -> &'a str {
    let lower = text.to_lowercase();
    let count = |known: &[&str]| {
        words(&lower)
            .iter()
            .filter(|word| known.contains(&word.as_str()))
            .count()
    };
    let swedish = count(&[
        "och", "är", "jag", "det", "att", "en", "ett", "som", "på", "för", "inte", "med", "har",
        "du", "kan", "vad", "till", "av", "den", "öppna", "hej", "vill", "din", "nu", "ska",
    ]) + usize::from(lower.contains(['å', 'ä', 'ö'])) * 2;
    let english = count(&[
        "the", "and", "is", "you", "that", "of", "to", "it", "what", "for", "are", "was", "with",
        "this", "have", "open", "can", "your", "not", "will", "be", "a",
    ]);
    match swedish.cmp(&english) {
        std::cmp::Ordering::Greater => "sv",
        std::cmp::Ordering::Less => "en",
        std::cmp::Ordering::Equal => otherwise,
    }
}

// ---------------------------------------------------------------------------
// Speaking
// ---------------------------------------------------------------------------

enum Voice {
    Fast(Arc<FastVoice>),
    Endpoint(TtsRequest, tokio::runtime::Handle),
    None,
}

impl Voice {
    fn sound(&self, text: &str, language: &str) -> Result<(Vec<f32>, u32), EngineError> {
        match self {
            Self::Fast(voice) => voice.speak(text, language),
            Self::Endpoint(request, runtime) => {
                let audio = runtime.block_on(engine_speech::synthesize(request, text))?;
                Ok(decode_wav(&audio.bytes)?)
            }
            Self::None => Ok((Vec::new(), RATE)),
        }
    }
}

fn say(shared: &Shared, queue: &Sender<SayJob>, text: String, language: String, more: bool) {
    shared.more.store(more, Ordering::SeqCst);
    if text.trim().is_empty() {
        return;
    }
    // A sentence queued before the one before it is heard is part of the reply.
    if !shared.speaking.load(Ordering::SeqCst) && shared.pending.load(Ordering::SeqCst) == 0 {
        shared.reply().clear();
    }
    {
        let mut reply = shared.reply();
        reply.push(' ');
        reply.push_str(&text);
    }
    shared.pending.fetch_add(1, Ordering::SeqCst);
    let turn = shared.turn.load(Ordering::SeqCst);
    if queue
        .send(SayJob {
            text,
            language,
            turn,
        })
        .is_err()
    {
        shared.pending.fetch_sub(1, Ordering::SeqCst);
    }
}

fn speak_queue(shared: &Shared, voice: &Voice, queue: &Receiver<SayJob>) {
    while let Ok(job) = queue.recv() {
        let is_current = || {
            shared.turn.load(Ordering::SeqCst) == job.turn && !shared.stop.load(Ordering::SeqCst)
        };
        if is_current() {
            match voice.sound(&job.text, &job.language) {
                Ok((samples, rate)) if !samples.is_empty() => {
                    let _playing = shared.playing.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(player) = &shared.player
                        && is_current()
                    {
                        shared.speaking.store(true, Ordering::SeqCst);
                        match player.play(&samples, rate) {
                            Ok(()) => shared.emit(VoiceLiveEvent::Speaking {
                                text: job.text.clone(),
                            }),
                            Err(error) => shared.emit(VoiceLiveEvent::Problem {
                                message: error.to_string(),
                            }),
                        }
                    }
                }
                Ok(_) => {}
                Err(error) => shared.emit(VoiceLiveEvent::Problem {
                    message: error.to_string(),
                }),
            }
        }
        shared.pending.fetch_sub(1, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------------------
// The engine's side
// ---------------------------------------------------------------------------

struct Conversation {
    shared: Arc<Shared>,
    say: Sender<SayJob>,
    listener: JoinHandle<()>,
}

#[derive(Default)]
pub(crate) struct VoiceLive {
    current: Mutex<Option<Conversation>>,
    desktop: Arc<Desktop>,
    /// Starting and stopping take turns, so that two starts never leave a
    /// microphone open that nothing listens to.
    switching: tokio::sync::Mutex<()>,
}

impl VoiceLive {
    fn current(&self) -> std::sync::MutexGuard<'_, Option<Conversation>> {
        self.current
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn is_active(&self) -> bool {
        self.current().is_some()
    }

    fn stop(&self) {
        let conversation = self.current().take();
        if let Some(conversation) = conversation {
            conversation.shared.stop.store(true, Ordering::SeqCst);
            conversation.shared.hush(true);
            drop(conversation.say);
            let _ = conversation.listener.join();
        }
    }
}

impl Engine {
    pub(crate) fn desktop(&self) -> Arc<Desktop> {
        Arc::clone(&self.inner.voice_live.desktop)
    }

    /// Open the microphone and keep the conversation going until
    /// [`Engine::voice_live_stop`]. A conversation that still runs is replaced.
    pub async fn voice_live_start(
        &self,
        consent_remote: bool,
        sink: UnboundedSender<VoiceLiveEvent>,
    ) -> Result<(), EngineError> {
        let _switching = self.inner.voice_live.switching.lock().await;
        self.stop_voice_live().await?;
        let settings = self.voice_settings()?;
        let runtime = tokio::runtime::Handle::current();
        let (stt, stt_local) = self.voice_stt_request(&settings, consent_remote)?;
        let fixed_language = language_hint(settings.stt_language_mode, &settings.stt_language);
        let languages = preferred_languages(fixed_language.as_deref());
        let asr = self.tinyasr_runtime();
        let recognizer = match stt {
            None => Recognizer::Local(Arc::clone(&asr)),
            Some(request) => Recognizer::Remote(request, runtime.clone()),
        };
        let streaming = stt_local && matches!(recognizer, Recognizer::Local(_));
        let fast = self.fast_voice();
        let voice = match self.voice_tts_request(&settings, consent_remote) {
            _ if settings.tts_engine == "fast" && fast.is_ready() => Voice::Fast(Arc::clone(&fast)),
            Ok(Some(request)) => Voice::Endpoint(request, runtime),
            Ok(None) if fast.is_ready() => Voice::Fast(Arc::clone(&fast)),
            Ok(None) => Voice::None,
            Err(error) => {
                let _ = sink.send(VoiceLiveEvent::Problem {
                    message: error.to_string(),
                });
                Voice::None
            }
        };
        let live = Arc::clone(&self.inner.voice_live);
        let wake_word = settings.wake_word.clone();
        let wake_minutes = settings.wake_minutes.clamp(1, 60);
        let verifier = self.voice_id_check();
        let store = self.retention_store();
        let schedule_engine = self.clone();
        tokio::task::spawn_blocking(move || {
            let desktop = Arc::clone(&live.desktop);
            // Everything the first sentence needs, while the microphone opens.
            let warm_asr = streaming.then(|| Arc::clone(&asr));
            let warm_voice = matches!(voice, Voice::Fast(_)).then(|| Arc::clone(&fast));
            let warm_languages = languages.clone();
            let warm_desktop = Arc::clone(&desktop);
            std::thread::spawn(move || {
                if let Some(asr) = warm_asr {
                    asr.warm(&warm_languages);
                }
                let _ = warm_desktop.apps();
                if let Some(voice) = warm_voice {
                    voice.warm(&warm_languages);
                }
            });
            let player = match voice {
                Voice::None => None,
                _ => match Player::start() {
                    Ok(player) => Some(player),
                    Err(error) => {
                        let _ = sink.send(VoiceLiveEvent::Problem {
                            message: error.to_string(),
                        });
                        None
                    }
                },
            };
            let device = settings.input_device.clone();
            let backend = settings.input_backend.clone();
            let mic = MicStream::start(device.as_deref(), Some(&backend))?;
            let shared =
                Arc::new(Shared {
                    stop: AtomicBool::new(false),
                    muted: AtomicBool::new(false),
                    phase: AtomicU8::new(0),
                    turn: AtomicU64::new(0),
                    pending: AtomicUsize::new(0),
                    more: AtomicBool::new(false),
                    speaking: AtomicBool::new(false),
                    reply: Mutex::new(String::new()),
                    playing: Mutex::new(()),
                    ended: Mutex::new(None),
                    player,
                    wake_word: wake_word.clone(),
                    wake_minutes,
                    // Start listening immediately when voice mode is opened; go dormant after silence or "sleep".
                    dormant: AtomicBool::new(false),
                    until: Mutex::new((!wake_word.is_empty()).then(|| {
                        Instant::now() + Duration::from_secs(u64::from(wake_minutes) * 60)
                    })),
                    sink,
                });
            shared.emit(VoiceLiveEvent::Ready {
                device: mic.info().device.clone(),
                streaming,
                wake_word,
                wake_minutes,
                voice_id: verifier.is_some(),
            });
            let resampler = StreamResampler::new(mic.rate(), RATE)?;
            let reference = shared
                .player
                .as_ref()
                .map(|player| {
                    // Both start to count now.
                    let _ = player.take_played();
                    Reference::new(player.sample_rate())
                })
                .transpose()?;
            let (say, queue) = channel();
            let speaker = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("elucid-voice-speak".to_owned())
                .spawn(move || speak_queue(&speaker, &voice, &queue))?;
            let listener = Listener {
                shared: Arc::clone(&shared),
                open: Box::new(move || {
                    MicStream::start(device.as_deref(), Some(&backend))
                        .map(|mic| Box::new(mic) as Box<dyn Source>)
                }),
                source: Some((Box::new(mic), resampler)),
                waiting: VecDeque::new(),
                detector: asr
                    .speech_detector()
                    .map(|detector| (detector, tinyasr::VadState::new())),
                noise: 0.01,
                reference,
                drift: Drift::default(),
                heard_since: 0,
                canceller: EchoCanceller::default(),
                echo: Echo::default(),
                level_frames: 0,
                level: 0.0,
                recognizer,
                language: languages
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "en".to_owned()),
                languages,
                fixed_language,
                desktop,
                act: Box::new(crate::desktop::run),
                schedule: Box::new(move |text, speech| {
                    schedule_engine
                        .handle_routine_from_text(text, speech)
                        .or_else(|| schedule_engine.create_schedule_from_text(text, speech))
                }),
                verifier,
                store,
                say: say.clone(),
            };
            let listener = std::thread::Builder::new()
                .name("elucid-voice-listen".to_owned())
                .spawn(move || {
                    let shared = Arc::clone(&listener.shared);
                    // The interface must not go on saying that it listens.
                    let run = std::panic::AssertUnwindSafe(|| listener.run());
                    if std::panic::catch_unwind(run).is_err() {
                        shared.hush(true);
                        shared.emit(VoiceLiveEvent::Stopped {
                            error: Some("listening stopped unexpectedly".to_owned()),
                        });
                    }
                })?;
            *live.current() = Some(Conversation {
                shared,
                say,
                listener,
            });
            Ok::<_, EngineError>(())
        })
        .await?
    }

    pub async fn voice_live_stop(&self) -> Result<(), EngineError> {
        let _switching = self.inner.voice_live.switching.lock().await;
        self.stop_voice_live().await
    }

    async fn stop_voice_live(&self) -> Result<(), EngineError> {
        let live = Arc::clone(&self.inner.voice_live);
        let asr = self.tinyasr_runtime();
        let fast = self.fast_voice();
        tokio::task::spawn_blocking(move || {
            live.stop();
            asr.release();
            fast.release();
        })
        .await?;
        Ok(())
    }

    /// Tell the listener what the agent is doing.
    pub fn voice_live_phase(&self, phase: VoicePhase) {
        if let Some(conversation) = self.inner.voice_live.current().as_ref() {
            conversation
                .shared
                .phase
                .store(phase as u8, Ordering::SeqCst);
        }
    }

    /// Turn the microphone off and on without ending the conversation.
    pub fn voice_live_mute(&self, muted: bool) {
        if let Some(conversation) = self.inner.voice_live.current().as_ref() {
            conversation.shared.muted.store(muted, Ordering::SeqCst);
        }
    }

    /// Read one more piece of the reply. `more`: the reply is not complete yet.
    pub fn voice_live_say(&self, text: &str, language: Option<&str>, more: bool) {
        if let Some(conversation) = self.inner.voice_live.current().as_ref() {
            conversation.shared.touch();
            let text = crate::voice::speakable_text(text);
            let language = spoken_language(&text, language.unwrap_or("en")).to_owned();
            say(
                &conversation.shared,
                &conversation.say,
                text,
                language,
                more,
            );
        }
    }

    /// A command that was typed: the same shortcuts as a spoken one.
    pub async fn voice_typed(&self, text: String) -> Result<VoiceOutcome, EngineError> {
        let desktop = self.desktop();
        let language = spoken_language(&text, "en").to_owned();
        let speech = Speech::of(&language);
        let outcome = if let Some(done) = self
            .handle_routine_from_text(&text, speech)
            .or_else(|| self.create_schedule_from_text(&text, speech))
        {
            VoiceOutcome {
                rest: String::new(),
                done: vec![done.label],
                failed: None,
                control: None,
                spoken: done.spoken,
            }
        } else {
            tokio::task::spawn_blocking(move || {
                carry_out(
                    &desktop,
                    &crate::desktop::run,
                    &text,
                    speech,
                    VoicePhase::Idle,
                    None,
                )
            })
            .await?
        };
        if !outcome.spoken.is_empty() {
            self.voice_live_say(&outcome.spoken, Some(&language), false);
        }
        Ok(outcome)
    }

    pub fn voice_live_hush(&self) {
        if let Some(conversation) = self.inner.voice_live.current().as_ref() {
            conversation.shared.hush(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_still_counts_when_another_voice_is_speaking() {
        let desktop = Desktop::default();
        assert!(stops_for_anyone(&desktop, "Stop"));
        assert!(stops_for_anyone(&desktop, "Hold on"));
        assert!(stops_for_anyone(&desktop, "Vänta lite"));
        assert!(stops_for_anyone(&desktop, "Scratch that"));
        assert!(!stops_for_anyone(&desktop, "Open Firefox"));
        assert!(!stops_for_anyone(&desktop, "Stop the music"));
        assert!(!stops_for_anyone(&desktop, "Don't stop"));
    }

    #[test]
    fn a_finished_sentence_ends_sooner_than_a_pause_for_thought() {
        let idle = VoicePhase::Idle;
        let sure = pause_needed("What is the weather today?", Some(0.9), idle, false, true);
        let unsure = pause_needed("I would like", Some(0.1), idle, false, true);
        let command = pause_needed("Open Firefox.", None, idle, true, true);
        assert!(command < sure && sure < unsure, "{command} {sure} {unsure}");
        assert!(pause_needed("Open Firefox and", Some(0.9), idle, false, true) >= 1_000);
        assert!(pause_needed("skriv ett mejl till", Some(0.9), idle, false, true) >= 1_000);
        assert!(pause_needed("Open", Some(0.9), idle, false, true) >= 1_000);
        assert!(pause_needed("Öppna", Some(0.9), idle, false, true) >= 1_000);
        assert!(pause_needed("Can you", Some(0.9), idle, false, true) >= 1_000);
        assert!(pause_needed("Search for", Some(0.9), idle, false, true) >= 1_000);
        assert!(pause_needed("Sök efter", Some(0.9), idle, false, true) >= 1_000);
        assert!(pause_needed("Open Firefox", Some(0.9), idle, false, true) < 400);
        // A question is finished even when its last word often starts more.
        for question in [
            "What are you waiting for?",
            "Who is that?",
            "Vad väntar du på?",
            "Vem är det?",
        ] {
            let pause = pause_needed(question, Some(0.9), idle, false, true);
            assert!(pause < 400, "{question}: {pause}");
        }
        assert!(pause_needed("yes", None, VoicePhase::Approval, false, true) < 300);
        // A recognizer that hears nothing yet gets a fixed pause.
        assert_eq!(pause_needed("", None, idle, false, false), 700);
    }

    #[test]
    fn the_reply_coming_back_is_told_from_a_person() {
        let reply = "The capital of Sweden is Stockholm, known for its archipelago.";
        assert!(is_own_voice("capital of Sweden is Stockholm", reply));
        assert!(is_own_voice(
            "the capital of sweeten is stockholm known",
            reply
        ));
        assert!(is_own_voice("arky pelago", reply));
        assert!(is_own_voice(
            "Photos in this",
            "Photosynthesis is a process."
        ));
        assert!(!is_own_voice("what about Norway then", reply));
        assert!(!is_own_voice("hur många bor i Lund", reply));
        assert!(!is_own_voice("", reply));
        assert_eq!(beyond_reply("known for, stop its", reply), "stop");
        assert_eq!(
            strip_reply_echo(
                "What would you like me to do? Press the reject all button.",
                "I'm not sure what you mean by opening you two. Could you clarify what you'd like me to do?"
            ),
            "Press the reject all button."
        );
        assert_eq!(strip_reply_echo("Open YouTube", reply), "Open YouTube");
        assert_eq!(
            strip_reply_echo(
                "Press the reject all button the capital of Sweden is Stockholm",
                reply
            ),
            "Press the reject all button"
        );
        assert!(asks_for_quiet("Stop!"));
        assert!(asks_for_quiet("Okej, sluta prata nu"));
        assert!(!asks_for_quiet("stop the server on port 3000"));
        assert!(is_filler("Mm. Hmm"));
        assert!(!is_filler("ja"));
    }

    #[test]
    fn echo_is_learned_and_a_louder_voice_still_gets_through() {
        let mut echo = Echo::default();
        assert!(!echo.is_louder(0.1, 0.2), "not before it is known");
        for _ in 0..40 {
            echo.learn(0.04, 0.2);
        }
        assert!(!echo.is_louder(0.05, 0.2));
        assert!(echo.is_louder(0.12, 0.2));
        assert!(echo.is_louder(0.02, 0.0), "nothing is playing");
    }

    #[test]
    fn the_wake_word_is_heard_alone_after_a_greeting_or_in_a_fuzzy_form() {
        assert_eq!(
            wake_heard("Elucid, what time is it?", "elucid"),
            WakeHeard::Command("what time is it?".to_owned())
        );
        assert_eq!(
            wake_heard("Hey Elucid, open Firefox.", "elucid"),
            WakeHeard::Command("open Firefox.".to_owned())
        );
        assert_eq!(
            wake_heard("Okay, Elucid, what is the capital of Sweden?", "elucid"),
            WakeHeard::Command("what is the capital of Sweden?".to_owned())
        );
        assert_eq!(wake_heard("Elucid.", "elucid"), WakeHeard::Bare);
        assert_eq!(
            wake_heard("Elusid, vad är klockan?", "elucid"),
            WakeHeard::Command("vad är klockan?".to_owned())
        );
        assert_eq!(
            wake_heard("Okej, Elucida, vad är klockan?", "elucid"),
            WakeHeard::Command("vad är klockan?".to_owned())
        );
        assert_eq!(wake_heard("Hey Elucid.", "elucid"), WakeHeard::Bare);
        assert_eq!(
            wake_heard("Lucid, open Firefox.", "elucid"),
            WakeHeard::Command("open Firefox.".to_owned())
        );
        assert_eq!(
            wake_heard("Hey alucid, what time is it?", "elucid"),
            WakeHeard::Command("what time is it?".to_owned())
        );
        assert_eq!(
            wake_heard("Elusive, close LibreWolf.", "elucid"),
            WakeHeard::Command("close LibreWolf.".to_owned())
        );
        // Mentions are not a wake word, and a different name is not either.
        assert_eq!(
            wake_heard("the Elucid team is great", "elucid"),
            WakeHeard::None
        );
        assert_eq!(
            wake_heard("I told Elucid about it", "elucid"),
            WakeHeard::None
        );
        assert_eq!(wake_heard("open Firefox", "elucid"), WakeHeard::None);
        assert_eq!(wake_heard("what time is it?", "elucid"), WakeHeard::None);
        // Two-word wake words work too.
        assert_eq!(
            wake_heard("hey computer open the calendar", "hey computer"),
            WakeHeard::Command("open the calendar".to_owned())
        );
        assert_eq!(wake_heard("anything", ""), WakeHeard::None);
    }

    #[test]
    fn only_an_idle_listener_acts_and_a_stop_always_counts() {
        let desktop = Desktop::default();
        let acted = std::cell::Cell::new(0);
        let act = |_: &Step, _: Speech| {
            acted.set(acted.get() + 1);
            Ok(Done {
                label: "done".to_owned(),
                spoken: "Done.".to_owned(),
            })
        };
        let carry = |text: &str, phase, early: Option<&Target>| {
            carry_out(&desktop, &act, text, Speech::English, phase, early)
        };
        let busy = carry("Open youtube.com", VoicePhase::Busy, None);
        assert_eq!((acted.get(), busy.rest.as_str()), (0, "Open youtube.com"));
        let stop = carry("Okay, stop now", VoicePhase::Busy, None);
        assert_eq!(
            (stop.control, stop.rest.as_str()),
            (Some(VoiceControl::Stop), "")
        );
        let idle = carry("Open youtube.com", VoicePhase::Idle, None);
        assert_eq!(
            (acted.get(), idle.rest.as_str(), idle.spoken.as_str()),
            (1, "", "Done.")
        );
        // What was opened while the user was still talking is not opened again.
        let target = desktop.early("open youtube.com and find a video").unwrap();
        let rest = carry(
            "Open youtube.com and find a video",
            VoicePhase::Idle,
            Some(&target),
        );
        assert_eq!((acted.get(), rest.rest.as_str()), (1, "find a video"));
        assert!(rest.spoken.is_empty() && rest.done.len() == 1);
    }

    #[test]
    fn replies_are_read_in_their_own_language() {
        assert_eq!(spoken_language("Jag har öppnat kalendern.", "en"), "sv");
        assert_eq!(spoken_language("I have opened the calendar.", "sv"), "en");
        assert_eq!(spoken_language("Firefox", "sv"), "sv");
    }

    /// Sound from a file, as fast as it is asked for, and then silence.
    struct Clip {
        samples: Vec<f32>,
        at: usize,
    }

    impl Source for Clip {
        fn rate(&self) -> u32 {
            RATE
        }

        fn next(&mut self, _: Duration) -> Result<Option<Vec<f32>>, SpeechError> {
            let end = self.at + 320;
            let block = (self.at..end)
                .map(|at| self.samples.get(at).copied().unwrap_or(0.0))
                .collect();
            self.at = end;
            Ok(Some(block))
        }
    }

    fn hear(
        clip: &std::path::Path,
        data: &std::path::Path,
        phase: VoicePhase,
    ) -> Vec<VoiceLiveEvent> {
        let (samples, rate) = decode_wav(&std::fs::read(clip).unwrap()).unwrap();
        let samples = engine_speech::resample_mono(&samples, rate, RATE).unwrap();
        let asr = Arc::new(TinyAsrRuntime::new(data));
        let (sink, mut events) = tokio::sync::mpsc::unbounded_channel();
        let (say, _queue) = channel();
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            muted: AtomicBool::new(false),
            phase: AtomicU8::new(phase as u8),
            turn: AtomicU64::new(0),
            pending: AtomicUsize::new(0),
            more: AtomicBool::new(false),
            speaking: AtomicBool::new(false),
            reply: Mutex::new(String::new()),
            playing: Mutex::new(()),
            ended: Mutex::new(None),
            player: None,
            wake_word: String::new(),
            wake_minutes: 5,
            dormant: AtomicBool::new(false),
            until: Mutex::new(None),
            sink,
        });
        let mut lead = vec![0.0; RATE as usize / 2];
        lead.extend(samples);
        let listener = Listener {
            shared: Arc::clone(&shared),
            open: Box::new(|| Err(SpeechError::NoInputDevice)),
            source: Some((
                Box::new(Clip {
                    samples: lead,
                    at: 0,
                }),
                StreamResampler::new(RATE, RATE).unwrap(),
            )),
            waiting: VecDeque::new(),
            detector: asr
                .speech_detector()
                .map(|detector| (detector, tinyasr::VadState::new())),
            noise: 0.01,
            reference: None,
            drift: Drift::default(),
            heard_since: 0,
            canceller: EchoCanceller::default(),
            echo: Echo::default(),
            level_frames: 0,
            level: 0.0,
            recognizer: Recognizer::Local(asr),
            languages: vec!["en".to_owned(), "sv".to_owned()],
            fixed_language: None,
            language: "en".to_owned(),
            desktop: Arc::new(Desktop::default()),
            act: Box::new(|step, _| {
                Ok(Done {
                    label: format!("{step:?}"),
                    spoken: String::new(),
                })
            }),
            schedule: Box::new(|_, _| None),
            verifier: None,
            store: Arc::new(engine_store::Store::open(&data.join("store.db")).unwrap()),
            say,
        };
        let thread = std::thread::spawn(move || listener.run());
        let mut seen = Vec::new();
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(60) {
            match events.try_recv() {
                Ok(event) => {
                    let is_over = matches!(event, VoiceLiveEvent::Heard { .. });
                    if !matches!(event, VoiceLiveEvent::Level { .. }) {
                        seen.push(event);
                    }
                    if is_over {
                        break;
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        shared.stop.store(true, Ordering::SeqCst);
        thread.join().unwrap();
        seen
    }

    /// Needs the speech model and clips: `ELUCID_TEST_DATA_DIR` and
    /// `ELUCID_TEST_CLIPS`, a folder of WAV files. Prints what was heard.
    #[test]
    fn real_clips_are_heard_as_they_are_said() {
        let (Some(data), Some(clips)) = (
            std::env::var_os("ELUCID_TEST_DATA_DIR"),
            std::env::var_os("ELUCID_TEST_CLIPS"),
        ) else {
            return;
        };
        let mut paths = std::fs::read_dir(clips)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ending| ending == "wav"))
            .collect::<Vec<_>>();
        paths.sort();
        for path in paths {
            let events = hear(&path, std::path::Path::new(&data), VoicePhase::Idle);
            eprintln!("== {}", path.file_name().unwrap().to_string_lossy());
            for event in &events {
                eprintln!("   {event:?}");
            }
            assert!(
                matches!(events.last(), Some(VoiceLiveEvent::Heard { text, .. }) if !text.is_empty()),
                "{} was not heard",
                path.display()
            );
        }
    }

    #[test]
    fn the_speakers_are_kept_in_step_with_the_microphone() {
        // The speakers give 0.1 % more samples than the microphone counts.
        let mut drift = Drift::default();
        let mut played_total = 0;
        let mut out_total = 0;
        let mut position_error = Vec::new();
        for block in 0..2_000 {
            let heard = 512;
            let due = ((block + 1) * heard) as f64 * 1.001;
            let count = due as usize - played_total;
            let played = (0..count)
                .map(|at| ((played_total + at) as f32 / 10.0).sin())
                .collect::<Vec<_>>();
            played_total += count;
            let out = drift.follow(&played, heard);
            assert_eq!(out.len(), heard);
            out_total += out.len();
            if block > 1_500 {
                // Where the output stands in the played sound, against the
                // microphone's count.
                position_error.push(played_total as f64 / 1.001 - out_total as f64);
            }
        }
        let first = position_error[0];
        let last = position_error[position_error.len() - 1];
        assert!(
            (last - first).abs() < 64.0,
            "drifted {} samples",
            last - first
        );
        assert!((drift.ratio - 1.001).abs() < 0.0005, "{}", drift.ratio);
    }

    #[test]
    fn a_sentence_queued_before_the_first_is_heard_belongs_to_the_reply() {
        let (sink, _events) = tokio::sync::mpsc::unbounded_channel();
        let (queue, jobs) = channel();
        let shared = Shared {
            stop: AtomicBool::new(false),
            muted: AtomicBool::new(false),
            phase: AtomicU8::new(0),
            turn: AtomicU64::new(0),
            pending: AtomicUsize::new(0),
            more: AtomicBool::new(false),
            speaking: AtomicBool::new(false),
            reply: Mutex::new(String::new()),
            playing: Mutex::new(()),
            ended: Mutex::new(None),
            player: None,
            wake_word: String::new(),
            wake_minutes: 5,
            dormant: AtomicBool::new(false),
            until: Mutex::new(None),
            sink,
        };
        say(
            &shared,
            &queue,
            "Stockholm.".to_owned(),
            "en".to_owned(),
            true,
        );
        say(
            &shared,
            &queue,
            "It has many islands.".to_owned(),
            "en".to_owned(),
            true,
        );
        assert_eq!(shared.reply().trim(), "Stockholm. It has many islands.");
        // Once the reply is over, the next one starts afresh.
        shared.pending.store(0, Ordering::SeqCst);
        say(&shared, &queue, "Yes?".to_owned(), "en".to_owned(), false);
        assert_eq!(shared.reply().trim(), "Yes?");
        drop(jobs);
    }
}
