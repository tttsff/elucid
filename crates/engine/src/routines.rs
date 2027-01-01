//! Custom voice routines: "when I say good morning, open Firefox and open YouTube".
//!
//! Stored locally in `app_settings` (`voice.routines.v1`), executed with zero AI
//! calls through the same deterministic desktop rules as direct voice commands.

use crate::desktop::{Done, Speech, Step};
use crate::engine::Engine;
use crate::error::EngineError;
use crate::schedule::{find_ignoring_case, length_ignoring_case};
use serde::{Deserialize, Serialize};

const SETTINGS_KEY: &str = "voice.routines.v1";
const MAX_ROUTINES: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceRoutine {
    pub id: String,
    pub trigger: String,
    pub steps: Vec<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRoutine {
    pub trigger: String,
    pub steps: Vec<String>,
}

fn clean_phrase(raw: &str) -> String {
    raw.trim()
        .trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '“' | '”' | '‘' | '’' | ',' | '.' | '!' | '?'
            )
        })
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn split_steps(raw: &str) -> Vec<String> {
    let mut normalized = raw.trim().trim_end_matches(['.', '!', '?']).to_owned();
    for sep in [
        " and then ",
        " och sedan ",
        " och sen ",
        " then ",
        " sedan ",
        " sen ",
        " and ",
        " och ",
        ";",
        ",",
    ] {
        normalized = normalized.replace(sep, "\n");
    }
    normalized
        .lines()
        .map(clean_phrase)
        .filter(|s| !s.is_empty())
        .take(8)
        .collect()
}

/// Parse `"when I say <trigger>, <step 1> and then <step 2>"` (EN/SV).
pub fn parse_routine(text: &str) -> Option<ParsedRoutine> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 400 {
        return None;
    }
    let leads = [
        "when i say ",
        "whenever i say ",
        "if i say ",
        "när jag säger ",
        "nar jag sager ",
        "om jag säger ",
        "varje gång jag säger ",
    ];
    let lead = leads
        .iter()
        .find_map(|lead| length_ignoring_case(trimmed, lead))?;
    let rest = trimmed[lead..].trim();
    // Split trigger from actions on the first comma, colon, " -> ", or " do "/" gör ".
    let split = [",", ":", " -> ", " => "]
        .iter()
        .filter_map(|sep| rest.find(sep).map(|idx| (idx, sep.len())))
        .min_by_key(|(idx, _)| *idx)
        .or_else(|| {
            [" do ", " gör ", " gor "]
                .iter()
                .filter_map(|sep| find_ignoring_case(rest, sep))
                .min_by_key(|(idx, _)| *idx)
        })?;
    let trigger = clean_phrase(&rest[..split.0]);
    let steps = split_steps(&rest[split.0 + split.1..]);
    if trigger.len() < 2 || steps.is_empty() {
        return None;
    }
    Some(ParsedRoutine { trigger, steps })
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn store_of(engine: &Engine) -> Result<Vec<VoiceRoutine>, EngineError> {
    let Some(raw) = engine.agent_store().app_setting(SETTINGS_KEY)? else {
        return Ok(Vec::new());
    };
    Ok(serde_json::from_str(&raw).unwrap_or_default())
}

fn save(engine: &Engine, routines: &[VoiceRoutine]) -> Result<(), EngineError> {
    let json = serde_json::to_string(routines)
        .map_err(|e| EngineError::Voice(format!("Failed serializing routines: {e}")))?;
    engine.agent_store().set_app_setting(SETTINGS_KEY, &json)?;
    Ok(())
}

impl Engine {
    pub fn list_routines(&self) -> Result<Vec<VoiceRoutine>, EngineError> {
        store_of(self)
    }

