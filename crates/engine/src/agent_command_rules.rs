//! Session command rules for the coding agent's `run_command` tool.
//!
//! The default stays unchanged: every command waits for an explicit approval.
//! When the user approves a command with "Allow in this session", the exact
//! program, arguments and working directory are remembered for that agent
//! session. A later call runs without asking only when it is byte-for-byte the
//! same call, the command is eligible for a rule, and the rule is still active.
//!
//! Eligibility is deliberately narrow. Deletion, `git push`, network access,
//! shells, wrappers and any argument that a shell could expand or chain are
//! never covered by a rule, so such a call always asks again.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Longest command line (program plus arguments) a rule may cover.
const RULE_COMMAND_LIMIT: usize = 4_096;
/// Most rules one session may hold.
pub(crate) const SESSION_RULE_LIMIT: usize = 64;

/// Programs that delete files or directories.
const DELETION_PROGRAMS: &[&str] = &[
    "rm",
    "rmdir",
    "unlink",
    "shred",
    "srm",
    "del",
    "erase",
    "rd",
    "remove-item",
    "ri",
    "trash",
    "trash-put",
    "gio",
    "mv",
    "move",
    "move-item",
    "rename",
    "truncate",
];

/// Programs whose main purpose is network access.
const NETWORK_PROGRAMS: &[&str] = &[
    "curl",
    "wget",
    "wget2",
    "ssh",
    "scp",
    "sftp",
    "rsync",
    "ftp",
    "tftp",
    "telnet",
    "nc",
    "ncat",
    "netcat",
    "socat",
    "ping",
    "ping6",
    "dig",
    "nslookup",
    "host",
    "whois",
    "nmap",
    "mtr",
    "traceroute",
    "tracepath",
    "http",
    "https",
    "xh",
    "aria2c",
    "axel",
    "invoke-webrequest",
    "invoke-restmethod",
    "iwr",
    "irm",
    "git-remote-http",
    "git-remote-https",
];

/// Package managers and build tools whose network subcommands always ask.
const NETWORK_SUBCOMMANDS: &[(&str, &[&str])] = &[
    (
        "git",
        &[
            "clone",
            "fetch",
            "pull",
            "push",
            "remote",
            "ls-remote",
            "submodule",
        ],
    ),
    (
        "npm",
        &[
            "install",
            "i",
            "ci",
            "add",
            "update",
            "up",
            "upgrade",
            "publish",
            "unpublish",
            "audit",
            "outdated",
            "view",
            "info",
            "pack",
            "link",
            "dedupe",
            "fund",
            "login",
            "exec",
            "x",
            "create",
            "init",
        ],
    ),
    (
        "pnpm",
        &[
            "install", "i", "add", "update", "up", "publish", "fetch", "dlx", "create", "audit",
            "outdated", "link", "import", "deploy",
        ],
    ),
    (
        "yarn",
        &[
            "install", "add", "upgrade", "up", "publish", "dlx", "create", "import", "audit",
            "outdated", "npm",
        ],
    ),
    ("bun", &["install", "i", "add", "update", "publish", "x"]),
    ("npx", &["*"]),
    ("bunx", &["*"]),
    ("pnpx", &["*"]),
    (
        "cargo",
        &[
            "install", "publish", "fetch", "update", "search", "login", "owner", "yank", "upgrade",
            "add", "vendor",
        ],
    ),
    ("pip", &["install", "download", "wheel", "search", "index"]),
    ("pip3", &["install", "download", "wheel", "search", "index"]),
    ("uv", &["pip", "sync", "add", "lock", "tool", "publish"]),
    ("poetry", &["install", "update", "add", "publish", "lock"]),
    ("pipenv", &["install", "update", "sync", "lock"]),
    ("go", &["get", "install", "mod", "work"]),
    ("gem", &["install", "update", "fetch", "push", "yank"]),
    ("bundle", &["install", "update", "package"]),
    ("bundler", &["install", "update"]),
    (
        "composer",
        &["install", "update", "require", "create-project"],
    ),
    ("dotnet", &["restore", "add", "nuget", "tool", "publish"]),
    ("mvn", &["dependency:get", "deploy"]),
    ("gradle", &["--refresh-dependencies"]),
    ("brew", &["install", "update", "upgrade", "fetch"]),
    ("apt", &["install", "update", "upgrade", "download"]),
    ("apt-get", &["install", "update", "upgrade", "download"]),
    ("dnf", &["install", "update", "upgrade"]),
    ("yum", &["install", "update", "upgrade"]),
    ("pacman", &["-S", "-Sy", "-Syu", "-U"]),
    ("nix", &["build", "run", "shell", "develop", "profile"]),
    ("nix-shell", &["*"]),
    ("deno", &["install", "upgrade", "publish", "cache"]),
    ("rustup", &["update", "install", "toolchain"]),
];

