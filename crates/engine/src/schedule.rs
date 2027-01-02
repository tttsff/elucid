//! Things said for later: "in 20 minutes, remind me to stretch", "at 15:30 open
//! the calendar", "every weekday at 9, morning setup".
//!
//! The schedule is kept in the store as JSON. A small parser in English and
//! Swedish turns a spoken sentence into a time and a command; when the time
//! comes the command runs through the same voice rules as a spoken one, and
//! whatever is not a plain command becomes a notification (and is read aloud
//! when voice mode is open).

use crate::desktop::{Done, Speech, Step};
use crate::engine::Engine;
use crate::error::EngineError;
use crate::voice_live::VoicePhase;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEDULES_KEY: &str = "voice.schedules.v1";
const MAX_SCHEDULES: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    /// What the user said.
    pub phrase: String,
    pub command: String,
    pub language: String,
    /// `once`, `daily`, `weekdays` or `weekly`.
    pub repeat: String,
    /// For `weekly`: 1 = Monday .. 7 = Sunday.
    #[serde(default)]
    pub weekday: Option<u8>,
    /// Clock time for clock schedules.
    #[serde(default)]
    pub hour: Option<u8>,
    #[serde(default)]
    pub minute: Option<u8>,
    /// For a schedule counted from now (`once`).
    #[serde(default)]
    pub delay_minutes: Option<u32>,
    pub next_at_ms: i64,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleFired {
    pub id: String,
    pub phrase: String,
    pub command: String,
    pub repeat: String,
    pub done: Vec<String>,
    pub failed: Option<String>,
    /// What was shown or said.
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSchedule {
    pub command: String,
    pub repeat: String,
    pub weekday: Option<u8>,
    pub hour: Option<u8>,
    pub minute: Option<u8>,
    pub delay_minutes: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalNow {
    pub epoch_ms: i64,
    pub hour: u8,
    pub minute: u8,
    /// 1 = Monday .. 7 = Sunday.
    pub weekday: u8,
}

impl LocalNow {
    fn minutes_of_day(self) -> i64 {
        i64::from(self.hour) * 60 + i64::from(self.minute)
    }
}

pub(crate) fn local_now_from_epoch(epoch_ms: i64) -> Option<LocalNow> {
    let seconds = epoch_ms.div_euclid(1000);
    if cfg!(target_os = "windows") {
        let out = engine_env::command("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!(
                    "$d=[DateTimeOffset]::FromUnixTimeSeconds({seconds}).ToLocalTime(); $wd=[int]$d.DayOfWeek; if($wd -eq 0){{$wd=7}}; \"$($d.Hour) $($d.Minute) $wd\""
                ),
            ])
            .output()
            .ok()?;
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut parts = text.split_whitespace();
            if let (Some(hour), Some(minute), Some(weekday)) = (
                parts.next().and_then(|v| v.parse().ok()),
                parts.next().and_then(|v| v.parse().ok()),
                parts.next().and_then(|v| v.parse().ok()),
            ) {
                return Some(LocalNow {
                    epoch_ms,
                    hour,
                    minute,
                    weekday,
                });
            }
        }
        return None;
    }
    // Local time from the system: the one place the time zone lives. GNU date
    // takes `-d @seconds`; BSD date (macOS) takes `-r seconds`.
    let attempts: [Vec<String>; 2] = [
        vec![
            "-d".to_owned(),
            format!("@{seconds}"),
            "+%H %M %u".to_owned(),
        ],
        vec!["-r".to_owned(), seconds.to_string(), "+%H %M %u".to_owned()],
    ];
    for args in attempts {
        let Ok(output) = engine_env::command("date").args(&args).output() else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut parts = text.split_whitespace();
        let (Some(hour), Some(minute), Some(weekday)) = (
            parts.next().and_then(|v| v.parse().ok()),
            parts.next().and_then(|v| v.parse().ok()),
            parts.next().and_then(|v| v.parse().ok()),
        ) else {
            continue;
        };
        return Some(LocalNow {
            epoch_ms,
            hour,
            minute,
            weekday,
        });
    }
    None
}

pub fn local_now() -> LocalNow {
    let epoch_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    local_now_from_epoch(epoch_ms).unwrap_or(LocalNow {
        epoch_ms,
        hour: 0,
        minute: 0,
        weekday: 1,
    })
}

const DAY_MS: i64 = 86_400_000;

/// The next moment a schedule of this kind should run by the clock on the wall,
/// also when the clocks change in between.
pub(crate) fn next_run(parsed: &ParsedSchedule, now: LocalNow) -> i64 {
    next_run_by(parsed, now, local_now_from_epoch)
}

fn next_run_by(
    parsed: &ParsedSchedule,
    now: LocalNow,
    local: impl Fn(i64) -> Option<LocalNow>,
) -> i64 {
    let next = next_after(parsed, now);
    let (None, Some(hour)) = (parsed.delay_minutes, parsed.hour) else {
        return next;
    };
    let target = i64::from(hour) * 60 + i64::from(parsed.minute.unwrap_or(0));
    let Some(there) = local(next) else {
        return next;
    };
    // The shorter way around midnight: 23:30 is half an hour before 00:00.
    let off = (target - there.minutes_of_day() + 720).rem_euclid(1_440) - 720;
    if off == 0 {
        return next;
    }
    let moved = next + off * 60_000;
    // A time the change skips does not exist that day: run just after it then.
    if moved > now.epoch_ms && local(moved).is_some_and(|at| at.minutes_of_day() == target) {
        moved
    } else {
        next
    }
}