    pub fn add_routine(
        &self,
        trigger: &str,
        steps: Vec<String>,
    ) -> Result<VoiceRoutine, EngineError> {
        let trigger = clean_phrase(trigger);
        if trigger.len() < 2 {
            return Err(EngineError::Voice(
                "Routine trigger must be at least 2 characters.".to_owned(),
            ));
        }
        let steps: Vec<String> = steps
            .into_iter()
            .map(|s| clean_phrase(&s))
            .filter(|s| !s.is_empty())
            .take(8)
            .collect();
        if steps.is_empty() {
            return Err(EngineError::Voice(
                "Routine needs at least one step.".to_owned(),
            ));
        }
        let mut routines = store_of(self)?;
        let key = trigger.to_lowercase();
        routines.retain(|r| r.trigger.to_lowercase() != key);
        let routine = VoiceRoutine {
            id: uuid::Uuid::new_v4().to_string(),
            trigger,
            steps,
            created_at_ms: now_ms(),
        };
        while routines.len() >= MAX_ROUTINES {
            routines.remove(0);
        }
        routines.push(routine.clone());
        save(self, &routines)?;
        Ok(routine)
    }

    pub fn remove_routine(&self, id: &str) -> Result<bool, EngineError> {
        let mut routines = store_of(self)?;
        let before = routines.len();
        routines.retain(|r| r.id != id);
        let removed = routines.len() != before;
        if removed {
            save(self, &routines)?;
        }
        Ok(removed)
    }

    /// If `text` defines or triggers a saved voice routine, run it and return `Done`.
    pub(crate) fn handle_routine_from_text(&self, text: &str, speech: Speech) -> Option<Done> {
        if let Some(parsed) = parse_routine(text) {
            return match self.add_routine(&parsed.trigger, parsed.steps.clone()) {
                Ok(saved) => {
                    let count = saved.steps.len();
                    let spoken = match speech {
                        Speech::Swedish => {
                            format!("Sparade rutinen ”{}” med {} steg.", saved.trigger, count)
                        }
                        Speech::English => format!(
                            "Saved routine \"{}\" with {} step{}.",
                            saved.trigger,
                            count,
                            if count == 1 { "" } else { "s" }
                        ),
                    };
                    Some(Done {
                        label: spoken.clone(),
                        spoken,
                    })
                }
                Err(error) => Some(Done {
                    label: "Routine".to_owned(),
                    spoken: error.to_string(),
                }),
            };
        }
        let wanted = clean_phrase(text).to_lowercase();
        if wanted.is_empty() {
            return None;
        }
        let routine = store_of(self)
            .ok()?
            .into_iter()
            .find(|r| r.trigger.to_lowercase() == wanted)?;
        let desktop = self.desktop();
        let mut labels = Vec::new();
        for step_text in &routine.steps {
            let plan = desktop.plan(step_text);
            for step in &plan.steps {
                if matches!(step, Step::Control(_)) {
                    continue;
                }
                if let Ok(done) = crate::desktop::run(step, speech)
                    && !done.label.is_empty()
                {
                    labels.push(done.label);
                }
            }
        }
        let spoken = match speech {
            Speech::Swedish => format!("Körde rutinen ”{}”.", routine.trigger),
            Speech::English => format!("Ran routine \"{}\".", routine.trigger),
        };
        let label = if labels.is_empty() {
            spoken.clone()
        } else {
            labels.join(" · ")
        };
        Some(Done { label, spoken })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_english_and_swedish_routines() {
        let en =
            parse_routine("When I say good morning, open Firefox and then open YouTube.").unwrap();
        assert_eq!(en.trigger, "good morning");
        assert_eq!(en.steps, vec!["open Firefox", "open YouTube"]);

        let sv = parse_routine("När jag säger god morgon, öppna Firefox och sätt volymen på 30")
            .unwrap();
        assert_eq!(sv.trigger, "god morgon");
        assert_eq!(sv.steps, vec!["öppna Firefox", "sätt volymen på 30"]);
    }

    #[test]
    fn letters_that_change_length_in_lowercase_keep_the_split_in_place() {
        let parsed = parse_routine("When I say ẞ do open Firefox").unwrap();
        assert_eq!(parsed.trigger, "ẞ");
        assert_eq!(parsed.steps, vec!["open Firefox"]);
        let parsed = parse_routine("When I say İİ good night DO open Firefox").unwrap();
        assert_eq!(parsed.trigger, "İİ good night");
        assert_eq!(parsed.steps, vec!["open Firefox"]);
    }

    #[test]
    fn ignores_ordinary_sentences() {
        assert!(parse_routine("What is the weather today?").is_none());
        assert!(parse_routine("Open Firefox").is_none());
        assert!(parse_routine("When I say hi").is_none());
    }
}