/// Shells, interpreters and wrappers that can run another command. A rule
/// never covers them, because the visible arguments do not show what runs.
const WRAPPER_PROGRAMS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "dash",
    "fish",
    "ksh",
    "csh",
    "tcsh",
    "ash",
    "mksh",
    "busybox",
    "cmd",
    "cmd.exe",
    "powershell",
    "powershell.exe",
    "pwsh",
    "pwsh.exe",
    "wsl",
    "env",
    "xargs",
    "sudo",
    "doas",
    "su",
    "runuser",
    "pkexec",
    "nohup",
    "setsid",
    "timeout",
    "nice",
    "ionice",
    "chrt",
    "taskset",
    "stdbuf",
    "time",
    "watch",
    "script",
    "flock",
    "chroot",
    "unshare",
    "nsenter",
    "systemd-run",
    "flatpak-spawn",
    "distrobox",
    "toolbox",
    "docker",
    "podman",
    "make",
    "gmake",
    "just",
    "task",
    "invoke-expression",
    "iex",
    "start-process",
    "eval",
    "exec",
    "source",
    ".",
    "command",
    "builtin",
    "parallel",
    "find",
    "awk",
    "gawk",
    "sed",
    "perl",
    "ruby",
    "php",
    "lua",
    "node",
    "nodejs",
    "deno",
    "bun",
    "python",
    "python2",
    "python3",
    "py",
    "osascript",
    "ssh",
    "screen",
    "tmux",
    "expect",
    "tclsh",
    "wish",
    "Rscript",
    "rscript",
    "java",
    "dotnet-script",
    "csi",
    "npm",
    "pnpm",
    "yarn",
    "npx",
    "cargo-script",
];

/// Interpreter flags that run inline code.
const INLINE_CODE_FLAGS: &[&str] = &[
    "-c",
    "-e",
    "-E",
    "--eval",
    "-p",
    "--print",
    "-r",
    "--require",
    "--command",
    "-command",
    "/c",
    "/k",
    "-encodedcommand",
    "-enc",
    "-ec",
];

/// Why a command can never be covered by a session rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleBlock {
    pub reason: String,
}

/// One exact command the user allowed for the rest of an agent session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCommandRule {
    pub id: String,
    pub session_id: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub created_at_ms: i64,
}

/// Human-readable command line for lists and messages.
pub fn describe_command(program: &str, args: &[String]) -> String {
    let mut text = program.to_owned();
    for argument in args {
        text.push(' ');
        if argument.is_empty()
            || argument
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\'))
        {
            text.push_str(&format!("{argument:?}"));
        } else {
            text.push_str(argument);
        }
    }
    text
}

/// Lower-case program name without directories or a Windows extension.
fn program_name(program: &str) -> String {
    let trimmed = program.trim().trim_matches('"');
    let base = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .to_ascii_lowercase();
    for extension in [".exe", ".cmd", ".bat", ".com", ".ps1"] {
        if let Some(stripped) = base.strip_suffix(extension) {
            return stripped.to_owned();
        }
    }
    base
}

fn contains_control(text: &str) -> bool {
    text.chars().any(|c| c.is_control())
}

/// Characters a shell, `cmd.exe` or PowerShell would treat specially. A rule
/// only covers plain words, so a chained or expanded call never matches one.
fn shell_special(text: &str) -> Option<char> {
    text.chars().find(|c| {
        matches!(
            c,
            ';' | '&'
                | '|'
                | '$'
                | '`'
                | '('
                | ')'
                | '<'
                | '>'
                | '*'
                | '?'
                | '['
                | ']'
                | '{'
                | '}'
                | '~'
                | '!'
                | '#'
                | '\\'
                | '"'
                | '\''
                | '%'
                | '^'
                | '@'
                | '\n'
                | '\r'
        )
    })
}

