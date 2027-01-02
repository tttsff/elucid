//! Things a spoken command can do on this computer without asking a model.
//!
//! Everything here is something the user said in so many words, is easy to take
//! back, and is found by plain rules: opening an app, a site or a folder, going
//! to a window, sound, media keys, brightness, workspaces and the time. What the
//! rules do not know for certain goes to the agent, which asks before it acts.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const APP_CACHE: Duration = Duration::from_secs(60);
/// "Open mail and open the calendar and ..." runs at most this many steps.
const MAX_STEPS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Speech {
    English,
    Swedish,
}

impl Speech {
    pub(crate) fn of(language: &str) -> Self {
        if language.to_ascii_lowercase().starts_with("sv") {
            Self::Swedish
        } else {
            Self::English
        }
    }

    fn pick(self, english: impl Into<String>, swedish: impl Into<String>) -> String {
        match self {
            Self::English => english.into(),
            Self::Swedish => swedish.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DesktopApp {
    pub id: String,
    pub name: String,
    names: Vec<String>,
    categories: Vec<String>,
    window_class: String,
    exec: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    Url { url: String, label: String },
    App(DesktopApp),
    Folder { path: PathBuf, label: String },
}

impl Target {
    pub(crate) fn label(&self) -> &str {
        match self {
            Self::Url { label, .. } | Self::Folder { label, .. } => label,
            Self::App(app) => &app.name,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Volume {
    Up,
    Down,
    Mute,
    Unmute,
    To(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Media {
    Play,
    Pause,
    Next,
    Previous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Workspace {
    Number(u8),
    Next,
    Previous,
}

/// What is about the conversation itself. The app carries these out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceControl {
    Stop,
    Sleep,
    Exit,
    Repeat,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Open(Target),
    Switch(DesktopApp),
    Volume(Volume),
    Media(Media),
    Brightness { up: bool },
    Workspace(Workspace),
    CloseWindow,
    Fullscreen,
    Screenshot,
    BrowserTab(TabAction),
    Scroll(ScrollAction),
    Edit(EditAction),
    Seek { forward: bool },
    AudioOutput { headphones: bool },
    MicMute(bool),
    Dictate(String),
    Time,
    Date,
    Help,
    Control(VoiceControl),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TabAction {
    Next,
    Previous,
    New,
    Close,
    Reopen,
    Back,
    Forward,
    Refresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScrollAction {
    Down,
    Up,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditAction {
    Undo,
    Redo,
    Copy,
    Paste,
    SelectAll,
}

/// What was carried out, for the screen and for the voice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Done {
    pub label: String,
    /// Empty when the effect speaks for itself, as with the volume.
    pub spoken: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    pub steps: Vec<Step>,
    /// What is left for the agent, in the user's own words.
    pub rest: String,
}

#[derive(Default)]
pub(crate) struct Desktop {
    apps: Mutex<Option<(Instant, Vec<DesktopApp>)>>,
}

impl Desktop {
    pub(crate) fn apps(&self) -> Vec<DesktopApp> {
        let mut slot = self.apps.lock().unwrap_or_else(|error| error.into_inner());
        if let Some((read, apps)) = slot.as_ref()
            && read.elapsed() < APP_CACHE
        {
            return apps.clone();
        }
        let apps = installed_apps();
        *slot = Some((Instant::now(), apps.clone()));
        apps
    }

    /// Names and commands a recognizer should expect, the likeliest first: it
    /// takes about sixty of them.
    pub(crate) fn expected_phrases(&self, speech: Speech) -> Vec<String> {
        const MOST_APPS: usize = 18;
        const MOST_SITES: usize = 18;
        let commands: &[&str] = match speech {
            Speech::English => &["volume", "workspace"],
            // Not "öppna" by itself: it would win over the names that follow it.
            Speech::Swedish => &[
                "höj volymen",
                "sänk volymen",
                "sluta lyssna",
                "arbetsyta",
                "vad är klockan",
                "stäng fönstret",
                "kalendern",
            ],
        };
        let mut apps = self
            .apps()
            .into_iter()
            .filter(|app| app.name.split_whitespace().count() <= 3 && app.name.len() >= 4)
            .collect::<Vec<_>>();
        // What people open by voice comes before the tools of the system.
        apps.sort_by_key(|app| {
            let is = |kinds: &[&str]| {
                app.categories
                    .iter()
                    .any(|category| kinds.contains(&category.as_str()))
            };
            if is(&[
                "WebBrowser",
                "TerminalEmulator",
                "InstantMessaging",
                "Email",
                "Player",
            ]) {
                0
            } else if is(&["Settings", "System", "X-KDE-Utilities-Desktop"]) {
                2
            } else {
                1
            }
        });
        let open = match speech {
            Speech::English => "open",
            Speech::Swedish => "öppna",
        };
        let sites = || {
            SITES
                .iter()
                .map(|(_, label, _)| (*label).to_owned())
                .filter(|label| label.len() >= 4)
        };
        // Said on every computer, installed or not.
        let common = ["Firefox", "Chrome", "Spotify"].map(str::to_owned);
        let mut phrases = Vec::new();
        for phrase in commands
            .iter()
            .map(|command| (*command).to_owned())
            // A foreign name is recognized far better together with its verb.
            .chain(
                common
                    .iter()
                    .cloned()
                    .chain(sites().take(5))
                    .chain(apps.iter().take(5).map(|app| app.name.clone()))
                    .map(|name| format!("{open} {name}")),
            )
            .chain(common.iter().cloned())
            .chain(sites().take(MOST_SITES))
            .chain(apps.iter().take(MOST_APPS).map(|app| app.name.clone()))
        {
            if !phrases.contains(&phrase) {
                phrases.push(phrase);
            }
        }
        phrases
    }

    /// Everything in `text` that needs no model, in the order it was said.
    pub(crate) fn plan(&self, text: &str) -> Plan {
        plan_with(without_queue_lead(text), &self.apps())
    }

    /// The thing a sentence that is still going on starts with, once the words
    /// after it show that its name is complete ("open the calendar and ...").
    pub(crate) fn early(&self, partial: &str) -> Option<Target> {
        let clean = clean(partial);
        let (lead, _) = split_first(&clean)?;
        match step(lead, &self.apps())? {
            Step::Open(target) => Some(target),
            _ => None,
        }
    }

    /// Whether the words so far already are a whole command that is safe to run
    /// after the shortest pause.
    pub(crate) fn is_complete(&self, partial: &str) -> bool {
        matches!(
            step(&clean(without_queue_lead(partial)), &self.apps()),
            Some(step) if !matches!(step, Step::CloseWindow | Step::Control(VoiceControl::Exit))
        )
    }
}

/// Drop a leading "after that" so the command that follows can run on its own.
/// The conversation still decides whether that command waits its turn.
pub(crate) fn without_queue_lead(text: &str) -> &str {
    let trimmed = text.trim();
    let lower = trimmed.to_lowercase();
    for lead in [
        "after that",
        "when you're done",
        "when you are done",
        "efter det",
        "efteråt",
        "när du är klar",
    ] {
        if let Some(rest) = lower.strip_prefix(lead) {
            let skipped = trimmed.len() - rest.len();
            let rest = trimmed[skipped..].trim_start_matches([' ', ',', ':', ';']);
            if !rest.is_empty() {
                return rest;
            }
        }
    }
    trimmed
}

fn plan_with(text: &str, apps: &[DesktopApp]) -> Plan {
    let mut steps = Vec::new();
    let mut rest = clean(text);
    while steps.len() < MAX_STEPS && !rest.is_empty() {
        if let Some(found) = step(&rest, apps) {
            steps.push(found);
            rest.clear();
            break;
        }
        let Some((lead, after)) = split_first(&rest) else {
            break;
        };
        // Only getting something ready may happen before the agent has its say.
        match step(lead, apps) {
            Some(found @ (Step::Open(_) | Step::Switch(_))) => {
                let after = after.to_owned();
                steps.push(found);
                rest = after;
            }
            Some(found) if step(after, apps).is_some() => {
                let after = after.to_owned();
                steps.push(found);
                rest = after;
            }
            _ => break,
        }
    }
    Plan { steps, rest }
}

/// What follows the first joining word of a sentence, cleaned up.
pub(crate) fn after_first(text: &str) -> Option<String> {
    split_first(&clean(text)).map(|(_, after)| after.to_owned())
}

/// "a and b" → ("a", "b"), at the first word that joins two commands.
fn split_first(text: &str) -> Option<(&str, &str)> {
    [
        ", and then ",
        " and then ",
        ", och sen ",
        " och sen ",
        " och sedan ",
        ", and ",
        ", och ",
        " and ",
        " och ",
        ", then ",
        " then ",
        ", ",
    ]
    .iter()
    .filter_map(|joint| text.find(joint).map(|at| (at, joint.len())))
    .min_by_key(|(at, length)| (*at, std::cmp::Reverse(*length)))
    .map(|(at, length)| (text[..at].trim(), text[at + length..].trim()))
    .filter(|(lead, after)| !lead.is_empty() && !after.is_empty())
}

/// Lowercase words without the politeness around them.
fn clean(text: &str) -> String {
    let mut spaced = String::with_capacity(text.len() + 8);
    let mut before = ' ';
    for character in text.chars() {
        // Speech recognition glues names it does not know: "OpenLivescore.com".
        if character.is_uppercase() && before.is_lowercase() {
            spaced.push(' ');
        }
        spaced.push(if character == '’' { '\'' } else { character });
        before = character;
    }
    let mut words = spaced
        .to_lowercase()
        .replace(['!', '?', '"', '“', '”'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for (said, meant) in [
        (" dot ", "."),
        (" punkt com", ".com"),
        (" punkt se", ".se"),
        (" punkt nu", ".nu"),
        (" punkt org", ".org"),
        (" punkt net", ".net"),
    ] {
        words = words.replace(said, meant);
    }
    let mut rest = words.trim_matches([' ', '.', ',', ';', ':']);
    loop {
        let before = rest;
        for lead in [
            "please",
            "hey",
            "hi",
            "hello",
            "hej",
            "ok",
            "okay",
            "okej",
            "so",
            "and",
            "then",
            "now",
            "just",
            "elucid",
            "can you",
            "could you",
            "would you",
            "will you",
            "i want you to",
            "kan du",
            "skulle du kunna",
            "kan ni",
            "snälla",
            "nu",
            "vill du",
            "jag vill att du",
            "var snäll och",
        ] {
            if let Some(after) = rest.strip_prefix(lead)
                && after.starts_with([' ', ','])
            {
                rest = after.trim_start_matches([' ', ',']);
            }
        }
        for tail in [
            " please",
            " thanks",
            " thank you",
            " for me",
            " tack",
            " snälla",
            " åt mig",
            " nu",
            " now",
            " är du snäll",
        ] {
            if let Some(kept) = rest.strip_suffix(tail) {
                rest = kept.trim_end_matches([' ', ',', '.']);
            }
        }
        if rest == before {
            break;
        }
    }
    rest.to_owned()
}

fn step(text: &str, apps: &[DesktopApp]) -> Option<Step> {
    let text = text.trim_matches([' ', '.', ',']);
    for lead in ["dictate ", "dictate: ", "diktera ", "diktera: "] {
        if let Some(rest) = text.strip_prefix(lead)
            && !rest.trim().is_empty()
        {
            return Some(Step::Dictate(rest.trim().to_owned()));
        }
    }
    // A pause within a short command is written as a comma.
    let flat = text.replace([',', '.'], "");
    let fixed = match flat.as_str() {
        "stop"
        | "stop it"
        | "stop that"
        | "stop talking"
        | "be quiet"
        | "quiet"
        | "shut up"
        | "cancel"
        | "cancel that"
        | "never mind"
        | "nevermind"
        | "stopp"
        | "stoppa"
        | "sluta"
        | "sluta prata"
        | "tyst"
        | "var tyst"
        | "avbryt"
        | "strunta i det"
        | "glöm det"
        | "wait"
        | "wait a second"
        | "wait a moment"
        | "wait a minute"
        | "hold on"
        | "hold on a second"
        | "hold on a moment"
        | "hang on"
        | "scratch that"
        | "scratch this"
        | "forget that"
        | "forget it"
        | "stop the task"
        | "cancel the task"
        | "stop what you're doing"
        | "stop what you are doing"
        | "don't continue"
        | "do not continue"
        | "vänta"
        | "vänta lite"
        | "vänta ett tag"
        | "håll kvar"
        | "strunta i uppgiften"
        | "avbryt uppgiften" => Step::Control(VoiceControl::Stop),
        "sleep" | "go to sleep" | "stop listening" | "pause listening" | "sov" | "sluta lyssna"
        | "pausa lyssningen" | "gå och lägg dig" => Step::Control(VoiceControl::Sleep),
        "exit voice mode"
        | "close voice mode"
        | "leave voice mode"
        | "goodbye"
        | "good bye"
        | "avsluta röstläget"
        | "stäng röstläget"
        | "avsluta röstläge"
        | "hej då"
        | "hejdå" => Step::Control(VoiceControl::Exit),
        "repeat" | "repeat that" | "say that again" | "say it again" | "what did you say"
        | "upprepa" | "upprepa det" | "säg det igen" | "vad sa du" | "en gång till" => {
            Step::Control(VoiceControl::Repeat)
        }
        "volume up"
        | "turn up the volume"
        | "turn the volume up"
        | "turn it up"
        | "louder"
        | "raise the volume"
        | "increase the volume"
        | "höj volymen"
        | "höj ljudet"
        | "högre"
        | "öka volymen"
        | "höj" => Step::Volume(Volume::Up),
        "volume down"
        | "turn down the volume"
        | "turn the volume down"
        | "turn it down"
        | "quieter"
        | "lower the volume"
        | "decrease the volume"
        | "sänk volymen"
        | "sänk ljudet"
        | "lägre"
        | "minska volymen"
        | "sänk" => Step::Volume(Volume::Down),
        "mute" | "mute the sound" | "mute the volume" | "turn off the sound"
        | "stäng av ljudet" | "ljudet av" | "tysta ljudet" => Step::Volume(Volume::Mute),
        "unmute" | "unmute the sound" | "turn on the sound" | "sätt på ljudet"
        | "slå på ljudet" | "ljudet på" => Step::Volume(Volume::Unmute),
        "play" | "resume" | "play music" | "play the music" | "resume music"
        | "resume the music" | "play the video" | "resume the video" | "continue the video"
        | "spela" | "spela musik" | "spela musiken" | "fortsätt spela" | "fortsätt musiken"
        | "spela videon" => Step::Media(Media::Play),
        "pause" | "pause it" | "pause music" | "pause the music" | "pause the video"
        | "pause video" | "stop the music" | "stop the video" | "pausa" | "pausa musiken"
        | "pausa videon" | "stoppa musiken" | "stoppa videon" => Step::Media(Media::Pause),
        "next" | "next song" | "next track" | "skip" | "skip this song" | "skip song"
        | "nästa låt" | "nästa spår" | "hoppa över låten" | "nästa" => {
            Step::Media(Media::Next)
        }
        "previous song" | "previous track" | "last song" | "förra låten" | "föregående låt" => {
            Step::Media(Media::Previous)
        }
        "brightness up"
        | "turn up the brightness"
        | "brighter"
        | "increase the brightness"
        | "höj ljusstyrkan"
        | "öka ljusstyrkan"
        | "ljusare" => Step::Brightness { up: true },
        "brightness down"
        | "turn down the brightness"
        | "dimmer"
        | "lower the brightness"
        | "decrease the brightness"
        | "sänk ljusstyrkan"
        | "minska ljusstyrkan"
        | "mörkare" => Step::Brightness { up: false },
        "next workspace" | "nästa arbetsyta" | "nästa skrivbord" => {
            Step::Workspace(Workspace::Next)
        }
        "previous workspace"
        | "last workspace"
        | "förra arbetsytan"
        | "föregående arbetsyta"
        | "förra skrivbordet" => Step::Workspace(Workspace::Previous),
        "next tab" | "nästa flik" => Step::BrowserTab(TabAction::Next),
        "previous tab" | "last tab" | "föregående flik" | "förra fliken" => {
            Step::BrowserTab(TabAction::Previous)
        }
        "new tab" | "open a new tab" | "ny flik" | "öppna ny flik" => {
            Step::BrowserTab(TabAction::New)
        }
        "close tab" | "close this tab" | "stäng fliken" | "stäng den här fliken" => {
            Step::BrowserTab(TabAction::Close)
        }
        "reopen tab" | "reopen closed tab" | "öppna stängd flik" => {
            Step::BrowserTab(TabAction::Reopen)
        }
        "go back" | "back" | "gå tillbaka" | "tillbaka" => Step::BrowserTab(TabAction::Back),
        "go forward" | "forward" | "gå framåt" | "framåt" => {
            Step::BrowserTab(TabAction::Forward)
        }
        "refresh" | "refresh page" | "refresh the page" | "reload" | "reload page" | "ladda om"
        | "uppdatera sidan" => Step::BrowserTab(TabAction::Refresh),
        "scroll down" | "scrolla ner" | "skrolla ner" | "rulla ner" => {
            Step::Scroll(ScrollAction::Down)
        }
        "scroll up" | "scrolla upp" | "skrolla upp" | "rulla upp" => Step::Scroll(ScrollAction::Up),
        "scroll to top"
        | "scroll to the top"
        | "go to top"
        | "längst upp"
        | "scrolla längst upp" => Step::Scroll(ScrollAction::Top),
        "scroll to bottom"
        | "scroll to the bottom"
        | "go to bottom"
        | "längst ner"
        | "scrolla längst ner" => Step::Scroll(ScrollAction::Bottom),
        "undo" | "undo that" | "ångra" | "ångra det" => Step::Edit(EditAction::Undo),
        "redo" | "redo that" | "gör om" => Step::Edit(EditAction::Redo),
        "copy" | "copy that" | "kopiera" | "kopiera det" => Step::Edit(EditAction::Copy),
        "paste" | "paste it" | "klistra in" => Step::Edit(EditAction::Paste),
        "select all" | "markera allt" => Step::Edit(EditAction::SelectAll),
        "skip ahead" | "fast forward" | "spola fram" | "spola framåt" => {
            Step::Seek { forward: true }
        }
        "rewind" | "skip back" | "spola tillbaka" => Step::Seek { forward: false },
        "switch to headphones"
        | "use headphones"
        | "headphones"
        | "byt till hörlurar"
        | "använd hörlurar" => Step::AudioOutput { headphones: true },
        "switch to speakers"
        | "use speakers"
        | "speakers"
        | "byt till högtalare"
        | "använd högtalare" => Step::AudioOutput { headphones: false },
        "mute mic" | "mute microphone" | "mute my mic" | "stäng av micken" | "tysta mikrofonen" => {
            Step::MicMute(true)
        }
        "unmute mic"
        | "unmute microphone"
        | "unmute my mic"
        | "slå på micken"
        | "sätt på mikrofonen" => Step::MicMute(false),
        "close window"
        | "close the window"
        | "close this window"
        | "stäng fönstret"
        | "stäng det här fönstret" => Step::CloseWindow,
        "full screen" | "fullscreen" | "go full screen" | "toggle full screen"
        | "exit full screen" | "helskärm" | "fullskärm" | "avsluta helskärm" => Step::Fullscreen,
        "take a screenshot" | "screenshot" | "take a screen shot" | "ta en skärmdump"
        | "skärmdump" | "ta en skärmbild" => Step::Screenshot,
        "help"
        | "help me"
        | "what can i say"
        | "what can you do"
        | "what can i ask"
        | "list commands"
        | "show commands"
        | "hjälp"
        | "hjälp mig"
        | "vad kan jag säga"
        | "vad kan du göra"
        | "vilka kommandon finns"
        | "visa kommandon" => Step::Help,
        "var i klockan"
        | "va är klockan"
        | "va e klockan"
        | "vad e klockan"
        | "vad ar klockan"
        | "vilken tid är det"
        | "vad är det för tid"
        | "vad är klockan nu" => Step::Time,
        "what time is it"
        | "what's the time"
        | "whats the time"
        | "what is the time"
        | "tell me the time"
        | "vad är klockan"
        | "hur mycket är klockan"
        | "vad är tiden" => Step::Time,
        "what day is it"
        | "what's the date"
        | "what is the date"
        | "what's today's date"
        | "what is today's date"
        | "what date is it"
        | "vilken dag är det"
        | "vad är det för dag"
        | "vilket datum är det"
        | "vad är det för datum"
        | "vilken dag är det idag"
        | "vad är det för dag idag" => Step::Date,
        _ => return spoken_value(text).or_else(|| open(text, apps)),
    };
    Some(fixed)
}

fn spoken_value(text: &str) -> Option<Step> {
    for lead in [
        "set the volume to ",
        "set volume to ",
        "volume to ",
        "volume ",
        "sätt volymen på ",
        "sätt volymen till ",
        "volymen på ",
        "volym ",
    ] {
        if let Some(value) = text.strip_prefix(lead) {
            let value = value
                .trim_end_matches(['%', ' '])
                .trim_end_matches(" percent")
                .trim_end_matches(" procent");
            return number(value)
                .filter(|value| *value <= 100)
                .map(|value| Step::Volume(Volume::To(value)));
        }
    }
    for lead in [
        "go to workspace ",
        "switch to workspace ",
        "workspace ",
        "gå till arbetsyta ",
        "byt till arbetsyta ",
        "arbetsyta ",
        "gå till skrivbord ",
        "skrivbord ",
        "go to desktop ",
        "switch to desktop ",
    ] {
        if let Some(value) = text.strip_prefix(lead) {
            return number(value)
                .filter(|value| (1..=20).contains(value))
                .map(|value| Step::Workspace(Workspace::Number(value)));
        }
    }
    None
}

fn number(text: &str) -> Option<u8> {
    let words = [
        ("one", "ett"),
        ("two", "två"),
        ("three", "tre"),
        ("four", "fyra"),
        ("five", "fem"),
        ("six", "sex"),
        ("seven", "sju"),
        ("eight", "åtta"),
        ("nine", "nio"),
        ("ten", "tio"),
    ];
    let text = text.trim();
    text.parse().ok().or_else(|| {
        words
            .iter()
            .position(|(english, swedish)| *english == text || *swedish == text)
            .and_then(|at| u8::try_from(at + 1).ok())
    })
}

fn open(text: &str, apps: &[DesktopApp]) -> Option<Step> {
    for lead in [
        "google for ",
        "google ",
        "googla efter ",
        "googla ",
        "search the web for ",
        "search google for ",
        "search online for ",
        "sök på nätet efter ",
        "sök på google efter ",
        "sök på webben efter ",
    ] {
        if let Some(query) = text.strip_prefix(lead) {
            return search("https://www.google.com/search?q=", query);
        }
    }
    for lead in [
        "search youtube for ",
        "sök på youtube efter ",
        "sök youtube efter ",
    ] {
        if let Some(query) = text.strip_prefix(lead) {
            return search("https://www.youtube.com/results?search_query=", query);
        }
    }
    for lead in [
        "switch to ",
        "switch back to ",
        "go back to ",
        "byt till ",
        "växla till ",
        "gå tillbaka till ",
    ] {
        if let Some(name) = text.strip_prefix(lead) {
            return match resolve(name, apps)? {
                Target::App(app) => Some(Step::Switch(app)),
                other => Some(Step::Open(other)),
            };
        }
    }
    for lead in [
        "open up ",
        "open ",
        "opening ",
        "launch ",
        "start up ",
        "start ",
        "go to ",
        "navigate to ",
        "take me to ",
        "pull up ",
        "bring up ",
        "visit ",
        "show me ",
        "öppna upp ",
        "öppna ",
        "starta upp ",
        "starta ",
        "gå till ",
        "gå in på ",
        "ta mig till ",
        "ta fram ",
        "visa ",
        "kör igång ",
    ] {
        if let Some(name) = text.strip_prefix(lead) {
            return resolve(name, apps).map(Step::Open);
        }
    }
    None
}

fn search(base: &str, query: &str) -> Option<Step> {
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    Some(Step::Open(Target::Url {
        url: format!("{base}{encoded}"),
        label: query.to_owned(),
    }))
}

const SITES: &[(&str, &str, &str)] = &[
    ("youtube", "YouTube", "https://www.youtube.com/"),
    ("gmail", "Gmail", "https://mail.google.com/"),
    ("google", "Google", "https://www.google.com/"),
    (
        "googlecalendar",
        "Google Calendar",
        "https://calendar.google.com/",
    ),
    (
        "googlekalender",
        "Google Kalender",
        "https://calendar.google.com/",
    ),
    ("googledrive", "Google Drive", "https://drive.google.com/"),
    ("googledocs", "Google Docs", "https://docs.google.com/"),
    ("googlemaps", "Google Maps", "https://www.google.com/maps"),
    ("maps", "Google Maps", "https://www.google.com/maps"),
    ("github", "GitHub", "https://github.com/"),
    ("reddit", "Reddit", "https://www.reddit.com/"),
    ("wikipedia", "Wikipedia", "https://www.wikipedia.org/"),
    ("netflix", "Netflix", "https://www.netflix.com/"),
    ("twitch", "Twitch", "https://www.twitch.tv/"),
    ("facebook", "Facebook", "https://www.facebook.com/"),
    ("instagram", "Instagram", "https://www.instagram.com/"),
    ("linkedin", "LinkedIn", "https://www.linkedin.com/"),
    ("twitter", "X", "https://x.com/"),
    ("tiktok", "TikTok", "https://www.tiktok.com/"),
    ("spotify", "Spotify", "https://open.spotify.com/"),
    ("discord", "Discord", "https://discord.com/app"),
    ("chatgpt", "ChatGPT", "https://chatgpt.com/"),
    ("claude", "Claude", "https://claude.ai/"),
    ("huggingface", "Hugging Face", "https://huggingface.co/"),
    ("hackernews", "Hacker News", "https://news.ycombinator.com/"),
    ("amazon", "Amazon", "https://www.amazon.com/"),
    ("outlook", "Outlook", "https://outlook.live.com/mail/"),
    ("svtplay", "SVT Play", "https://www.svtplay.se/"),
    ("svt", "SVT", "https://www.svt.se/"),
    ("tv4play", "TV4 Play", "https://www.tv4play.se/"),
    ("aftonbladet", "Aftonbladet", "https://www.aftonbladet.se/"),
    ("expressen", "Expressen", "https://www.expressen.se/"),
    ("dn", "DN", "https://www.dn.se/"),
    ("blocket", "Blocket", "https://www.blocket.se/"),
    ("flashback", "Flashback", "https://www.flashback.org/"),
];

/// Words for a kind of app, and its category in the desktop entries.
const KINDS: &[(&str, &str)] = &[
    ("browser", "WebBrowser"),
    ("webbrowser", "WebBrowser"),
    ("internet", "WebBrowser"),
    ("webbläsare", "WebBrowser"),
    ("webbläsaren", "WebBrowser"),
    ("terminal", "TerminalEmulator"),
    ("terminalen", "TerminalEmulator"),
    ("files", "FileManager"),
    ("filemanager", "FileManager"),
    ("filhanteraren", "FileManager"),
    ("filer", "FileManager"),
    ("filhanterare", "FileManager"),
    ("calculator", "Calculator"),
    ("kalkylatorn", "Calculator"),
    ("miniräknaren", "Calculator"),
    ("miniräknare", "Calculator"),
    ("kalkylator", "Calculator"),
    ("texteditor", "TextEditor"),
    ("textredigeraren", "TextEditor"),
    ("textredigerare", "TextEditor"),
    ("mail", "Email"),
    ("email", "Email"),
    ("mejlen", "Email"),
    ("mejl", "Email"),
    ("mailen", "Email"),
    ("eposten", "Email"),
    ("calendar", "Calendar"),
    ("kalendern", "Calendar"),
    ("kalender", "Calendar"),
];

const FOLDERS: &[(&str, &str, &str)] = &[
    ("downloads", "DOWNLOAD", "Downloads"),
    ("downloadsfolder", "DOWNLOAD", "Downloads"),
    ("hämtningar", "DOWNLOAD", "Hämtningar"),
    ("hämtadefiler", "DOWNLOAD", "Hämtade filer"),
    ("nedladdningar", "DOWNLOAD", "Nedladdningar"),
    ("documents", "DOCUMENTS", "Documents"),
    ("documentsfolder", "DOCUMENTS", "Documents"),
    ("dokument", "DOCUMENTS", "Dokument"),
    ("pictures", "PICTURES", "Pictures"),
    ("picturesfolder", "PICTURES", "Pictures"),
    ("bilder", "PICTURES", "Bilder"),
    ("videos", "VIDEOS", "Videos"),
    ("videor", "VIDEOS", "Videor"),
    ("homefolder", "HOME", "Home"),
    ("hemmappen", "HOME", "Hemmappen"),
];

/// Endings that name a file in a project, not a site.
const FILE_ENDINGS: &[&str] = &[
    "md", "rs", "py", "sh", "js", "ts", "jsx", "tsx", "json", "toml", "yaml", "yml", "html", "css",
    "txt", "pdf", "png", "jpg", "jpeg", "svg", "sql", "java", "go", "cs", "cpp", "zip", "lock",
    "env", "log", "xml", "docx", "xlsx", "pptx", "csv", "mp", "mov", "exe",
];

fn key(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|character| character.is_alphanumeric())
        .collect()
}

fn resolve(name: &str, apps: &[DesktopApp]) -> Option<Target> {
    let mut name = name.trim_matches([' ', '.', ',']);
    for article in [
        "the ", "my ", "a ", "an ", "min ", "mitt ", "mina ", "en ", "ett ",
    ] {
        name = name.strip_prefix(article).unwrap_or(name);
    }
    for noun in [
        " application",
        " app",
        " website",
        " web site",
        " site",
        " program",
        "-appen",
        " appen",
        " programmet",
        " hemsida",
        " webbplats",
        " sidan",
    ] {
        name = name.strip_suffix(noun).unwrap_or(name);
    }
    let name = name.trim();
    if name.is_empty() || name.split_whitespace().count() > 4 {
        return None;
    }
    if let Some(target) = address(name) {
        return Some(target);
    }
    let wanted = key(name);
    if wanted.is_empty() {
        return None;
    }
    if let Some(app) = apps.iter().find(|app| app.names.contains(&wanted)) {
        return Some(Target::App(app.clone()));
    }
    if let Some((_, _, category)) = KINDS
        .iter()
        .find(|(word, _)| *word == wanted)
        .map(|(word, category)| (word, (), category))
        && let Some(app) = app_of_kind(category, apps)
    {
        return Some(Target::App(app));
    }
    // A browser that is not installed: the one that is does the same.
    if [
        "firefox",
        "chrome",
        "googlechrome",
        "edge",
        "safari",
        "chromium",
    ]
    .contains(&wanted.as_str())
        && let Some(app) = app_of_kind("WebBrowser", apps)
    {
        return Some(Target::App(app));
    }
    if let Some((_, folder, label)) = FOLDERS.iter().find(|(word, _, _)| *word == wanted) {
        return Some(Target::Folder {
            path: user_folder(folder)?,
            label: (*label).to_owned(),
        });
    }
    if let Some((_, label, url)) = SITES.iter().find(|(word, _, _)| *word == wanted) {
        return Some(Target::Url {
            url: (*url).to_owned(),
            label: (*label).to_owned(),
        });
    }
    if matches!(wanted.as_str(), "calendar" | "kalendern" | "kalender") {
        return Some(Target::Url {
            url: "https://calendar.google.com/".to_owned(),
            label: "Google Calendar".to_owned(),
        });
    }
    // One wrong letter in a longer name is the recognizer's, not the user's.
    if wanted.chars().count() >= 5 {
        let mut near = apps
            .iter()
            .filter(|app| app.names.iter().any(|known| one_apart(known, &wanted)));
        if let (Some(app), None) = (near.next(), near.next()) {
            return Some(Target::App(app.clone()));
        }
        if let Some((_, label, url)) = SITES.iter().find(|(word, _, _)| one_apart(word, &wanted)) {
            return Some(Target::Url {
                url: (*url).to_owned(),
                label: (*label).to_owned(),
            });
        }
    }
    None
}

/// "livescore.com", "sl.se/sok".
fn address(name: &str) -> Option<Target> {
    let compact = name.replace(' ', "");
    let host = compact
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()?;
    let (before, ending) = host.rsplit_once('.')?;
    let is_label = |label: &str| {
        !label.is_empty()
            && !label.starts_with('-')
            && label
                .chars()
                .all(|character| character.is_alphanumeric() || character == '-')
    };
    if !(2..=12).contains(&ending.len())
        || !ending
            .chars()
            .all(|character| character.is_ascii_alphabetic())
        || FILE_ENDINGS.contains(&ending)
        || !before.split('.').all(is_label)
    {
        return None;
    }
    let parsed = url::Url::parse(&format!(
        "https://{}",
        compact
            .trim_start_matches("https://")
            .trim_start_matches("http://")
    ))
    .ok()?;
    Some(Target::Url {
        url: parsed.to_string(),
        label: host.trim_start_matches("www.").to_owned(),
    })
}

/// Whether two words differ by one letter that was added, dropped or replaced.
fn one_apart(left: &str, right: &str) -> bool {
    let (left, right) = (
        left.chars().collect::<Vec<_>>(),
        right.chars().collect::<Vec<_>>(),
    );
    if left == right {
        return true;
    }
    let (short, long) = if left.len() <= right.len() {
        (&left, &right)
    } else {
        (&right, &left)
    };
    if long.len() - short.len() > 1 {
        return false;
    }
    let same = short
        .iter()
        .zip(long)
        .take_while(|(left, right)| left == right)
        .count();
    let skip = usize::from(short.len() == long.len());
    short[(same + skip).min(short.len())..] == long[same + 1..]
}

fn app_of_kind(category: &str, apps: &[DesktopApp]) -> Option<DesktopApp> {
    let of_kind = apps
        .iter()
        .filter(|app| app.categories.iter().any(|known| known == category))
        .collect::<Vec<_>>();
    let preferred = match category {
        "WebBrowser" => default_handler("x-scheme-handler/https"),
        "Email" => default_handler("x-scheme-handler/mailto"),
        "FileManager" => default_handler("inode/directory"),
        "TextEditor" => default_handler("text/plain"),
        "TerminalEmulator" => std::env::var("TERMINAL").ok(),
        _ => None,
    };
    // A default that is not of the kind at all is a stray association.
    if let Some(preferred) = preferred
        && let Some(app) = of_kind
            .iter()
            .find(|app| app.id == preferred || app.exec == preferred)
    {
        return Some((*app).clone());
    }
    let running = open_window_classes();
    of_kind
        .iter()
        .find(|app| running.contains(&app.window_class))
        .or_else(|| of_kind.first())
        .map(|app| (*app).clone())
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let output = engine_env::command(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn default_handler(kind: &str) -> Option<String> {
    output("xdg-mime", &["query", "default", kind]).filter(|id| !id.is_empty())
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn user_folder(name: &str) -> Option<PathBuf> {
    if name == "HOME" {
        return home();
    }
    if let Some(path) = output("xdg-user-dir", &[name]).map(PathBuf::from)
        && path.is_dir()
        && Some(&path) != home().as_ref()
    {
        return Some(path);
    }
    let folder = match name {
        "DOWNLOAD" => "Downloads",
        "DOCUMENTS" => "Documents",
        "PICTURES" => "Pictures",
        _ => "Videos",
    };
    home()
        .map(|home| home.join(folder))
        .filter(|path| path.is_dir())
}

// ---------------------------------------------------------------------------
// Installed apps
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn installed_apps() -> Vec<DesktopApp> {
    let mut folders = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
        PathBuf::from("/System/Applications/Utilities"),
    ];
    folders.extend(home().map(|home| home.join("Applications")));
    let mut apps = Vec::new();
    for folder in folders {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ending| ending == "app")
                && let Some(name) = path.file_stem().and_then(|name| name.to_str())
            {
                let category = match name {
                    "Safari" => "WebBrowser",
                    "Terminal" => "TerminalEmulator",
                    "Finder" => "FileManager",
                    "Calculator" => "Calculator",
                    "TextEdit" => "TextEditor",
                    "Mail" => "Email",
                    "Calendar" => "Calendar",
                    _ => "",
                };
                apps.push(DesktopApp {
                    id: path.to_string_lossy().into_owned(),
                    name: name.to_owned(),
                    names: vec![key(name)],
                    categories: vec![category.to_owned()],
                    window_class: key(name),
                    exec: String::new(),
                });
            }
        }
    }
    apps
}

#[cfg(target_os = "windows")]
fn installed_apps() -> Vec<DesktopApp> {
    let mut apps = Vec::new();
    for (name, exec, cat) in [
        ("Notepad", "notepad.exe", "TextEditor"),
        ("Calculator", "calc.exe", "Calculator"),
        ("Explorer", "explorer.exe", "FileManager"),
        ("Terminal", "wt.exe", "TerminalEmulator"),
        ("PowerShell", "powershell.exe", "TerminalEmulator"),
        ("Paint", "mspaint.exe", "Graphics"),
        ("Edge", "msedge.exe", "WebBrowser"),
    ] {
        apps.push(DesktopApp {
            id: exec.to_owned(),
            name: name.to_owned(),
            names: vec![key(name)],
            categories: vec![cat.to_owned()],
            window_class: key(name),
            exec: exec.to_owned(),
        });
    }
    apps
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn installed_apps() -> Vec<DesktopApp> {
    let mut roots = Vec::new();
    match std::env::var_os("XDG_DATA_HOME") {
        Some(data) => roots.push(PathBuf::from(data)),
        None => roots.extend(home().map(|home| home.join(".local/share"))),
    }
    roots.extend(home().map(|home| home.join(".local/share/flatpak/exports/share")));
    roots.push(PathBuf::from("/var/lib/flatpak/exports/share"));
    let shared = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    roots.extend(shared.split(':').map(PathBuf::from));
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for root in roots {
        read_entries(&root.join("applications"), &mut seen, &mut apps);
    }
    apps
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn read_entries(folder: &Path, seen: &mut HashSet<String>, apps: &mut Vec<DesktopApp>) {
    let mut paths = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    paths.sort();
    for path in paths {
        let Some(id) = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| name.ends_with(".desktop"))
        else {
            continue;
        };
        // The first folder that has an entry wins, also when it hides it.
        if !seen.insert(id.to_owned()) {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Some(app) = parse_entry(id, &text)
        {
            apps.push(app);
        }
    }
}

#[cfg(any(test, not(any(target_os = "macos", target_os = "windows"))))]
fn parse_entry(id: &str, text: &str) -> Option<DesktopApp> {
    let mut name = None;
    let mut names = Vec::new();
    let mut categories = Vec::new();
    let mut window_class = None;
    let mut exec = None;
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            if inside {
                break;
            }
            inside = line == "[Desktop Entry]";
            continue;
        }
        let Some((field, value)) = line.split_once('=').filter(|_| inside) else {
            continue;
        };
        let value = value.trim();
        match field.trim() {
            "Type" if value != "Application" => return None,
            "NoDisplay" | "Hidden" if value == "true" => return None,
            "Name" => {
                name = Some(value.to_owned());
                names.push(key(value));
            }
            "Name[sv]" | "Name[en]" | "Name[en_US]" | "Name[en_GB]" => names.push(key(value)),
            "Categories" => {
                categories = value
                    .split(';')
                    .filter(|category| !category.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            "StartupWMClass" => window_class = Some(value.to_lowercase()),
            "Exec" => {
                exec = value
                    .split_whitespace()
                    .next()
                    .map(|program| program.trim_matches('"'))
                    .and_then(|program| program.rsplit('/').next())
                    .map(str::to_owned);
            }
            _ => {}
        }
    }
    let name = name.filter(|name| !name.is_empty())?;
    let exec = exec?;
    let stem = id.trim_end_matches(".desktop");
    names.push(key(stem.rsplit('.').next().unwrap_or(stem)));
    if exec.len() > 2
        && !matches!(
            exec.as_str(),
            "env" | "bash" | "flatpak" | "python3" | "steam"
        )
    {
        names.push(key(&exec));
    }
    names.retain(|name| !name.is_empty());
    names.sort();
    names.dedup();
    Some(DesktopApp {
        id: id.to_owned(),
        name,
        names,
        categories,
        window_class: window_class.unwrap_or_else(|| stem.to_lowercase()),
        exec,
    })
}

// ---------------------------------------------------------------------------
// Doing it
// ---------------------------------------------------------------------------

/// Start a program that outlives this one. Its exit is waited for on a thread of
/// its own, so that short-lived launchers do not stay behind as zombies.
pub(crate) fn spawn_detached(program: &Path, args: &[String], cwd: &Path) -> Result<u32, String> {
    let mut command = engine_env::command(program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let id = child.id();
    let _ = std::thread::Builder::new()
        .name("elucid-launched".to_owned())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(id)
}

fn spawn(program: &str, args: &[&str]) -> Result<(), String> {
    let args = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    let cwd = home().unwrap_or_else(|| PathBuf::from("/"));
    spawn_detached(Path::new(program), &args, &cwd).map(|_| ())
}

/// A desktop notification, where the desktop has them.
pub(crate) fn notify(title: &str, body: &str) {
    if !on_hyprland() || cfg!(target_os = "macos") {
        // Still works on desktops with notify-send, and macOS has its own below.
    }
    if cfg!(target_os = "windows") {
        let _ = engine_env::command("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!(
                    "Add-Type -AssemblyName System.Windows.Forms; $n=New-Object System.Windows.Forms.NotifyIcon; $n.Icon=[System.Drawing.SystemIcons]::Information; $n.Visible=$true; $n.ShowBalloonTip(4000,'{}','{}','Info'); Start-Sleep -Seconds 4; $n.Dispose()",
                    title.replace('\'', "''"),
                    body.replace('\'', "''"),
                ),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        return;
    }
    if cfg!(target_os = "macos") {
        let escape = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            escape(body),
            escape(title)
        );
        let _ = engine_env::command("osascript")
            .args(["-e", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        return;
    }
    if let Some(program) = on_path("notify-send") {
        let _ = engine_env::command(program)
            .args(["-a", "Elucid", "--", title, body])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

fn on_hyprland() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

fn hyprland(script: &str) -> Option<String> {
    output("hyprctl", &["repl", script])
}

fn open_window_classes() -> HashSet<String> {
    if !on_hyprland() {
        return HashSet::new();
    }
    hyprland(
        "local r = {} for _, w in ipairs(hl.get_windows()) do r[#r + 1] = string.lower(w.class or '') end return table.concat(r, '\\n')",
    )
    .unwrap_or_default()
    .lines()
    .map(str::to_owned)
    .collect()
}

/// Bring a window of the app to the front. False when it has none, or when the
/// desktop does not let another program do that.
pub(crate) fn focus(app: &DesktopApp) -> bool {
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        // `open -a` already goes to the running app.
        false
    }
    #[cfg(not(target_os = "macos"))]
    {
        let safe = |text: &str| {
            !text.is_empty()
                && text
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || "-_.".contains(character))
        };
        if !on_hyprland() {
            return false;
        }
        let stem = app.id.trim_end_matches(".desktop").to_lowercase();
        let wanted = [app.window_class.as_str(), stem.as_str(), app.exec.as_str()]
            .into_iter()
            .filter(|class| safe(class))
            .map(|class| format!("['{}'] = true", class.to_lowercase()))
            .collect::<Vec<_>>()
            .join(", ");
        // The most recently used window of the app, never this one.
        hyprland(&format!(
            "local want = {{ {wanted} }}\n\
             local best = nil\n\
             for _, w in ipairs(hl.get_windows()) do\n\
               if w.pid ~= {pid} and want[string.lower(w.class or '')] then\n\
                 if not best or (w.focus_history_id or 0) < (best.focus_history_id or 0) then best = w end\n\
               end\n\
             end\n\
             if not best then return 'NONE' end\n\
             hl.dispatch(hl.dsp.focus({{ window = best }}))\n\
             return 'OK'",
            pid = std::process::id(),
        ))
        .is_some_and(|answer| answer.contains("OK"))
    }
}

fn launch(app: &DesktopApp) -> Result<(), String> {
    if cfg!(target_os = "windows") {
        return spawn("cmd", &["/C", "start", "", &app.exec]);
    }
    if cfg!(target_os = "macos") {
        return spawn("open", &["-a", &app.id]);
    }
    let id = app.id.trim_end_matches(".desktop");
    spawn("gtk-launch", &[id]).or_else(|_| spawn(&app.exec, &[]))
}

/// Open an address with the user's browser. The launcher that took it.
pub(crate) fn open_url(url: &str, cwd: &Path) -> Option<(PathBuf, u32)> {
    let launchers: &[(&str, &[&str])] = if cfg!(target_os = "windows") {
        &[("cmd", &["/C", "start", ""])]
    } else if cfg!(target_os = "macos") {
        &[("open", &[])]
    } else {
        &[
            ("xdg-open", &[]),
            ("gio", &["open"]),
            ("librewolf", &[]),
            ("firefox", &[]),
            ("chromium", &[]),
            ("chromium-browser", &[]),
            ("google-chrome", &[]),
            ("brave-browser", &[]),
        ]
    };
    launchers.iter().find_map(|(name, before)| {
        let program = on_path(name)?;
        let args = before
            .iter()
            .map(|arg| (*arg).to_owned())
            .chain([url.to_owned()])
            .collect::<Vec<_>>();
        spawn_detached(&program, &args, cwd)
            .ok()
            .map(|pid| (program, pid))
    })
}

pub(crate) fn on_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for folder in std::env::split_paths(&path_var) {
        let direct = folder.join(name);
        if direct.is_file() {
            return Some(direct);
        }
        #[cfg(target_os = "windows")]
        if !name.to_ascii_lowercase().ends_with(".exe") {
            let exe = folder.join(format!("{name}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

pub(crate) fn run(step: &Step, speech: Speech) -> Result<Done, String> {
    let quiet = |label: String| Done {
        label,
        spoken: String::new(),
    };
    let said = |text: String| Done {
        label: text.clone(),
        spoken: text,
    };
    match step {
        Step::Open(target) => {
            let label = target.label();
            match target {
                Target::Url { url, .. } => {
                    let cwd = home().unwrap_or_else(|| PathBuf::from("/"));
                    open_url(url, &cwd).ok_or("no browser could be started")?;
                }
                Target::App(app) => {
                    if !focus(app) {
                        launch(app)?;
                    }
                }
                Target::Folder { path, .. } => {
                    let path = path.to_string_lossy();
                    if cfg!(target_os = "macos") {
                        spawn("open", &[&path])?;
                    } else {
                        spawn("xdg-open", &[&path]).or_else(|_| spawn("gio", &["open", &path]))?;
                    }
                }
            }
            Ok(said(speech.pick(
                format!("Opening {label}."),
                format!("Öppnar {label}."),
            )))
        }
        Step::Switch(app) => {
            if !focus(app) {
                launch(app)?;
            }
            Ok(quiet(app.name.clone()))
        }
        Step::Volume(volume) => set_volume(*volume).map(|level| {
            quiet(match level {
                Some(level) => speech.pick(format!("Volume {level} %"), format!("Volym {level} %")),
                None => speech.pick("Sound off", "Ljudet av"),
            })
        }),
        Step::Media(media) => media_key(*media).map(|()| {
            quiet(match media {
                Media::Play => speech.pick("Playing", "Spelar"),
                Media::Pause => speech.pick("Paused", "Pausat"),
                Media::Next => speech.pick("Next", "Nästa"),
                Media::Previous => speech.pick("Previous", "Föregående"),
            })
        }),
        Step::Brightness { up } => {
            output("brightnessctl", &["set", if *up { "+10%" } else { "10%-" }])
                .ok_or("the brightness of this screen cannot be changed")?;
            Ok(quiet(if *up {
                speech.pick("Brighter", "Ljusare")
            } else {
                speech.pick("Dimmer", "Mörkare")
            }))
        }
        Step::Workspace(workspace) => {
            let (name, label) = match workspace {
                Workspace::Number(number) => (number.to_string(), number.to_string()),
                Workspace::Next => ("e+1".to_owned(), "+1".to_owned()),
                Workspace::Previous => ("e-1".to_owned(), "-1".to_owned()),
            };
            hyprland_only(&format!(
                "hl.dispatch(hl.dsp.focus({{ workspace = '{name}' }}))\nreturn 'OK'"
            ))?;
            Ok(quiet(speech.pick(
                format!("Workspace {label}"),
                format!("Arbetsyta {label}"),
            )))
        }
        Step::CloseWindow => {
            if cfg!(target_os = "windows") {
                crate::computer::send_key_combo("alt+f4")?;
            } else if cfg!(target_os = "macos") {
                output(
                    "osascript",
                    &["-e", "tell application \"System Events\" to keystroke \"w\" using command down"],
                )
                .ok_or("the window could not be closed")?;
            } else {
                other_window("hl.dispatch(hl.dsp.window.close({ window = target }))")?;
            }
            Ok(quiet(speech.pick("Window closed", "Fönstret stängt")))
        }
        Step::Fullscreen => {
            other_window("hl.dispatch(hl.dsp.window.fullscreen({ window = target }))")?;
            Ok(quiet(speech.pick("Full screen", "Helskärm")))
        }
        Step::Screenshot => {
            let folder = user_folder("PICTURES")
                .or_else(home)
                .ok_or("there is no folder for the screenshot")?;
            let stamp = output("date", &["+%Y-%m-%d-%H%M%S"]).unwrap_or_default();
            let path = folder.join(format!("elucid-{stamp}.png"));
            let path = path.to_string_lossy();
            if cfg!(target_os = "macos") {
                output("screencapture", &["-x", &path])
            } else {
                output("grim", &[&path])
            }
            .ok_or("the screen could not be captured")?;
            Ok(said(speech.pick(
                "Screenshot saved in Pictures.",
                "Skärmdumpen är sparad bland dina bilder.",
            )))
        }
        Step::BrowserTab(tab) => {
            let (combo, en, sv) = match tab {
                TabAction::Next => ("ctrl+tab", "Next tab", "Nästa flik"),
                TabAction::Previous => ("ctrl+shift+tab", "Previous tab", "Föregående flik"),
                TabAction::New => (if cfg!(target_os = "macos") { "super+t" } else { "ctrl+t" }, "New tab", "Ny flik"),
                TabAction::Close => (if cfg!(target_os = "macos") { "super+w" } else { "ctrl+w" }, "Tab closed", "Flik stängd"),
                TabAction::Reopen => (if cfg!(target_os = "macos") { "super+shift+t" } else { "ctrl+shift+t" }, "Tab reopened", "Flik återöppnad"),
                TabAction::Back => (if cfg!(target_os = "macos") { "super+left" } else { "alt+left" }, "Back", "Tillbaka"),
                TabAction::Forward => (if cfg!(target_os = "macos") { "super+right" } else { "alt+right" }, "Forward", "Framåt"),
                TabAction::Refresh => (if cfg!(target_os = "macos") { "super+r" } else { "ctrl+r" }, "Refreshed", "Omladdad"),
            };
            crate::computer::send_key_combo(combo)?;
            Ok(quiet(speech.pick(en, sv)))
        }
        Step::Scroll(dir) => match dir {
            ScrollAction::Down => {
                crate::computer::input_action(&serde_json::json!({ "action": "scroll", "delta": -6 }))?;
                Ok(quiet(speech.pick("Scrolled down", "Scrollade ner")))
            }
            ScrollAction::Up => {
                crate::computer::input_action(&serde_json::json!({ "action": "scroll", "delta": 6 }))?;
                Ok(quiet(speech.pick("Scrolled up", "Scrollade upp")))
            }
            ScrollAction::Top => {
                crate::computer::send_key_combo("home")?;
                Ok(quiet(speech.pick("Top", "Längst upp")))
            }
            ScrollAction::Bottom => {
                crate::computer::send_key_combo("end")?;
                Ok(quiet(speech.pick("Bottom", "Längst ner")))
            }
        },
        Step::Edit(edit) => {
            let mac = cfg!(target_os = "macos");
            let is_term = crate::computer::active_other_window()
                .is_some_and(|w| crate::computer::is_terminal_class(&w.class));
            let (combo, en, sv) = match edit {
                EditAction::Undo => (if mac { "super+z" } else { "ctrl+z" }, "Undone", "Ångrat"),
                EditAction::Redo => (if mac { "super+shift+z" } else { "ctrl+shift+z" }, "Redone", "Gjort om"),
                EditAction::Copy => (if mac { "super+c" } else if is_term { "ctrl+shift+c" } else { "ctrl+c" }, "Copied", "Kopierat"),
                EditAction::Paste => (if mac { "super+v" } else if is_term { "ctrl+shift+v" } else { "ctrl+v" }, "Pasted", "Inklistrat"),
                EditAction::SelectAll => (if mac { "super+a" } else { "ctrl+a" }, "Selected all", "Allt markerat"),
            };
            crate::computer::send_key_combo(combo)?;
            Ok(quiet(speech.pick(en, sv)))
        }
        Step::Seek { forward } => {
            crate::computer::send_key_combo(if *forward { "right" } else { "left" })?;
            Ok(quiet(if *forward {
                speech.pick("Skipped ahead", "Spolade fram")
            } else {
                speech.pick("Rewound", "Spolade tillbaka")
            }))
        }
        Step::AudioOutput { headphones } => {
            let name = crate::computer::switch_audio_output(*headphones)?;
            Ok(quiet(speech.pick(
                format!("Audio: {name}"),
                format!("Ljud: {name}"),
            )))
        }
        Step::MicMute(muted) => {
            crate::computer::set_mic_mute(*muted)?;
            Ok(quiet(if *muted {
                speech.pick("Mic muted", "Mikrofon tystad")
            } else {
                speech.pick("Mic on", "Mikrofon på")
            }))
        }
        Step::Dictate(text) => {
            crate::computer::type_text(text, false)?;
            Ok(quiet(speech.pick("Dictated", "Dikterat")))
        }
        Step::Time => {
            let time = output("date", &["+%H:%M"]).ok_or("the clock could not be read")?;
            Ok(said(speech.pick(
                format!("It's {time}."),
                format!("Klockan är {time}."),
            )))
        }
        Step::Date => {
            let date = output("date", &["+%u %-d %-m"]).ok_or("the date could not be read")?;
            Ok(said(
                spoken_date(&date, speech).ok_or("the date could not be read")?,
            ))
        }
        Step::Help => Ok(said(match speech {
            Speech::Swedish => "Säg till exempel: öppna Firefox, sätt volymen på 40, nästa låt, vad är klockan, vad står på skärmen, eller ställ en fråga. Säg stopp för att avbryta och sov för att sluta lyssna.".to_owned(),
            Speech::English => "Say for example: open Firefox, set the volume to 40, next song, what time is it, what is on my screen, or ask me anything. Say stop to interrupt and sleep to stop listening.".to_owned(),
        })),
        Step::Control(_) => Ok(quiet(String::new())),
    }
}

fn spoken_date(numbers: &str, speech: Speech) -> Option<String> {
    let mut parts = numbers
        .split_whitespace()
        .map(|part| part.parse::<usize>().ok());
    let (weekday, day, month) = (parts.next()??, parts.next()??, parts.next()??);
    let (days, months): ([&str; 7], [&str; 12]) = match speech {
        Speech::English => (
            [
                "Monday",
                "Tuesday",
                "Wednesday",
                "Thursday",
                "Friday",
                "Saturday",
                "Sunday",
            ],
            [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December",
            ],
        ),
        Speech::Swedish => (
            [
                "måndag", "tisdag", "onsdag", "torsdag", "fredag", "lördag", "söndag",
            ],
            [
                "januari",
                "februari",
                "mars",
                "april",
                "maj",
                "juni",
                "juli",
                "augusti",
                "september",
                "oktober",
                "november",
                "december",
            ],
        ),
    };
    let weekday = days.get(weekday.checked_sub(1)?)?;
    let month = months.get(month.checked_sub(1)?)?;
    Some(speech.pick(
        format!("It's {weekday}, {month} {day}."),
        format!("Det är {weekday} den {day} {month}."),
    ))
}

fn hyprland_only(script: &str) -> Result<(), String> {
    if !on_hyprland() {
        return Err("this desktop does not let apps move between windows".to_owned());
    }
    match hyprland(script) {
        Some(answer) if answer.contains("OK") => Ok(()),
        _ => Err("the desktop did not do it".to_owned()),
    }
}

/// Act on the window the user was in: Elucid's own bar is never the one meant.
fn other_window(action: &str) -> Result<(), String> {
    hyprland_only(&format!(
        "local target = nil\n\
         for _, w in ipairs(hl.get_windows()) do\n\
           if w.pid ~= {pid} and w.mapped and w.workspace and w.workspace.active ~= false then\n\
             if not target or (w.focus_history_id or 0) < (target.focus_history_id or 0) then target = w end\n\
           end\n\
         end\n\
         if not target then return 'NONE' end\n\
         {action}\n\
         return 'OK'",
        pid = std::process::id(),
    ))
}

/// The new level, or none when the sound is off.
fn set_volume(volume: Volume) -> Result<Option<u32>, String> {
    let failed = || "the volume could not be changed".to_owned();
    if cfg!(target_os = "windows") {
        let vk = match volume {
            Volume::Up => "0xAF",
            Volume::Down => "0xAE",
            Volume::Mute | Volume::Unmute => "0xAD",
            Volume::To(_) => "0xAF",
        };
        let ps = format!(
            "Add-Type 'using System; using System.Runtime.InteropServices; public class K {{ [DllImport(\"user32.dll\")] public static extern void keybd_event(byte v, byte s, uint f, UIntPtr e); }}'; [K]::keybd_event({vk},0,0,[UIntPtr]::Zero); [K]::keybd_event({vk},0,2,[UIntPtr]::Zero)"
        );
        output(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", &ps],
        )
        .ok_or_else(failed)?;
        return Ok(if volume == Volume::Mute {
            None
        } else {
            Some(50)
        });
    }
    if cfg!(target_os = "macos") {
        let script = match volume {
            Volume::Up => {
                "set volume output volume ((output volume of (get volume settings)) + 10)"
                    .to_owned()
            }
            Volume::Down => {
                "set volume output volume ((output volume of (get volume settings)) - 10)"
                    .to_owned()
            }
            Volume::Mute => "set volume output muted true".to_owned(),
            Volume::Unmute => "set volume output muted false".to_owned(),
            Volume::To(level) => format!("set volume output volume {level}"),
        };
        output("osascript", &["-e", &script]).ok_or_else(failed)?;
        if volume == Volume::Mute {
            return Ok(None);
        }
        return output(
            "osascript",
            &["-e", "output volume of (get volume settings)"],
        )
        .and_then(|level| level.parse().ok())
        .map(Some)
        .ok_or_else(failed);
    }
    let sink = "@DEFAULT_AUDIO_SINK@";
    if matches!(volume, Volume::Mute | Volume::Unmute) {
        let state = if volume == Volume::Mute { "1" } else { "0" };
        output("wpctl", &["set-mute", sink, state])
            .or_else(|| output("pactl", &["set-sink-mute", "@DEFAULT_SINK@", state]))
            .ok_or_else(failed)?;
        if volume == Volume::Mute {
            return Ok(None);
        }
    } else {
        let (level, pulse) = match volume {
            Volume::Up => ("10%+".to_owned(), "+10%".to_owned()),
            Volume::Down => ("10%-".to_owned(), "-10%".to_owned()),
            Volume::To(level) => (format!("{level}%"), format!("{level}%")),
            Volume::Mute | Volume::Unmute => unreachable!("handled above"),
        };
        // Never above 100 %, where the sound distorts.
        output("wpctl", &["set-volume", "-l", "1.0", sink, &level])
            .or_else(|| output("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &pulse]))
            .ok_or_else(failed)?;
    }
    Ok(output("wpctl", &["get-volume", sink])
        .and_then(|text| text.split_whitespace().nth(1)?.parse::<f32>().ok())
        .map(|level| (level * 100.0).round() as u32)
        .or_else(|| {
            output("pactl", &["get-sink-volume", "@DEFAULT_SINK@"]).and_then(|text| {
                text.split_whitespace()
                    .find_map(|tok| tok.strip_suffix('%')?.parse::<u32>().ok())
            })
        })
        .or(Some(0)))
}

fn media_key(media: Media) -> Result<(), String> {
    if cfg!(target_os = "windows") {
        let vk = match media {
            Media::Play | Media::Pause => "0xB3",
            Media::Next => "0xB0",
            Media::Previous => "0xB1",
        };
        let ps = format!(
            "Add-Type 'using System; using System.Runtime.InteropServices; public class K {{ [DllImport(\"user32.dll\")] public static extern void keybd_event(byte v, byte s, uint f, UIntPtr e); }}'; [K]::keybd_event({vk},0,0,[UIntPtr]::Zero); [K]::keybd_event({vk},0,2,[UIntPtr]::Zero)"
        );
        output(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", &ps],
        )
        .ok_or_else(|| "the player did not answer".to_owned())?;
        return Ok(());
    }
    if cfg!(target_os = "macos") {
        let cmd = match media {
            Media::Play => "play",
            Media::Pause => "pause",
            Media::Next => "next track",
            Media::Previous => "previous track",
        };
        let script = format!("tell application \"Music\" to {cmd}");
        output("osascript", &["-e", &script])
            .ok_or_else(|| "the player did not answer".to_owned())?;
        return Ok(());
    }
    let nothing = || "nothing is playing".to_owned();
    let names = output("busctl", &["--user", "list", "--no-legend"]).ok_or_else(nothing)?;
    let players = names
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| name.starts_with("org.mpris.MediaPlayer2."))
        .collect::<Vec<_>>();
    let is_playing = |player: &&&str| {
        output(
            "busctl",
            &[
                "--user",
                "get-property",
                player,
                "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player",
                "PlaybackStatus",
            ],
        )
        .is_some_and(|status| status.contains("Playing"))
    };
    let player = players
        .iter()
        .find(is_playing)
        .or_else(|| players.first())
        .ok_or_else(nothing)?;
    let method = match media {
        Media::Play => "Play",
        Media::Pause => "Pause",
        Media::Next => "Next",
        Media::Previous => "Previous",
    };
    output(
        "busctl",
        &[
            "--user",
            "call",
            player,
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
            method,
        ],
    )
    .map(|_| ())
    .ok_or_else(|| "the player did not answer".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str, category: &str) -> DesktopApp {
        parse_entry(
            id,
            &format!(
                "[Desktop Entry]\nType=Application\nName={name}\nCategories={category};\nExec=/usr/bin/{} %U\n",
                id.trim_end_matches(".desktop")
            ),
        )
        .unwrap()
    }

    fn apps() -> Vec<DesktopApp> {
        vec![
            app("firefox.desktop", "Firefox", "WebBrowser"),
            app("kitty.desktop", "kitty", "TerminalEmulator"),
            app("blender.desktop", "Blender", "Graphics"),
        ]
    }

    fn opened(text: &str) -> Option<String> {
        match step(&clean(text), &apps())? {
            Step::Open(Target::Url { url, .. }) => Some(url),
            Step::Open(target) => Some(target.label().to_owned()),
            Step::Switch(app) => Some(format!("switch {}", app.name)),
            _ => None,
        }
    }

    #[test]
    fn apps_sites_and_addresses_open_in_both_languages() {
        assert_eq!(opened("Open Firefox."), Some("Firefox".into()));
        assert_eq!(
            opened("Kan du öppna Firefox åt mig?"),
            Some("Firefox".into())
        );
        assert_eq!(
            opened("Please open the Blender app"),
            Some("Blender".into())
        );
        assert_eq!(opened("Open Blendar"), Some("Blender".into()));
        assert_eq!(opened("byt till kitty"), Some("switch kitty".into()));
        assert_eq!(
            opened("Öppna YouTube, tack."),
            Some("https://www.youtube.com/".into())
        );
        assert_eq!(
            opened("Opening YouTube"),
            Some("https://www.youtube.com/".into())
        );
        assert_eq!(
            opened("OpenLivescore.com"),
            Some("https://livescore.com/".into())
        );
        assert_eq!(
            opened("open live score dot com"),
            Some("https://livescore.com/".into())
        );
        assert_eq!(opened("gå till sl punkt se"), Some("https://sl.se/".into()));
        assert_eq!(
            opened("Google the best pizza in Stockholm"),
            Some("https://www.google.com/search?q=the+best+pizza+in+stockholm".into())
        );
    }

    #[test]
    fn what_the_rules_do_not_know_is_left_to_the_agent() {
        for text in [
            "open readme.md",
            "Open source is great",
            "open the file where the button is defined",
            "delete all my files",
            "What is the capital of Sweden?",
            "start the server and run the tests",
            "close the project",
            "",
        ] {
            let plan = plan_with(text, &apps());
            assert!(plan.steps.is_empty(), "{text}: {:?}", plan.steps);
        }
    }

    #[test]
    fn a_sentence_is_split_where_a_model_is_needed() {
        let plan = plan_with("Open Firefox and find a cheap flight to Rome", &apps());
        assert_eq!(plan.steps.len(), 1);
        assert_eq!(plan.rest, "find a cheap flight to rome");
        let plan = plan_with("öppna youtube och höj volymen", &apps());
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(plan.rest, "");
        // Turning the sound up is no preparation for a question.
        assert!(
            plan_with("volume up and tell me a joke", &apps())
                .steps
                .is_empty()
        );
    }

    #[test]
    fn levels_workspaces_and_control_words_are_understood() {
        let one = |text: &str| step(&clean(text), &apps());
        assert_eq!(
            one("Set the volume to 40 percent"),
            Some(Step::Volume(Volume::To(40)))
        );
        assert_eq!(
            one("sätt volymen på 30%"),
            Some(Step::Volume(Volume::To(30)))
        );
        assert_eq!(one("volume 400"), None);
        assert_eq!(
            one("Workspace two"),
            Some(Step::Workspace(Workspace::Number(2)))
        );
        assert_eq!(
            one("Gå till arbetsyta 3"),
            Some(Step::Workspace(Workspace::Number(3)))
        );
        assert_eq!(one("Stop."), Some(Step::Control(VoiceControl::Stop)));
        assert_eq!(one("Hold on."), Some(Step::Control(VoiceControl::Stop)));
        assert_eq!(one("Vänta lite"), Some(Step::Control(VoiceControl::Stop)));
        assert_eq!(one("Scratch that"), Some(Step::Control(VoiceControl::Stop)));
        assert_eq!(one("Stop the music"), Some(Step::Media(Media::Pause)));
        assert_eq!(one("Don't stop"), None);
        assert_eq!(
            one("Sluta lyssna"),
            Some(Step::Control(VoiceControl::Sleep))
        );
        assert_eq!(one("Vad är klockan?"), Some(Step::Time));
    }

    #[test]
    fn a_queued_lead_does_not_hide_the_command() {
        assert_eq!(
            without_queue_lead("After that, open Firefox"),
            "open Firefox"
        );
        assert_eq!(
            without_queue_lead("Efter det öppna Firefox"),
            "öppna Firefox"
        );
        assert_eq!(without_queue_lead("Open Firefox"), "Open Firefox");
        let desktop = Desktop::default();
        assert!(desktop.is_complete("After that, stop"));
    }

    #[test]
    fn hidden_entries_and_other_groups_are_not_apps() {
        assert!(
            parse_entry(
                "a.desktop",
                "[Desktop Entry]\nType=Application\nName=A\nExec=a\nNoDisplay=true"
            )
            .is_none()
        );
        assert!(parse_entry("a.desktop", "[Desktop Entry]\nType=Link\nName=A\nExec=a").is_none());
        let app = parse_entry(
            "org.gnome.Calculator.desktop",
            "[Desktop Entry]\nType=Application\nName=Calculator\nName[sv]=Kalkylator\nExec=gnome-calculator\n[Desktop Action new]\nName=New Window\nExec=x",
        )
        .unwrap();
        assert_eq!(app.name, "Calculator");
        assert!(app.names.contains(&"kalkylator".to_owned()));
        assert!(!app.names.contains(&"newwindow".to_owned()));
    }

    #[test]
    fn dates_are_said_in_words() {
        assert_eq!(
            spoken_date("3 30 12", Speech::Swedish).unwrap(),
            "Det är onsdag den 30 december."
        );
        assert_eq!(
            spoken_date("3 30 12", Speech::English).unwrap(),
            "It's Wednesday, December 30."
        );
        assert!(spoken_date("9 30 13", Speech::English).is_none());
    }

    #[test]
    fn one_letter_apart_is_near_and_two_are_not() {
        assert!(one_apart("firefox", "firefx"));
        assert!(one_apart("blender", "blendar"));
        assert!(one_apart("abc", "abcd"));
        assert!(!one_apart("firefox", "firefly"));
        assert!(!one_apart("abc", "abcde"));
    }

    #[test]
    fn browser_scroll_edit_audio_and_dictation_commands_work_in_both_languages() {
        assert_eq!(
            step(&clean("Next tab"), &apps()),
            Some(Step::BrowserTab(TabAction::Next))
        );
        assert_eq!(
            step(&clean("Nästa flik."), &apps()),
            Some(Step::BrowserTab(TabAction::Next))
        );
        assert_eq!(
            step(&clean("Scroll down"), &apps()),
            Some(Step::Scroll(ScrollAction::Down))
        );
        assert_eq!(
            step(&clean("Scrolla upp"), &apps()),
            Some(Step::Scroll(ScrollAction::Up))
        );
        assert_eq!(
            step(&clean("Undo that"), &apps()),
            Some(Step::Edit(EditAction::Undo))
        );
        assert_eq!(
            step(&clean("Ångra det"), &apps()),
            Some(Step::Edit(EditAction::Undo))
        );
        assert_eq!(
            step(&clean("Switch to headphones"), &apps()),
            Some(Step::AudioOutput { headphones: true })
        );
        assert_eq!(
            step(&clean("Byt till högtalare"), &apps()),
            Some(Step::AudioOutput { headphones: false })
        );
        assert_eq!(
            step(&clean("Mute my mic"), &apps()),
            Some(Step::MicMute(true))
        );
        assert_eq!(
            step(&clean("Dictate hello world"), &apps()),
            Some(Step::Dictate("hello world".to_owned()))
        );
        assert_eq!(
            step(&clean("Diktera hej världen"), &apps()),
            Some(Step::Dictate("hej världen".to_owned()))
        );
    }
}