/// The next moment when every day has 24 hours, strictly after `now`.
pub fn next_after(parsed: &ParsedSchedule, now: LocalNow) -> i64 {
    if let Some(minutes) = parsed.delay_minutes {
        return now.epoch_ms + i64::from(minutes) * 60_000;
    }
    let (Some(hour), Some(minute)) = (parsed.hour, parsed.minute) else {
        return now.epoch_ms + 60_000;
    };
    let target = i64::from(hour) * 60 + i64::from(minute);
    let difference = target - now.minutes_of_day();
    // Crossing midnight adds a day of its own.
    let base_days = i64::from(difference <= 0);
    let mut extra_days = 0_i64;
    let mut weekday = weekday_after(now.weekday, base_days);
    match parsed.repeat.as_str() {
        "daily" => {}
        "weekdays" => {
            while weekday > 5 {
                extra_days += 1;
                weekday = weekday_after(now.weekday, base_days + extra_days);
            }
        }
        "weekly" => {
            let wanted = parsed.weekday.unwrap_or(now.weekday).clamp(1, 7);
            while weekday != wanted {
                extra_days += 1;
                weekday = weekday_after(now.weekday, base_days + extra_days);
            }
        }
        _ => {}
    }
    // From the start of this minute, so a clock time is met on the minute.
    now.epoch_ms - now.epoch_ms.rem_euclid(60_000)
        + (base_days + extra_days) * DAY_MS
        + difference * 60_000
}

fn weekday_after(weekday: u8, days: i64) -> u8 {
    let value = (i64::from(weekday) - 1 + days).rem_euclid(7);
    u8::try_from(value + 1).unwrap_or(1)
}

fn weekday_number(word: &str) -> Option<u8> {
    Some(match word {
        "monday" | "mondays" | "måndag" | "måndagar" => 1,
        "tuesday" | "tuesdays" | "tisdag" | "tisdagar" => 2,
        "wednesday" | "wednesdays" | "onsdag" | "onsdagar" => 3,
        "thursday" | "thursdays" | "torsdag" | "torsdagar" => 4,
        "friday" | "fridays" | "fredag" | "fredagar" => 5,
        "saturday" | "saturdays" | "lördag" | "lördagar" => 6,
        "sunday" | "sundays" | "söndag" | "söndagar" => 7,
        _ => return None,
    })
}

/// "9", "9:30", "15.45", "9 am", "7:15 pm" -> (hour, minute).
fn parse_clock(raw: &str) -> Option<(u8, u8)> {
    let mut words = raw.split_whitespace();
    let first_raw = words.next()?;
    let first = first_raw.trim_end_matches([',', ';', '!', '?', ':', '–', '—', '-']);
    let suffix = words.next().unwrap_or("");
    let (clock, meridiem): (&str, &str) = match first.split_once("am") {
        Some((clock, _)) => (clock, "am"),
        None => match first.split_once("pm") {
            Some((clock, _)) => (clock, "pm"),
            None => (first, suffix),
        },
    };
    let (hour_text, minute_text) = match clock.split_once([':', '.']) {
        Some((hour, minute)) => (hour, minute),
        None => (clock, "0"),
    };
    let mut hour: u8 = hour_text.parse().ok()?;
    let minute: u8 = if minute_text.len() == 1 {
        format!("{}0", minute_text).parse().ok()?
    } else {
        minute_text.parse().ok()?
    };
    if minute > 59 {
        return None;
    }
    let pm = meridiem.starts_with("pm");
    let am = meridiem.starts_with("am");
    if (pm || am) && (1..=12).contains(&hour) {
        hour = match (hour, pm) {
            (12, false) => 0,
            (12, true) => 12,
            (hour, true) => hour + 12,
            (hour, false) => hour,
        };
    }
    if hour > 23 || clock.len() > 5 {
        return None;
    }
    Some((hour, minute))
}

fn number_word(word: &str) -> Option<u32> {
    Some(match word {
        "a" | "an" | "one" | "en" | "ett" => 1,
        "two" | "två" => 2,
        "three" | "tre" => 3,
        "four" | "fyra" => 4,
        "five" | "fem" => 5,
        "six" | "sex" => 6,
        "seven" | "sju" => 7,
        "eight" | "åtta" => 8,
        "nine" | "nio" => 9,
        "ten" | "tio" => 10,
        "fifteen" | "femton" => 15,
        "twenty" | "tjugo" => 20,
        "thirty" | "trettio" => 30,
        "forty" | "fyrtio" => 40,
        "forty-five" | "fyrtiofem" => 45,
        "sixty" | "sextio" => 60,
        other => other.parse().ok()?,
    })
}