/// The git subcommand after global options such as `-C <dir>` or `-c key=value`.
fn git_subcommand(lowered: &[String]) -> Option<&str> {
    let mut index = 0;
    while let Some(argument) = lowered.get(index) {
        if matches!(
            argument.as_str(),
            "-c" | "-C" | "--git-dir" | "--work-tree" | "--namespace"
        ) {
            index += 2;
        } else if argument.starts_with('-') {
            index += 1;
        } else {
            return Some(argument.as_str());
        }
    }
    None
}

fn block(reason: impl Into<String>) -> Option<RuleBlock> {
    Some(RuleBlock {
        reason: reason.into(),
    })
}

/// Returns why `program args` can never be allowed for a whole session, or
/// `None` when an exact rule may cover it. `resolved` is the absolute program
/// path the engine would run, when it could be resolved.
pub fn rule_block(program: &str, args: &[String], resolved: Option<&Path>) -> Option<RuleBlock> {
    let name = program_name(program);
    if name.is_empty() {
        return block("the program name is empty");
    }
    let resolved_name = resolved
        .and_then(|path| path.file_name())
        .and_then(|name| name.to_str())
        .map(program_name);
    if contains_control(program) || args.iter().any(|argument| contains_control(argument)) {
        return block("the command contains control characters");
    }
    let length = program.len()
        + args
            .iter()
            .map(|argument| argument.len() + 1)
            .sum::<usize>();
    if length > RULE_COMMAND_LIMIT {
        return block("the command is too long for a session rule");
    }
    // Path separators and a Windows drive colon are fine in a program path.
    let program_special = shell_special(program).filter(|c| !matches!(c, '\\' | ':'));
    if let Some(character) = program_special {
        return block(format!(
            "the program contains {character:?}, which a shell could expand"
        ));
    }
    for argument in args {
        if let Some(character) = shell_special(argument) {
            return block(format!(
                "the argument {argument:?} contains {character:?}; chained commands and shell expansion always ask"
            ));
        }
    }
    let names: Vec<&str> = std::iter::once(name.as_str())
        .chain(resolved_name.as_deref())
        .collect();
    for candidate in &names {
        if DELETION_PROGRAMS.contains(candidate) {
            return block("commands that delete, move or truncate files always ask");
        }
    }
    let first = args.first().map(|argument| argument.to_ascii_lowercase());
    let lowered: Vec<String> = args
        .iter()
        .map(|argument| argument.to_ascii_lowercase())
        .collect();
    for candidate in &names {
        if *candidate == "git" {
            let subcommand = git_subcommand(&lowered);
            if subcommand == Some("push") {
                return block("git push always asks");
            }
            if matches!(
                subcommand,
                Some(
                    "clean"
                        | "reset"
                        | "checkout"
                        | "restore"
                        | "rm"
                        | "stash"
                        | "branch"
                        | "tag"
                        | "gc"
                        | "prune"
                        | "worktree"
                        | "rebase"
                        | "filter-branch"
                        | "reflog"
                        | "update-ref"
                        | "config"
                )
            ) {
                return block(
                    "git commands that can discard work or change configuration always ask",
                );
            }
        }
        if NETWORK_PROGRAMS.contains(candidate) {
            return block("commands that use the network always ask");
        }
        for (tool, subcommands) in NETWORK_SUBCOMMANDS {
            if tool != candidate {
                continue;
            }
            if subcommands.contains(&"*")
                || subcommands
                    .iter()
                    .any(|subcommand| lowered.iter().any(|argument| argument == subcommand))
            {
                return block("commands that may download or publish over the network always ask");
            }
        }
        if *candidate == "cargo" && lowered.iter().any(|argument| argument == "--offline") {
            // `--offline` does not make install or publish local.
            if lowered
                .iter()
                .any(|argument| matches!(argument.as_str(), "install" | "publish" | "login"))
            {
                return block("cargo install and publish always ask");
            }
        }
    }
    for candidate in &names {
        if WRAPPER_PROGRAMS.contains(candidate) {
            // Package managers stay eligible for plain local subcommands such
            // as `npm test` or `cargo test`; their network subcommands were
            // already refused above.
            if matches!(*candidate, "npm" | "pnpm" | "yarn") {
                continue;
            }
            if matches!(
                *candidate,
                "node" | "nodejs" | "python" | "python3" | "deno" | "bun"
            ) && !lowered
                .iter()
                .any(|argument| INLINE_CODE_FLAGS.contains(&argument.as_str()))
                && !lowered.iter().any(|argument| argument == "-m")
            {
                // Running a script file is a plain command; inline code is not.
                continue;
            }
            return block(format!(
                "{candidate} can run other commands, so it always asks"
            ));
        }
    }
    if lowered
        .iter()
        .any(|argument| INLINE_CODE_FLAGS.contains(&argument.as_str()))
        && names.iter().any(|candidate| {
            matches!(
                *candidate,
                "node" | "nodejs" | "python" | "python3" | "deno" | "bun" | "perl" | "ruby"
            )
        })
    {
        return block("inline code always asks");
    }
    if first.as_deref() == Some("--eval") {
        return block("inline code always asks");
    }
    if args.iter().any(|argument| {
        let lowered = argument.to_ascii_lowercase();
        lowered == "--delete"
            || lowered == "--remove"
            || lowered.starts_with("--delete=")
            || lowered == "-delete"
            || lowered == "--force-delete"
    }) {
        return block("arguments that delete files always ask");
    }
    None
}

/// A command whose approval card is open and may become a session rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingRuleOffer {
    pub session_id: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
}

/// In-memory session rules. Rules live only while the app runs and end with
/// their session, which keeps "allow in this session" literal.
#[derive(Default)]
pub(crate) struct SessionRuleBook {
    rules: Mutex<BTreeMap<String, Vec<SessionCommandRule>>>,
    offers: Mutex<BTreeMap<String, PendingRuleOffer>>,
}

impl SessionRuleBook {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Vec<SessionCommandRule>>> {
        self.rules
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The active rule that exactly matches this call, if any.
    pub(crate) fn matching(
        &self,
        session_id: &str,
        program: &str,
        args: &[String],
        cwd: &str,
    ) -> Option<SessionCommandRule> {
        self.lock().get(session_id).and_then(|rules| {
            rules
                .iter()
                .find(|rule| rule.program == program && rule.args == args && rule.cwd == cwd)
                .cloned()
        })
    }

    pub(crate) fn list(&self, session_id: &str) -> Vec<SessionCommandRule> {
        self.lock().get(session_id).cloned().unwrap_or_default()
    }

    /// Adds a rule unless the same exact call is already allowed. Returns the
    /// stored rule, or an error when the session already holds the limit.
    pub(crate) fn add(&self, rule: SessionCommandRule) -> Result<SessionCommandRule, String> {
        let mut book = self.lock();
        let rules = book.entry(rule.session_id.clone()).or_default();
        if let Some(existing) = rules.iter().find(|existing| {
            existing.program == rule.program
                && existing.args == rule.args
                && existing.cwd == rule.cwd
        }) {
            return Ok(existing.clone());
        }
        if rules.len() >= SESSION_RULE_LIMIT {
            return Err(format!(
                "this session already has {SESSION_RULE_LIMIT} command rules; revoke one first"
            ));
        }
        rules.push(rule.clone());
        Ok(rule)
    }

    pub(crate) fn revoke(&self, session_id: &str, rule_id: &str) -> bool {
        let mut book = self.lock();
        let Some(rules) = book.get_mut(session_id) else {
            return false;
        };
        let before = rules.len();
        rules.retain(|rule| rule.id != rule_id);
        let removed = rules.len() != before;
        if rules.is_empty() {
            book.remove(session_id);
        }
        removed
    }

    pub(crate) fn clear_session(&self, session_id: &str) {
        self.lock().remove(session_id);
        self.offers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .retain(|_, offer| offer.session_id != session_id);
    }

    pub(crate) fn offer(&self, call_id: &str, offer: PendingRuleOffer) {
        self.offers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(call_id.to_owned(), offer);
    }

    pub(crate) fn withdraw_offer(&self, call_id: &str) -> Option<PendingRuleOffer> {
        self.offers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(call_id)
    }
}

/// Rule management for the Agent panel.
impl crate::engine::Engine {
    fn command_rule_session(&self, session_id: &str) -> Result<(), crate::error::EngineError> {
        self.agent_store()
            .agent_session(session_id)?
            .map(|_| ())
            .ok_or_else(|| {
                crate::error::EngineError::Agent(format!("session not found: {session_id}"))
            })
    }