fn parse_delay(raw: &str) -> Option<(u32, &str)> {
    let mut words = raw.split_whitespace();
    let count = number_word(&words.next()?.to_lowercase())?;
    let unit = words.next()?;
    let minutes = match unit.trim_end_matches(',').to_lowercase().as_str() {
        "second" | "seconds" | "sec" | "secs" | "sekund" | "sekunder" | "sek" => return None,
        "minute" | "minutes" | "min" | "mins" | "minut" | "minuter" => count,
        "hour" | "hours" | "h" | "timme" | "timmar" | "tim" => count.checked_mul(60)?,
        "kvart" | "quarters" | "quarter" => count.checked_mul(15)?,
        _ => return None,
    };
    if minutes == 0 || minutes > 60 * 24 * 30 {
        return None;
    }
    let rest = raw[raw.find(unit)? + unit.len()..].trim_start_matches([',', ' ', ';']);
    Some((minutes, rest))
}

fn parse_reminder_tail(after_time: &str) -> String {
    let mut rest = after_time
        .trim_start_matches([',', ' ', ';', ':', '-'])
        .to_owned();
    for lead in [
        "påminn mig om att ",
        "påminn mig att ",
        "påminn mig om ",
        "påminn mig ",
        "påminn ",
        "remind me to ",
        "remind me that ",
        "remind me about ",
        "remind me ",
        "remind ",
        "to ",
        "att ",
        "that ",
        "om ",
        "at ",
    ] {
        if let Some(kept) = strip_phrase(&rest, &[lead.trim_end()]) {
            rest = kept;
            break;
        }
    }
    rest.trim_matches([' ', ',', '.', ';', '!']).to_owned()
}

fn parse_clock_rest(rest: &str) -> Option<(u8, u8, String)> {
    let rest = rest.trim_start();
    let mut parts = rest.splitn(2, char::is_whitespace);
    let clock_text = parts.next()?;
    let (hour, minute) = parse_clock(clock_text)?;
    // "9 am" / "7 pm": a meridiem may follow as its own word.
    let mut tail = parts.next().unwrap_or("").trim_start();
    if matches!(
        tail.split_whitespace().next(),
        Some("am" | "pm" | "a.m." | "p.m.")
    ) {
        let mut again = tail.splitn(2, char::is_whitespace);
        let meridiem = again.next().unwrap_or("");
        let combined = format!("{clock_text} {meridiem}");
        if let Some((h, m)) = parse_clock(&combined) {
            return Some((h, m, again.next().unwrap_or("").to_owned()));
        }
    }
    if let Some(fixed) = tail.strip_prefix(',') {
        tail = fixed.trim_start();
    }
    Some((hour, minute, tail.to_owned()))
}

/// Understand a sentence that sets something for later. None: it is not one.
pub fn parse_schedule(text: &str) -> Option<ParsedSchedule> {
    let mut original = text.trim().trim_end_matches(['?', '.', '!']).trim();
    if original.is_empty() || original.len() > 400 {
        return None;
    }
    for polite in [
        "can you please",
        "could you please",
        "would you please",
        "can you",
        "could you",
        "would you",
        "please",
        "skulle du kunna",
        "kan du snälla",
        "kan du",
        "snälla",
    ] {
        if let Some(stripped) = strip_phrase(original, &[polite]) {
            original = text.trim().trim_end_matches(['?', '.', '!']).trim();
            let trim_len = original.len().saturating_sub(stripped.len());
            if original.is_char_boundary(trim_len) {
                original = original[trim_len..].trim();
            }
            break;
        }
    }
    if original.is_empty() {
        return None;
    }
    let (rest, repeat, weekday) = if let Some(rest) = strip_words(
        original,
        &[
            "every weekday",
            "every weekdays",
            "varje vardag",
            "alla vardagar",
        ],
        &["s", "en", "på"],
    ) {
        (rest, "weekdays".to_owned(), None)
    } else if let Some(rest) = strip_words(
        original,
        &["every day", "everyday", "varje dag", "var dag"],
        &["s", "en", "på"],
    ) {
        (rest, "daily".to_owned(), None)
    } else if let Some((rest, word)) = strip_one_word(original, &["varje", "every"]) {
        let day = weekday_number(&word.to_lowercase())?;
        (rest.to_owned(), "weekly".to_owned(), Some(day))
    } else {
        (original.to_owned(), "once".to_owned(), None)
    };
    if repeat != "once" {
        // A clock time must follow: "at 9 ..." / "klockan 9, ..."
        let after = strip_words(
            &rest,
            &["at", "klockan", "kl.", "kl"],
            &["", "varje", "var", "every"],
        )?;
        let (hour, minute, command) = parse_clock_rest(&after)?;
        let command = parse_reminder_tail(&command);
        if command.is_empty() {
            return None;
        }
        return Some(ParsedSchedule {
            command,
            repeat,
            weekday,
            hour: Some(hour),
            minute: Some(minute),
            delay_minutes: None,
        });
    }
    // "remind me in 20 minutes to ..." / "påminn mig om 20 minuter att ..."
    let mut body = rest;
    let mut has_reminder = false;
    if let Some(stripped) = strip_phrase(&body, &["remind me", "påminn mig", "påminna mig"]) {
        has_reminder = true;
        body = stripped;
    }
    let delay_source = strip_phrase(&body, &["in", "om"]).unwrap_or_else(|| body.clone());
    if let Some((minutes, tail)) = parse_delay(delay_source.trim_start()) {
        let command = parse_reminder_tail(tail);
        let _ = has_reminder;
        return Some(ParsedSchedule {
            command: if command.is_empty() {
                "Reminder".to_owned()
            } else {
                command
            },
            repeat: "once".to_owned(),
            weekday: None,
            hour: None,
            minute: None,
            delay_minutes: Some(minutes),
        });
    }
    // "remind me to stretch at 8" / "påminn mig att ... klockan 8": drop the lead.
    // "remind me to stretch in 50 minutes" / "påminn mig att stretcha om 50 minuter"
    if has_reminder
        && let Some(stripped) = strip_phrase(&body, &["om att", "om", "att", "that", "to"])
    {
        body = stripped;
    }
    if has_reminder {
        for marker in [" in ", " om "] {
            if let Some((pos, length)) = rfind_ignoring_case(&body, marker) {
                let task = body[..pos].trim().trim_matches([',', ';', ':']).trim();
                let time_part = body[pos + length..].trim();
                if !task.is_empty()
                    && let Some((minutes, tail)) = parse_delay(time_part)
                    && tail.trim().is_empty()
                {
                    return Some(ParsedSchedule {
                        command: task.to_owned(),
                        repeat: "once".to_owned(),
                        weekday: None,
                        hour: None,
                        minute: None,
                        delay_minutes: Some(minutes),
                    });
                }
            }
        }
    }
    // "at 15:30 ..." / "klockan 9 ..."
    if let Some(after) = strip_phrase(&body, &["at", "klockan", "kl."]) {
        let (hour, minute, command) = parse_clock_rest(after.trim_start())?;
        let command = parse_reminder_tail(&command);
        if command.is_empty() {
            return None;
        }
        return Some(ParsedSchedule {
            command,
            repeat,
            weekday,
            hour: Some(hour),
            minute: Some(minute),
            delay_minutes: None,
        });
    }
    None
}

/// How many bytes of `text` say `lead`, which is lowercase, when it starts so.
/// A lowercased copy can have other lengths than the text ("ẞ", "İ"), so its
/// positions say nothing about the original.
pub(crate) fn length_ignoring_case(text: &str, lead: &str) -> Option<usize> {
    let end = text
        .char_indices()
        .nth(lead.chars().count())
        .map_or(text.len(), |(at, _)| at);
    (text[..end].to_lowercase() == lead).then_some(end)
}

/// Where `wanted`, which is lowercase, is first said in `text`, and its length
/// there.
pub(crate) fn find_ignoring_case(text: &str, wanted: &str) -> Option<(usize, usize)> {
    text.char_indices()
        .find_map(|(at, _)| length_ignoring_case(&text[at..], wanted).map(|length| (at, length)))
}

fn rfind_ignoring_case(text: &str, wanted: &str) -> Option<(usize, usize)> {
    text.char_indices()
        .rev()
        .find_map(|(at, _)| length_ignoring_case(&text[at..], wanted).map(|length| (at, length)))
}

/// Text after one of `leads` (case-insensitive, already lowercase) when a lead
/// starts the text and ends at a word boundary.
fn strip_phrase(text: &str, leads: &[&str]) -> Option<String> {
    for lead in leads {
        let Some(end) = length_ignoring_case(text, lead) else {
            continue;
        };
        let after = &text[end..];
        if after.is_empty() || after.starts_with(|c: char| !c.is_alphanumeric()) {
            return Some(
                after
                    .trim_start_matches([',', ' ', ';', ':', '-'])
                    .trim_start()
                    .to_owned(),
            );
        }
    }
    None
}

fn strip_words(text: &str, leads: &[&str], _endings: &[&str]) -> Option<String> {
    strip_phrase(text, leads)
}

fn strip_one_word<'a>(text: &'a str, leads: &[&str]) -> Option<(String, &'a str)> {
    for lead in leads {
        if let Some(after) = length_ignoring_case(text, lead).map(|end| &text[end..])
            && after.starts_with(|c: char| !c.is_alphanumeric())
        {
            let after = after.trim_start();
            let mut parts = after.splitn(2, char::is_whitespace);
            let word = parts.next().unwrap_or("");
            // "every monday" but also "every monday at 9": the day word, then the rest.
            let rest = parts.next().unwrap_or("").trim_start().to_owned();
            if !word.is_empty() {
                return Some((rest, word));
            }
        }
    }
    None
}

fn label_of(parsed: &ParsedSchedule, language: &str) -> String {
    let swedish = language == "sv";
    let time = parsed
        .hour
        .map(|hour| format!("{hour:02}:{:02}", parsed.minute.unwrap_or(0)))
        .unwrap_or_else(|| format!("+{} min", parsed.delay_minutes.unwrap_or(0)));
    match parsed.repeat.as_str() {
        "daily" => format!(
            "{} {} {time}",
            if swedish { "varje dag" } else { "every day" },
            if swedish { "klockan" } else { "at" }
        ),
        "weekdays" => format!(
            "{} {} {time}",
            if swedish { "vardagar" } else { "weekdays" },
            if swedish { "klockan" } else { "at" }
        ),
        "weekly" => {
            let day = parsed.weekday.unwrap_or(1);
            let names: [&str; 7] = if swedish {
                [
                    "måndagar",
                    "tisdagar",
                    "onsdagar",
                    "torsdagar",
                    "fredagar",
                    "lördagar",
                    "söndagar",
                ]
            } else {
                [
                    "Mondays",
                    "Tuesdays",
                    "Wednesdays",
                    "Thursdays",
                    "Fridays",
                    "Saturdays",
                    "Sundays",
                ]
            };
            let name = names[usize::from(day.clamp(1, 7)) - 1];
            if swedish {
                format!("varje {} klockan {time}", name.trim_end_matches('r'))
            } else {
                format!("every {} at {time}", name.trim_end_matches('s'))
            }
        }
        _ => time,
    }
}