    /// Commands the user allowed for the rest of this agent session.
    pub fn agent_session_command_rules(
        &self,
        session_id: &str,
    ) -> Result<Vec<SessionCommandRule>, crate::error::EngineError> {
        self.command_rule_session(session_id)?;
        Ok(self.inner.command_rules.list(session_id))
    }

    /// Removes one session rule. The command asks again on its next call.
    pub fn agent_revoke_session_command_rule(
        &self,
        session_id: &str,
        rule_id: &str,
    ) -> Result<bool, crate::error::EngineError> {
        self.command_rule_session(session_id)?;
        Ok(self.inner.command_rules.revoke(session_id, rule_id))
    }

    /// Approves the pending command and allows the exact same call for the
    /// rest of the session. The engine re-checks eligibility itself; the
    /// approval card is not trusted for that decision.
    pub fn agent_allow_command_for_session(
        &self,
        call_id: &str,
    ) -> Result<SessionCommandRule, crate::error::EngineError> {
        use crate::error::EngineError;
        let offer = self
            .inner
            .command_rules
            .withdraw_offer(call_id)
            .ok_or_else(|| {
                EngineError::Agent(
                    "this approval cannot be allowed for the session; use Approve or Deny"
                        .to_owned(),
                )
            })?;
        let resolved = crate::agent::resolve_agent_program(Path::new(&offer.cwd), &offer.program);
        if let Some(block) = rule_block(
            &offer.program,
            &offer.args,
            resolved.is_file().then_some(resolved.as_path()),
        ) {
            // Put the offer back so the user can still Approve or Deny.
            self.inner.command_rules.offer(call_id, offer);
            return Err(EngineError::Agent(block.reason));
        }
        if !crate::agent_sandbox::rules_can_skip_approval() {
            self.inner.command_rules.offer(call_id, offer);
            return Err(EngineError::Agent(
                crate::agent_sandbox::sandbox_status().detail,
            ));
        }
        let rule = SessionCommandRule {
            id: uuid::Uuid::new_v4().to_string(),
            session_id: offer.session_id.clone(),
            program: offer.program.clone(),
            args: offer.args.clone(),
            cwd: offer.cwd.clone(),
            created_at_ms: crate::agent::now_ms(),
        };
        let stored = match self.inner.command_rules.add(rule) {
            Ok(stored) => stored,
            Err(message) => {
                self.inner.command_rules.offer(call_id, offer);
                return Err(EngineError::Agent(message));
            }
        };
        if let Err(error) =
            self.agent_approve(call_id, crate::agent::AgentApprovalDecision::Approve)
        {
            self.inner
                .command_rules
                .revoke(&stored.session_id, &stored.id);
            return Err(error);
        }
        Ok(stored)
    }

    /// Whether session rules can apply on this computer, and why not.
    pub fn agent_sandbox_status(&self) -> crate::agent_sandbox::SandboxStatus {
        crate::agent_sandbox::sandbox_status()
    }
}

pub(crate) type SharedRuleBook = Arc<SessionRuleBook>;

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn plain_test_and_build_commands_are_eligible() {
        for (program, arguments) in [
            ("cargo", vec!["test"]),
            ("cargo", vec!["test", "--workspace"]),
            ("npm", vec!["test"]),
            ("npm", vec!["run", "build"]),
            ("npx-not", vec![]),
            ("ls", vec!["-la"]),
            ("python3", vec!["scripts/check.py"]),
            ("node", vec!["scripts/check.js"]),
            ("/usr/bin/grep", vec!["-n", "needle", "src/app.js"]),
            ("C:\\Tools\\rg.EXE", vec!["needle"]),
            ("C:\\Program Files\\tool.exe", vec!["--version"]),
        ] {
            assert_eq!(
                rule_block(program, &args(&arguments), None),
                None,
                "{program}"
            );
        }
    }