fn store_of(engine: &Engine) -> Result<Vec<Schedule>, EngineError> {
    let raw = engine.retention_store().app_setting(SCHEDULES_KEY)?;
    Ok(raw
        .filter(|value| !value.trim().is_empty())
        .and_then(|value| serde_json::from_str::<Vec<Schedule>>(&value).ok())
        .unwrap_or_default())
}

fn save(engine: &Engine, schedules: &[Schedule]) -> Result<(), EngineError> {
    let encoded =
        serde_json::to_string(schedules).map_err(|error| EngineError::Voice(error.to_string()))?;
    engine
        .retention_store()
        .set_app_setting(SCHEDULES_KEY, &encoded)?;
    Ok(())
}

impl Engine {
    /// Everything said for later, soonest first.
    pub fn list_schedules(&self) -> Result<Vec<Schedule>, EngineError> {
        let mut schedules = store_of(self)?;
        schedules.sort_by_key(|schedule| schedule.next_at_ms);
        Ok(schedules)
    }

    pub fn remove_schedule(&self, id: &str) -> Result<bool, EngineError> {
        let _lock = self.schedule_lock();
        let mut schedules = store_of(self)?;
        let before = schedules.len();
        schedules.retain(|schedule| schedule.id != id);
        let removed = schedules.len() != before;
        if removed {
            save(self, &schedules)?;
        }
        Ok(removed)
    }

    fn schedule_lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.inner
            .schedule_lock
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// If the sentence sets a schedule, store it and return what to show.
    pub(crate) fn create_schedule_from_text(&self, text: &str, speech: Speech) -> Option<Done> {
        let parsed = parse_schedule(text)?;
        let now = local_now();
        let language = match speech {
            Speech::Swedish => "sv",
            Speech::English => "en",
        };
        let schedule = Schedule {
            id: uuid::Uuid::new_v4().to_string(),
            phrase: text.to_owned(),
            command: parsed.command.clone(),
            language: language.to_owned(),
            repeat: parsed.repeat.clone(),
            weekday: parsed.weekday,
            hour: parsed.hour,
            minute: parsed.minute,
            delay_minutes: parsed.delay_minutes,
            next_at_ms: next_run(&parsed, now),
            created_at_ms: now.epoch_ms,
        };
        let label = label_of(&parsed, language);
        let _lock = self.schedule_lock();
        let mut schedules = match store_of(self) {
            Ok(schedules) => schedules,
            Err(error) => {
                return Some(Done {
                    label: "Schedule".to_owned(),
                    spoken: error.to_string(),
                });
            }
        };
        // Too many: the oldest goes.
        schedules.sort_by_key(|schedule| schedule.next_at_ms);
        while schedules.len() >= MAX_SCHEDULES {
            schedules.remove(0);
        }
        schedules.push(schedule);
        if let Err(error) = save(self, &schedules) {
            return Some(Done {
                label: "Schedule".to_owned(),
                spoken: error.to_string(),
            });
        }
        let spoken = match speech {
            Speech::Swedish => match parsed.repeat.as_str() {
                "once" => format!("Påminnelse satt till {label}."),
                _ => format!("Schemalagt: {label}."),
            },
            Speech::English => match parsed.repeat.as_str() {
                "once" => format!("Reminder set for {label}."),
                _ => format!("Scheduled: {label}."),
            },
        };
        Some(Done {
            label: spoken.clone(),
            spoken,
        })
    }

    /// Run everything that is due now. Called often; cheap when nothing is due.
    /// Store a structured schedule created by the voice agent tool.
    pub(crate) fn add_schedule_direct(
        &self,
        mut parsed: ParsedSchedule,
        language: &str,
    ) -> Result<String, String> {
        let command = parsed.command.trim().to_owned();
        if command.is_empty() {
            return Err("Reminder command cannot be empty.".to_owned());
        }
        parsed.command = command.clone();
        parsed.repeat = match parsed.repeat.trim().to_ascii_lowercase().as_str() {
            "daily" | "every day" => "daily",
            "weekdays" | "every weekday" => "weekdays",
            "weekly" => "weekly",
            _ => "once",
        }
        .to_owned();
        if parsed.delay_minutes.is_none() && parsed.hour.is_none() {
            return Err("Specify either in_minutes or hour (and optional minute).".to_owned());
        }
        parsed.minute = parsed.minute.or_else(|| parsed.hour.map(|_| 0));
        parsed.delay_minutes = parsed.delay_minutes.map(|m| m.clamp(1, 60 * 24 * 30));
        let now = local_now();
        let lang = if language.to_ascii_lowercase().starts_with("sv") {
            "sv"
        } else {
            "en"
        };
        let schedule = Schedule {
            id: uuid::Uuid::new_v4().to_string(),
            phrase: command.to_owned(),
            command: parsed.command.clone(),
            language: lang.to_owned(),
            repeat: parsed.repeat.clone(),
            weekday: parsed.weekday,
            hour: parsed.hour,
            minute: parsed.minute,
            delay_minutes: parsed.delay_minutes,
            next_at_ms: next_run(&parsed, now),
            created_at_ms: now.epoch_ms,
        };
        let label = label_of(&parsed, lang);
        let _lock = self.schedule_lock();
        let mut schedules = store_of(self).map_err(|e| e.to_string())?;
        schedules.sort_by_key(|s| s.next_at_ms);
        while schedules.len() >= MAX_SCHEDULES {
            schedules.remove(0);
        }
        schedules.push(schedule);
        save(self, &schedules).map_err(|e| e.to_string())?;
        Ok(label)
    }

    pub fn run_due_schedules(&self) -> Vec<ScheduleFired> {
        self.run_due_schedules_at(local_now(), true)
    }

    pub(crate) fn run_due_schedules_at(&self, now: LocalNow, notify: bool) -> Vec<ScheduleFired> {
        let _lock = self.schedule_lock();
        let Ok(mut schedules) = store_of(self) else {
            return Vec::new();
        };
        let mut fired = Vec::new();
        let mut keep = Vec::with_capacity(schedules.len());
        let mut changed = false;
        let desktop = self.desktop();
        let act = |step: &Step, speech: Speech| crate::desktop::run(step, speech);
        for mut schedule in schedules.drain(..) {
            if schedule.next_at_ms > now.epoch_ms {
                keep.push(schedule);
                continue;
            }
            changed = true;
            let speech = Speech::of(&schedule.language);
            let outcome = crate::voice_live::carry_out(
                &desktop,
                &act,
                &schedule.command,
                speech,
                VoicePhase::Idle,
                None,
            );
            let reminder = outcome.done.is_empty() && outcome.failed.is_none();
            let message = if !outcome.spoken.is_empty() {
                outcome.spoken.clone()
            } else if reminder {
                match speech {
                    Speech::Swedish => format!("Påminnelse: {}.", schedule.command),
                    Speech::English => format!("Reminder: {}.", schedule.command),
                }
            } else if let Some(failed) = &outcome.failed {
                failed.clone()
            } else {
                outcome.done.join(" ")
            };
            if notify && !message.is_empty() {
                crate::desktop::notify("Elucid", &message);
            }
            if notify && !message.is_empty() {
                self.voice_live_say(&message, Some(&schedule.language), false);
            }
            fired.push(ScheduleFired {
                id: schedule.id.clone(),
                phrase: schedule.phrase.clone(),
                command: schedule.command.clone(),
                repeat: schedule.repeat.clone(),
                done: outcome.done.clone(),
                failed: outcome.failed.clone(),
                message,
            });
            if schedule.repeat != "once" {
                let parsed = ParsedSchedule {
                    command: schedule.command.clone(),
                    repeat: schedule.repeat.clone(),
                    weekday: schedule.weekday,
                    hour: schedule.hour,
                    minute: schedule.minute,
                    delay_minutes: schedule.delay_minutes,
                };
                schedule.next_at_ms = next_run(&parsed, now);
                keep.push(schedule);
            }
        }
        if changed {
            let _ = save(self, &keep);
        }
        fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminders_and_clocks_are_understood_in_both_languages() {
        let p = parse_schedule("in 20 minutes, remind me to stretch").unwrap();
        assert_eq!(p.delay_minutes, Some(20));
        assert_eq!(p.command, "stretch");
        assert_eq!(p.repeat, "once");
        let p = parse_schedule("Påminn mig om 10 minuter att ringa mamma").unwrap();
        assert_eq!(
            (p.delay_minutes, p.command.as_str()),
            (Some(10), "ringa mamma")
        );
        let p = parse_schedule("om en kvart").unwrap();
        assert_eq!(p.delay_minutes, Some(15));
        let p = parse_schedule("om en timme, påminn mig att vila").unwrap();
        assert_eq!((p.delay_minutes, p.command.as_str()), (Some(60), "vila"));
        let p = parse_schedule("at 15:30 open the calendar").unwrap();
        assert_eq!(
            (p.hour, p.minute, p.command.as_str()),
            (Some(15), Some(30), "open the calendar")
        );
        let p = parse_schedule("klockan 7:05, öppna Firefox").unwrap();
        assert_eq!(
            (p.hour, p.minute, p.command.as_str()),
            (Some(7), Some(5), "öppna Firefox")
        );
        let p = parse_schedule("remind me at 8 pm to call Anna").unwrap();
        assert_eq!((p.hour, p.command.as_str()), (Some(20), "call Anna"));
    }

    #[test]
    fn repeating_schedules_know_their_days() {
        let p = parse_schedule("every weekday at 9, morning setup").unwrap();
        assert_eq!(
            (p.repeat.as_str(), p.hour, p.command.as_str()),
            ("weekdays", Some(9), "morning setup")
        );
        let p = parse_schedule("varje dag klockan 08:00, säg god morgon").unwrap();
        assert_eq!(
            (p.repeat.as_str(), p.hour, p.command.as_str()),
            ("daily", Some(8), "säg god morgon")
        );
        let p = parse_schedule("every friday at 16:00 back up the photos").unwrap();
        assert_eq!(
            (p.repeat.as_str(), p.weekday, p.hour),
            ("weekly", Some(5), Some(16))
        );
        let p = parse_schedule("varje måndag klockan 9, vattna blommorna").unwrap();
        assert_eq!((p.repeat.as_str(), p.weekday), ("weekly", Some(1)));
    }

    #[test]
    fn ordinary_sentences_are_not_schedules() {
        for text in [
            "What time is it?",
            "Open Firefox",
            "Vad är klockan?",
            "Play music at the party",
            "in the background read example.com",
            "everyone is here",
            "remind me of the old days",
            "",
        ] {
            assert!(parse_schedule(text).is_none(), "{text}");
        }
    }

    #[test]
    fn the_next_moment_is_after_now() {
        // Wednesday 2026-01-07 10:00 local.
        let now = LocalNow {
            epoch_ms: 1_767_780_000_000,
            hour: 10,
            minute: 0,
            weekday: 3,
        };
        let at = |hour, minute, repeat: &str, weekday| ParsedSchedule {
            command: "x".to_owned(),
            repeat: repeat.to_owned(),
            weekday,
            hour: Some(hour),
            minute: Some(minute),
            delay_minutes: None,
        };
        // 15:30 today: 5 h 30 min later.
        assert_eq!(
            next_after(&at(15, 30, "once", None), now) - now.epoch_ms,
            5 * 3_600_000 + 30 * 60_000
        );
        // 08:00 is gone: tomorrow.
        assert_eq!(
            next_after(&at(8, 0, "once", None), now) - now.epoch_ms,
            22 * 3_600_000
        );
        // 10:00 exactly: next time, not now.
        assert_eq!(
            next_after(&at(10, 0, "daily", None), now) - now.epoch_ms,
            24 * 3_600_000
        );
        // Weekdays at 09:00 on a Wednesday at 10:00: Thursday 09:00 (23 h).
        assert_eq!(
            next_after(&at(9, 0, "weekdays", None), now) - now.epoch_ms,
            23 * 3_600_000
        );
        // Every Sunday at 09:00: 4 days later (Sunday is 4 days after Wednesday).
        assert_eq!(
            next_after(&at(9, 0, "weekly", Some(7)), now) - now.epoch_ms,
            4 * DAY_MS - 3_600_000
        );
        // In 20 minutes.
        let delay = ParsedSchedule {
            command: "x".to_owned(),
            repeat: "once".to_owned(),
            weekday: None,
            hour: None,
            minute: None,
            delay_minutes: Some(20),
        };
        assert_eq!(next_after(&delay, now) - now.epoch_ms, 20 * 60_000);
    }

    /// Local time in Sweden in 2026, which changes at 01:00 UTC on 29 March and
    /// 25 October.
    fn stockholm(epoch_ms: i64) -> Option<LocalNow> {
        const SPRING: i64 = 1_774_746_000_000;
        const AUTUMN: i64 = 1_792_890_000_000;
        let summer = (SPRING..AUTUMN).contains(&epoch_ms);
        let minutes = epoch_ms.div_euclid(60_000) + if summer { 120 } else { 60 };
        let days = minutes.div_euclid(1_440);
        let of_day = minutes.rem_euclid(1_440);
        Some(LocalNow {
            epoch_ms,
            hour: u8::try_from(of_day / 60).unwrap(),
            minute: u8::try_from(of_day % 60).unwrap(),
            // 1 January 1970 was a Thursday.
            weekday: u8::try_from((days + 3).rem_euclid(7) + 1).unwrap(),
        })
    }

    #[test]
    fn a_clock_time_stays_put_when_the_clocks_change() {
        let at = |hour, minute, repeat: &str, weekday| ParsedSchedule {
            command: "x".to_owned(),
            repeat: repeat.to_owned(),
            weekday,
            hour: Some(hour),
            minute: Some(minute),
            delay_minutes: None,
        };
        let hour = 3_600_000;
        // Saturday 28 March 09:00:07 and Saturday 24 October 09:00:07.
        let spring = stockholm(1_774_684_807_000).unwrap();
        let autumn = stockholm(1_792_825_207_000).unwrap();
        for (now, daily, monday) in [(spring, 23, 47), (autumn, 25, 49)] {
            assert_eq!((now.hour, now.minute, now.weekday), (9, 0, 6));
            let start = now.epoch_ms - 7_000;
            let next = next_run_by(&at(9, 0, "daily", None), now, stockholm);
            assert_eq!((next - start) / hour, daily);
            assert_eq!(stockholm(next).unwrap().hour, 9);
            for repeat in [at(9, 0, "weekdays", None), at(9, 0, "weekly", Some(1))] {
                let next = next_run_by(&repeat, now, stockholm);
                assert_eq!((next - start) / hour, monday);
                let there = stockholm(next).unwrap();
                assert_eq!((there.hour, there.minute, there.weekday), (9, 0, 1));
            }
            // Just before and after midnight.
            for (h, m) in [(23, 59), (0, 0), (0, 30)] {
                let next = next_run_by(&at(h, m, "weekly", Some(7)), now, stockholm);
                let there = stockholm(next).unwrap();
                assert_eq!((there.hour, there.minute, there.weekday), (h, m, 7));
            }
        }
        // 02:30 does not exist on 29 March: once, just after, and never in the past.
        for now in [spring, stockholm(1_774_744_200_000).unwrap()] {
            let next = next_run_by(&at(2, 30, "daily", None), now, stockholm);
            let there = stockholm(next).unwrap();
            assert!(next > now.epoch_ms);
            assert_eq!((there.hour, there.minute, there.weekday), (3, 30, 7));
        }
        // 02:30 comes twice on 25 October, and runs once.
        let first = next_run_by(&at(2, 30, "daily", None), autumn, stockholm);
        let again = next_run_by(
            &at(2, 30, "daily", None),
            stockholm(first + 1_000).unwrap(),
            stockholm,
        );
        assert_eq!(stockholm(again).unwrap().weekday, 1);
        // A wait is a wait, whatever the clock says.
        let mut wait = at(0, 0, "once", None);
        (wait.hour, wait.minute, wait.delay_minutes) = (None, None, Some(60 * 24));
        assert_eq!(
            next_run_by(&wait, spring, stockholm) - spring.epoch_ms,
            24 * hour
        );
    }

    #[test]
    fn a_schedule_is_stored_fires_once_and_repeats() {
        let root = tempfile::tempdir().unwrap();
        let engine = Engine::new(&root.path().join("data")).unwrap();
        let done = engine
            .create_schedule_from_text("in 20 minutes, remind me to stretch", Speech::English)
            .expect("a reminder");
        assert!(done.spoken.contains("Reminder"));
        assert_eq!(engine.list_schedules().unwrap().len(), 1);
        let schedule = engine.list_schedules().unwrap().remove(0);
        // Not yet due: nothing happens.
        let before = local_now();
        assert!(engine.run_due_schedules_at(before, false).is_empty());
        // Due: it fires, a reminder is a notification, and it is gone.
        let due = local_now_from_epoch(schedule.next_at_ms + 1_000).unwrap();
        let fired = engine.run_due_schedules_at(due, false);
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].message, "Reminder: stretch.");
        assert!(engine.list_schedules().unwrap().is_empty());
        // A repeating schedule stays, at its next time.
        let done = engine
            .create_schedule_from_text("every weekday at 9, open the calendar", Speech::English)
            .expect("a schedule");
        assert!(done.spoken.contains("weekdays at 09:00"));
        let schedule = engine.list_schedules().unwrap().remove(0);
        let due = local_now_from_epoch(schedule.next_at_ms + 1_000).unwrap();
        let fired = engine.run_due_schedules_at(due, false);
        assert_eq!(fired.len(), 1);
        let left = engine.list_schedules().unwrap();
        assert_eq!(left.len(), 1);
        assert!(left[0].next_at_ms > due.epoch_ms);
        // Removing works and is safe to repeat.
        assert!(engine.remove_schedule(&left[0].id).unwrap());
        assert!(!engine.remove_schedule(&left[0].id).unwrap());
        // Ordinary sentences make no schedule.
        assert!(
            engine
                .create_schedule_from_text("what is the capital of Sweden?", Speech::English)
                .is_none()
        );
    }

    #[test]
    fn clocks_accept_common_spellings() {
        assert_eq!(parse_clock("9"), Some((9, 0)));
        assert_eq!(parse_clock("09:05"), Some((9, 5)));
        assert_eq!(parse_clock("15.45"), Some((15, 45)));
        assert_eq!(parse_clock("7:30pm"), Some((19, 30)));
        assert_eq!(parse_clock("12"), Some((12, 0)));
        assert_eq!(parse_clock("25"), None);
        assert_eq!(parse_clock("9:75"), None);
    }

    #[test]
    fn letters_that_change_length_in_lowercase_keep_the_task_whole() {
        for (said, task) in [
            ("remind me to call ẞ in 50 minutes", "call ẞ"),
            ("remind me to call ẞẞẞ å in 50 minutes", "call ẞẞẞ å"),
            ("remind me to call İİİ in 50 minutes", "call İİİ"),
            ("påminn mig att ringa ẞ OM 50 minuter", "ringa ẞ"),
        ] {
            let parsed = parse_schedule(said).unwrap_or_else(|| panic!("{said}"));
            assert_eq!(parsed.command, task, "{said}");
            assert_eq!(parsed.delay_minutes, Some(50), "{said}");
        }
        let parsed = parse_schedule("Every day at 9, call ẞ and İ").unwrap();
        assert_eq!(parsed.command, "call ẞ and İ");
        let parsed = parse_schedule("Can you remind me to ring İ in 5 minutes?").unwrap();
        assert_eq!(parsed.command, "ring İ");
    }

    #[test]
    fn parses_polite_remind_me_to_task_in_minutes() {
        let parsed = parse_schedule("Can you remind me to stretch in 50 minutes?").unwrap();
        assert_eq!(parsed.command, "stretch");
        assert_eq!(parsed.delay_minutes, Some(50));
        assert_eq!(parsed.repeat, "once");

        let sv = parse_schedule("Kan du påminna mig att dricka vatten om 15 minuter?").unwrap();
        assert_eq!(sv.command, "dricka vatten");
        assert_eq!(sv.delay_minutes, Some(15));
    }
}