    #[test]
    fn deletion_git_push_and_network_always_ask() {
        for (program, arguments) in [
            ("rm", vec!["-rf", "build"]),
            ("/bin/rm", vec!["file"]),
            ("RM.EXE", vec!["file"]),
            ("git", vec!["push"]),
            ("git", vec!["push", "origin", "main"]),
            ("git", vec!["-C", "dir", "push"]),
            ("git", vec!["fetch"]),
            ("git", vec!["clean", "-fdx"]),
            ("curl", vec!["https://example.com"]),
            ("wget", vec!["https://example.com"]),
            ("npm", vec!["install"]),
            ("npm", vec!["ci"]),
            ("npx", vec!["cowsay"]),
            ("cargo", vec!["fetch"]),
            ("pip", vec!["install", "requests"]),
            ("ssh", vec!["host"]),
        ] {
            assert!(
                rule_block(program, &args(&arguments), None).is_some(),
                "{program} {arguments:?} must always ask"
            );
        }
    }

    #[test]
    fn chains_expansion_and_wrappers_never_get_a_rule() {
        for (program, arguments) in [
            ("cargo", vec!["test", "&&", "rm", "-rf", "/"]),
            ("cargo", vec!["test; rm -rf /"]),
            ("cargo", vec!["test", "|", "sh"]),
            ("echo", vec!["$(rm -rf ~)"]),
            ("echo", vec!["`id`"]),
            ("ls", vec!["*"]),
            ("cat", vec!["~/secrets"]),
            ("echo", vec!["$HOME"]),
            ("echo", vec!["%USERPROFILE%"]),
            ("bash", vec!["-lc", "cargo test"]),
            ("sh", vec!["-c", "cargo test"]),
            ("/bin/bash", vec!["cargo test"]),
            ("env", vec!["cargo", "test"]),
            ("xargs", vec!["cargo"]),
            ("sudo", vec!["cargo", "test"]),
            ("timeout", vec!["10", "cargo", "test"]),
            ("nohup", vec!["cargo", "test"]),
            ("make", vec!["test"]),
            ("find", vec![".", "-name", "x"]),
            ("python3", vec!["-c", "print(1)"]),
            ("node", vec!["-e", "1"]),
            ("cmd", vec!["/c", "dir"]),
            ("powershell", vec!["-Command", "dir"]),
            ("cargo", vec!["test\nrm -rf /"]),
        ] {
            assert!(
                rule_block(program, &args(&arguments), None).is_some(),
                "{program} {arguments:?} must not be eligible"
            );
        }
    }

    #[test]
    fn a_resolved_wrapper_behind_an_innocent_name_is_refused() {
        let resolved = Path::new("/usr/bin/bash");
        assert!(rule_block("check", &args(&["--fast"]), Some(resolved)).is_some());
        let rm = Path::new("/usr/bin/rm");
        assert!(rule_block("cleanup", &args(&["build"]), Some(rm)).is_some());
    }

    #[test]
    fn rules_match_only_the_exact_call_and_can_be_revoked() {
        let book = SessionRuleBook::default();
        let rule = book
            .add(SessionCommandRule {
                id: "rule-1".to_owned(),
                session_id: "s1".to_owned(),
                program: "cargo".to_owned(),
                args: args(&["test"]),
                cwd: "/repo".to_owned(),
                created_at_ms: 1,
            })
            .unwrap();
        assert!(
            book.matching("s1", "cargo", &args(&["test"]), "/repo")
                .is_some()
        );
        // Bypass attempts: extra arguments, another program, another directory,
        // another session, or a chained variant never match.
        assert!(
            book.matching("s1", "cargo", &args(&["test", "--all"]), "/repo")
                .is_none()
        );
        assert!(
            book.matching("s1", "cargo", &args(&["test;rm"]), "/repo")
                .is_none()
        );
        assert!(
            book.matching("s1", "/usr/bin/cargo", &args(&["test"]), "/repo")
                .is_none()
        );
        assert!(
            book.matching("s1", "cargo", &args(&["test"]), "/other")
                .is_none()
        );
        assert!(
            book.matching("s2", "cargo", &args(&["test"]), "/repo")
                .is_none()
        );
        assert!(
            book.matching("s1", "CARGO", &args(&["test"]), "/repo")
                .is_none()
        );
        assert_eq!(book.list("s1"), vec![rule.clone()]);
        assert!(book.revoke("s1", &rule.id));
        assert!(!book.revoke("s1", &rule.id));
        assert!(
            book.matching("s1", "cargo", &args(&["test"]), "/repo")
                .is_none()
        );
    }

    #[test]
    fn describe_command_quotes_arguments_with_spaces() {
        assert_eq!(
            describe_command("cargo", &args(&["test", "my test"])),
            "cargo test \"my test\""
        );
    }
}
