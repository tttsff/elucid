//! Full computer control for voice mode (and future desktop agent flows).
//!
//! Designed to work with zero `unsafe` Rust and zero mandatory external
//! automation daemons:
//! - On Linux Wayland/Hyprland: `hyprctl repl` for window inspection/control,
//!   `/dev/uinput` (via a tiny stdlib Python helper passed JSON on stdin) for
//!   exact absolute mouse positioning and keyboard shortcuts, `wl-copy` /
//!   `wl-paste` for layout-independent Unicode typing & clipboard access, and
//!   `grim -s 1` + `tesseract tsv` for reading screen text with clickable
//!   logical coordinates.
//! - Fallbacks: `wtype`, `ydotool`, `xdotool`, `xclip` on Linux; `osascript`,
//!   `pbcopy`, `pbpaste`, `screencapture` on macOS.

use crate::desktop::on_path;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const MAX_SHELL_OUTPUT_BYTES: usize = 24_000;
const MAX_LOCAL_FILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_OCR_ITEMS: usize = 160;
const DEFAULT_SHELL_TIMEOUT_SECS: u64 = 120;
const MAX_SHELL_TIMEOUT_SECS: u64 = 300;

/// What desktop control backends are available right now on this computer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ComputerCapabilities {
    pub shell: bool,
    pub local_files: bool,
    pub input: bool,
    pub input_backend: Option<String>,
    pub clipboard: bool,
    pub window_control: bool,
    pub screen_text: bool,
    pub camera: bool,
    pub camera_device: Option<String>,
    pub desktop_summary: String,
}

pub fn capabilities() -> ComputerCapabilities {
    let shell = on_path("bash").is_some() || on_path("sh").is_some();
    let input_backend = detect_input_backend();
    let clipboard = if cfg!(target_os = "macos") {
        on_path("pbcopy").is_some() && on_path("pbpaste").is_some()
    } else {
        (on_path("wl-copy").is_some() && on_path("wl-paste").is_some())
            || (on_path("xclip").is_some() && std::env::var_os("DISPLAY").is_some())
    };
    let window_control = if cfg!(target_os = "macos") {
        on_path("osascript").is_some()
    } else {
        on_hyprland()
    };
    let screen_text = if cfg!(target_os = "macos") {
        on_path("screencapture").is_some() && on_path("tesseract").is_some()
    } else {
        on_path("grim").is_some() && on_path("tesseract").is_some()
    };
    let mut parts = Vec::new();
    if shell {
        parts.push("shell");
    }
    if input_backend.is_some() {
        parts.push("keyboard & mouse");
    }
    if window_control {
        parts.push("windows");
    }
    if clipboard {
        parts.push("clipboard");
    }
    if screen_text {
        parts.push("screen OCR");
    }
    let cameras = list_cameras();
    let camera = !cameras.is_empty() && on_path("ffmpeg").is_some();
    let camera_device = cameras.first().map(|c| c.name.clone());
    if camera {
        parts.push("camera");
    }
    ComputerCapabilities {
        shell,
        local_files: true,
        input: input_backend.is_some(),
        input_backend,
        clipboard,
        window_control,
        screen_text,
        camera,
        camera_device,
        desktop_summary: parts.join(", "),
    }
}

fn detect_input_backend() -> Option<String> {
    if cfg!(target_os = "macos") {
        return on_path("osascript").map(|_| "osascript".to_owned());
    }
    if uinput_writable() && on_path("python3").is_some() {
        return Some("uinput".to_owned());
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() && on_path("wtype").is_some() {
        return Some("wtype".to_owned());
    }
    if on_path("ydotool").is_some() {
        return Some("ydotool".to_owned());
    }
    if std::env::var_os("DISPLAY").is_some() && on_path("xdotool").is_some() {
        return Some("xdotool".to_owned());
    }
    None
}

fn uinput_writable() -> bool {
    std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/uinput")
        .is_ok()
}

fn on_hyprland() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() && on_path("hyprctl").is_some()
}

fn run_output(program: &str, args: &[&str]) -> Option<String> {
    let out = engine_env::command(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn hyprland(script: &str) -> Result<String, String> {
    if !on_hyprland() {
        return Err("Hyprland window control is not available on this desktop.".to_owned());
    }
    let out = engine_env::command("hyprctl")
        .args(["repl", script])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed to run hyprctl: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    if out.status.success() {
        Ok(stdout)
    } else if !stderr.is_empty() {
        Err(stderr)
    } else {
        Err(stdout)
    }
}

/// Expand leading `~` or `~/` to the user's home folder.
pub(crate) fn expand_user_path(raw: &str, base: &Path) -> PathBuf {
    let expanded = if raw == "~" {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(raw))
    } else if let Some(rest) = raw.strip_prefix("~/") {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(rest))
            .unwrap_or_else(|| PathBuf::from(raw))
    } else {
        PathBuf::from(raw)
    };
    if expanded.is_absolute() {
        expanded
    } else {
        base.join(expanded)
    }
}

/// Known terminal emulator window classes (use Ctrl+Shift+V for paste).
pub(crate) fn is_terminal_class(class: &str) -> bool {
    let c = class.trim().to_ascii_lowercase();
    matches!(
        c.as_str(),
        "kitty"
            | "alacritty"
            | "foot"
            | "footclient"
            | "wezterm"
            | "org.wezfurlong.wezterm"
            | "konsole"
            | "org.kde.konsole"
            | "gnome-terminal"
            | "gnome-terminal-server"
            | "org.gnome.console"
            | "kgx"
            | "xterm"
            | "uxterm"
            | "urxvt"
            | "rxvt"
            | "tilix"
            | "terminator"
            | "ghostty"
            | "com.mitchellh.ghostty"
            | "warp"
            | "st"
            | "rio"
    ) || c.contains("terminal")
}

// ---------------------------------------------------------------------------
// Shell execution
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct ShellResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub cancelled: bool,
}

pub(crate) fn run_shell_command(
    command: &str,
    cwd: &Path,
    timeout_secs: Option<u64>,
    cancel: Option<&AtomicBool>,
) -> Result<ShellResult, String> {
    let shell = on_path("bash")
        .or_else(|| on_path("sh"))
        .ok_or_else(|| "No shell (bash or sh) was found.".to_owned())?;
    let flag = if shell.file_name().and_then(|n| n.to_str()) == Some("bash") {
        "-lc"
    } else {
        "-c"
    };
    let timeout = Duration::from_secs(
        timeout_secs
            .unwrap_or(DEFAULT_SHELL_TIMEOUT_SECS)
            .clamp(1, MAX_SHELL_TIMEOUT_SECS),
    );
    let mut cmd = engine_env::command(shell);
    cmd.args([flag, command])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start shell command: {e}"))?;
    let started = Instant::now();
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let stdout_thread = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(mut pipe) = stdout_pipe.take() {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_thread = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe.take() {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });

    let mut timed_out = false;
    let mut cancelled = false;
    let exit_code = loop {
        if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            cancelled = true;
            kill_process_tree(&mut child);
            let _ = child.wait();
            break None;
        }
        if started.elapsed() >= timeout {
            timed_out = true;
            kill_process_tree(&mut child);
            let _ = child.wait();
            break None;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(e) => {
                kill_process_tree(&mut child);
                let _ = child.wait();
                return Err(format!("Failed waiting for shell command: {e}"));
            }
        }
    };
    let stdout_bytes = stdout_thread.join().unwrap_or_default();
    let stderr_bytes = stderr_thread.join().unwrap_or_default();
    Ok(ShellResult {
        exit_code,
        stdout: cap_utf8(&stdout_bytes, MAX_SHELL_OUTPUT_BYTES),
        stderr: cap_utf8(&stderr_bytes, MAX_SHELL_OUTPUT_BYTES / 2),
        timed_out,
        cancelled,
    })
}

fn kill_process_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        if let Ok(pid) = i32::try_from(child.id()) {
            let _ = engine_env::command("kill")
                .args(["-TERM", "--", &format!("-{pid}")])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            std::thread::sleep(Duration::from_millis(120));
            let _ = engine_env::command("kill")
                .args(["-KILL", "--", &format!("-{pid}")])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            return;
        }
    }
    let _ = child.kill();
}

fn cap_utf8(bytes: &[u8], limit: usize) -> String {
    if bytes.len() <= limit {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut end = limit;
    while end > 0 && (bytes[end] & 0xC0) == 0x80 {
        end -= 1;
    }
    format!(
        "{}\n[truncated {} bytes]",
        String::from_utf8_lossy(&bytes[..end]),
        bytes.len() - end
    )
}

// ---------------------------------------------------------------------------
// Local file read/write (works anywhere on disk, with or without a project)
// ---------------------------------------------------------------------------

pub(crate) fn read_local_file_text(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.is_dir() {
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .flatten()
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            let mark = if entry.file_type().is_ok_and(|t| t.is_dir()) {
                "/"
            } else {
                ""
            };
            entries.push(format!("{name}{mark}"));
        }
        entries.sort();
        return Ok(format!(
            "Directory {} ({} items):\n{}",
            path.display(),
            entries.len(),
            entries.join("\n")
        ));
    }
    if meta.len() > MAX_LOCAL_FILE_BYTES as u64 {
        return Err(format!(
            "{} is too large ({} bytes, limit {} bytes).",
            path.display(),
            meta.len(),
            MAX_LOCAL_FILE_BYTES
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.iter().take(4096).any(|&b| b == 0) {
        return Err(format!("{} appears to be a binary file.", path.display()));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn write_local_file_text(
    path: &Path,
    content: &str,
    append: bool,
) -> Result<(Option<String>, String), String> {
    if content.len() > MAX_LOCAL_FILE_BYTES {
        return Err(format!(
            "Content exceeds the {} byte limit.",
            MAX_LOCAL_FILE_BYTES
        ));
    }
    let before = if path.exists() {
        let raw = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if raw.len() <= MAX_LOCAL_FILE_BYTES && !raw.iter().take(4096).any(|&b| b == 0) {
            Some(String::from_utf8_lossy(&raw).into_owned())
        } else {
            None
        }
    } else {
        None
    };
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating parent directory {}: {e}", parent.display()))?;
    }
    let next = if append {
        let mut combined = before.clone().unwrap_or_default();
        combined.push_str(content);
        combined
    } else {
        content.to_owned()
    };
    std::fs::write(path, next.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((before, next))
}

// ---------------------------------------------------------------------------
// Monitors & window management
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct MonitorRect {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct WindowInfo {
    pub address: String,
    pub class: String,
    pub title: String,
    pub workspace: String,
    pub pid: u32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub focus_history_id: i32,
    pub floating: bool,
    pub fullscreen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DesktopBounds {
    pub min_x: f64,
    pub min_y: f64,
    pub width: f64,
    pub height: f64,
}

pub(crate) fn compute_desktop_bounds(monitors: &[MonitorRect]) -> DesktopBounds {
    if monitors.is_empty() {
        return DesktopBounds {
            min_x: 0.0,
            min_y: 0.0,
            width: 1920.0,
            height: 1080.0,
        };
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for m in monitors {
        let scale = if m.scale > 0.0 { m.scale } else { 1.0 };
        let lw = m.width / scale;
        let lh = m.height / scale;
        min_x = min_x.min(m.x);
        min_y = min_y.min(m.y);
        max_x = max_x.max(m.x + lw);
        max_y = max_y.max(m.y + lh);
    }
    DesktopBounds {
        min_x,
        min_y,
        width: (max_x - min_x).max(1.0),
        height: (max_y - min_y).max(1.0),
    }
}

#[cfg(target_os = "windows")]
fn run_powershell(script: &str) -> Result<String, String> {
    let out = engine_env::command("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed launching powershell.exe: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        Err(if err.is_empty() {
            "PowerShell command failed.".to_owned()
        } else {
            err
        })
    }
}

#[cfg(target_os = "windows")]
fn win_capture_png(dest: &str) -> bool {
    let escaped = dest.replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \
         $b=[System.Windows.Forms.SystemInformation]::VirtualScreen; \
         $bmp=New-Object System.Drawing.Bitmap($b.Width,$b.Height); \
         $g=[System.Drawing.Graphics]::FromImage($bmp); \
         $g.CopyFromScreen($b.Left,$b.Top,0,0,$bmp.Size); \
         $bmp.Save('{escaped}',[System.Drawing.Imaging.ImageFormat]::Png); \
         $g.Dispose(); $bmp.Dispose()"
    );
    run_powershell(&script).is_ok()
}

pub(crate) fn list_monitors() -> Vec<MonitorRect> {
    #[cfg(target_os = "windows")]
    {
        let script = "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.Screen]::AllScreens | ForEach-Object { $b=$_.Bounds; \"$($_.DeviceName)`t$($b.X)`t$($b.Y)`t$($b.Width)`t$($b.Height)`t1.0\" }";
        if let Ok(text) = run_powershell(script) {
            let mons: Vec<MonitorRect> = text
                .lines()
                .filter_map(|line| {
                    let line = line.trim_start_matches(['\u{feff}']);
                    let mut p = line.split('\t');
                    Some(MonitorRect {
                        name: p.next()?.to_owned(),
                        x: p.next()?.parse().ok()?,
                        y: p.next()?.parse().ok()?,
                        width: p.next()?.parse().ok()?,
                        height: p.next()?.parse().ok()?,
                        scale: p.next()?.parse().ok()?,
                    })
                })
                .collect();
            if !mons.is_empty() {
                return mons;
            }
        }
        return vec![MonitorRect {
            name: "primary".to_owned(),
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
            scale: 1.0,
        }];
    }
    #[cfg(not(target_os = "windows"))]
    {
        if !on_hyprland() {
            return Vec::new();
        }
        let script = "\
local out = {}
for _, m in ipairs(hl.get_monitors()) do
  local name = string.gsub(tostring(m.name or ''), '[\\t\\r\\n]', ' ')
  out[#out + 1] = string.format('%s\\t%.2f\\t%.2f\\t%.2f\\t%.2f\\t%.4f',
    name, m.x or 0, m.y or 0, m.width or 1920, m.height or 1080, m.scale or 1)
end
return table.concat(out, '\\n')";
        let Ok(text) = hyprland(script) else {
            return Vec::new();
        };
        text.lines()
            .filter_map(|line| {
                let mut p = line.split('\t');
                Some(MonitorRect {
                    name: p.next()?.to_owned(),
                    x: p.next()?.parse().ok()?,
                    y: p.next()?.parse().ok()?,
                    width: p.next()?.parse().ok()?,
                    height: p.next()?.parse().ok()?,
                    scale: p.next()?.parse().ok()?,
                })
            })
            .collect()
    }
}

pub(crate) fn list_windows() -> Result<Vec<WindowInfo>, String> {
    #[cfg(target_os = "windows")]
    {
        let script = "Get-Process | Where-Object { $_.MainWindowHandle -ne 0 -and $_.MainWindowTitle } | ForEach-Object { \"$($_.MainWindowHandle)`t$($_.ProcessName)`t$($_.MainWindowTitle)`t$($_.Id)\" }";
        let raw = run_powershell(script)?;
        return Ok(raw
            .lines()
            .filter(|l| !l.trim().is_empty())
            .enumerate()
            .map(|(i, line)| {
                let mut p = line.splitn(4, '\t');
                WindowInfo {
                    address: p.next().unwrap_or("").to_owned(),
                    class: p.next().unwrap_or("").to_owned(),
                    title: p.next().unwrap_or("").to_owned(),
                    workspace: "main".to_owned(),
                    pid: p.next().and_then(|v| v.parse().ok()).unwrap_or(0),
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                    focus_history_id: i as i32,
                    floating: false,
                    fullscreen: false,
                }
            })
            .collect());
    }
    #[cfg(not(target_os = "windows"))]
    {
        if cfg!(target_os = "macos") {
            let script = r#"tell application "System Events"
set out to ""
repeat with p in (every process whose background only is false)
  set pname to name of p
  try
    repeat with w in windows of p
      set out to out & pname & "\t" & (name of w) & "\n"
    end repeat
  on error
    set out to out & pname & "\t\n"
  end try
end repeat
return out
end tell"#;
            let raw = run_output("osascript", &["-e", script])
                .ok_or_else(|| "Could not list windows via osascript.".to_owned())?;
            return Ok(raw
                .lines()
                .filter(|l| !l.trim().is_empty())
                .enumerate()
                .map(|(i, line)| {
                    let mut parts = line.splitn(2, '\t');
                    let class = parts.next().unwrap_or("").to_owned();
                    let title = parts.next().unwrap_or("").to_owned();
                    WindowInfo {
                        address: format!("mac-{i}"),
                        class,
                        title,
                        workspace: "main".to_owned(),
                        pid: 0,
                        x: 0,
                        y: 0,
                        width: 0,
                        height: 0,
                        focus_history_id: i as i32,
                        floating: false,
                        fullscreen: false,
                    }
                })
                .collect());
        }
        let script = "\
local out = {}
for _, w in ipairs(hl.get_windows()) do
  if w.mapped ~= false then
    local cls = string.gsub(tostring(w.class or ''), '[\\t\\r\\n]', ' ')
    local title = string.gsub(tostring(w.title or ''), '[\\t\\r\\n]', ' ')
    local ws = string.gsub(tostring((w.workspace and (w.workspace.name or w.workspace.id)) or ''), '[\\t\\r\\n]', ' ')
    local addr = tostring(w.address or '')
    local ax = math.floor((w.at and w.at.x) or 0)
    local ay = math.floor((w.at and w.at.y) or 0)
    local sw = math.floor((w.size and w.size.x) or 0)
    local sh = math.floor((w.size and w.size.y) or 0)
    out[#out + 1] = string.format('%s\\t%s\\t%s\\t%s\\t%d\\t%d\\t%d\\t%d\\t%d\\t%d\\t%d\\t%d',
      addr, cls, title, ws, w.pid or 0, ax, ay, sw, sh,
      w.focus_history_id or 0,
      w.floating and 1 or 0,
      (w.fullscreen and w.fullscreen ~= 0 and w.fullscreen ~= false) and 1 or 0)
  end
end
return table.concat(out, '\\n')";
        let raw = hyprland(script)?;
        let mut windows: Vec<WindowInfo> = raw
            .lines()
            .filter_map(|line| {
                let mut p = line.split('\t');
                Some(WindowInfo {
                    address: p.next()?.to_owned(),
                    class: p.next()?.to_owned(),
                    title: p.next()?.to_owned(),
                    workspace: p.next()?.to_owned(),
                    pid: p.next()?.parse().ok()?,
                    x: p.next()?.parse().ok()?,
                    y: p.next()?.parse().ok()?,
                    width: p.next()?.parse().ok()?,
                    height: p.next()?.parse().ok()?,
                    focus_history_id: p.next()?.parse().ok()?,
                    floating: p.next()? == "1",
                    fullscreen: p.next()? == "1",
                })
            })
            .collect();
        windows.sort_by_key(|w| w.focus_history_id);
        Ok(windows)
    }
}

/// Active non-Elucid window (the one the user was interacting with).
fn active_workspace_name() -> Option<String> {
    if !on_hyprland() {
        return None;
    }
    hyprland(
        "local aw = hl.get_active_workspace() return tostring(aw and (aw.name or aw.id) or '')",
    )
    .ok()
    .map(|s| s.trim().to_owned())
    .filter(|s| !s.is_empty())
}

/// Window rectangles belonging to Elucid on the *currently visible* workspace (excluded from OCR click targets).
pub(crate) fn self_window_rects() -> Vec<(i32, i32, i32, i32)> {
    let my_pid = std::process::id();
    let active_ws = active_workspace_name();
    list_windows()
        .unwrap_or_default()
        .into_iter()
        .filter(|w| {
            let on_active_ws = active_ws
                .as_deref()
                .is_none_or(|ws| w.workspace.is_empty() || w.workspace == ws);
            on_active_ws
                && (w.pid == my_pid
                    || w.class.eq_ignore_ascii_case("elucid")
                    || w.class.eq_ignore_ascii_case("engine-desktop"))
        })
        .map(|w| (w.x, w.y, w.x + w.width, w.y + w.height))
        .collect()
}

pub(crate) fn point_in_any_rect(x: i32, y: i32, rects: &[(i32, i32, i32, i32)]) -> bool {
    rects
        .iter()
        .any(|(l, t, r, b)| x >= *l && x <= *r && y >= *t && y <= *b)
}

/// Active non-Elucid window on the currently visible workspace.
pub(crate) fn active_other_window() -> Option<WindowInfo> {
    let my_pid = std::process::id();
    let active_ws = active_workspace_name();
    list_windows().ok()?.into_iter().find(|w| {
        let on_active_ws = active_ws
            .as_deref()
            .is_none_or(|ws| w.workspace.is_empty() || w.workspace == ws);
        on_active_ws
            && w.pid != my_pid
            && !w.class.eq_ignore_ascii_case("elucid")
            && !w.class.eq_ignore_ascii_case("engine-desktop")
    })
}

fn lua_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\'', "\\'")
        .replace(['\n', '\r'], " ")
}

pub(crate) fn window_action(
    action: &str,
    target: Option<&str>,
    workspace: Option<&str>,
    x: Option<i32>,
    y: Option<i32>,
    width: Option<i32>,
    height: Option<i32>,
) -> Result<String, String> {
    let action = action.trim().to_ascii_lowercase();
    #[cfg(target_os = "windows")]
    {
        let needle = target.unwrap_or("").trim().replace('\'', "''");
        let ps = match action.as_str() {
            "focus" => format!(
                "Add-Type 'using System; using System.Runtime.InteropServices; public class W {{ [DllImport(\"user32.dll\")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport(\"user32.dll\")] public static extern bool ShowWindow(IntPtr h, int n); }}'; $p = Get-Process | Where-Object {{ $_.MainWindowHandle -ne 0 -and ($_.ProcessName -like '*{needle}*' -or $_.MainWindowTitle -like '*{needle}*') }} | Select-Object -First 1; if (-not $p) {{ throw 'Window not found' }}; [W]::ShowWindow($p.MainWindowHandle, 9) | Out-Null; [W]::SetForegroundWindow($p.MainWindowHandle) | Out-Null; $p.MainWindowTitle"
            ),
            "close" => format!(
                "$p = Get-Process | Where-Object {{ $_.MainWindowHandle -ne 0 -and ($_.ProcessName -like '*{needle}*' -or $_.MainWindowTitle -like '*{needle}*') }} | Select-Object -First 1; if (-not $p) {{ throw 'Window not found' }}; $p.CloseMainWindow() | Out-Null; $p.MainWindowTitle"
            ),
            "maximize" | "fullscreen" => format!(
                "Add-Type 'using System; using System.Runtime.InteropServices; public class W {{ [DllImport(\"user32.dll\")] public static extern bool ShowWindow(IntPtr h, int n); }}'; $p = Get-Process | Where-Object {{ $_.MainWindowHandle -ne 0 -and ($_.ProcessName -like '*{needle}*' -or $_.MainWindowTitle -like '*{needle}*') }} | Select-Object -First 1; if (-not $p) {{ throw 'Window not found' }}; [W]::ShowWindow($p.MainWindowHandle, 3) | Out-Null; $p.MainWindowTitle"
            ),
            _ => {
                return Err(format!(
                    "Window action '{action}' is not yet supported on Windows."
                ));
            }
        };
        let title = run_powershell(&ps)?;
        return Ok(format!("{action}: {title}"));
    }
    if cfg!(target_os = "macos") {
        let app = target.unwrap_or("").trim();
        let script = match action.as_str() {
            "focus" if !app.is_empty() => format!(
                "tell application \"{}\" to activate",
                app.replace('\\', "\\\\").replace('"', "\\\"")
            ),
            "close" if !app.is_empty() => format!(
                "tell application \"{}\" to quit",
                app.replace('\\', "\\\\").replace('"', "\\\"")
            ),
            _ => {
                return Err(format!(
                    "Window action '{action}' is not yet supported on macOS."
                ));
            }
        };
        run_output("osascript", &["-e", &script])
            .ok_or_else(|| format!("Window action '{action}' failed."))?;
        return Ok(format!("Done: {action} {app}").trim().to_owned());
    }
    let my_pid = std::process::id();
    let needle = lua_escape(&target.unwrap_or("").trim().to_lowercase());
    let find_target = if needle.is_empty() {
        format!(
            "local best = nil\n\
             for _, w in ipairs(hl.get_windows()) do\n\
               if w.pid ~= {my_pid} and w.mapped ~= false then\n\
                 if not best or (w.focus_history_id or 0) < (best.focus_history_id or 0) then best = w end\n\
               end\n\
             end\n"
        )
    } else {
        format!(
            "local needle = '{needle}'\n\
             local best = nil\n\
             for _, w in ipairs(hl.get_windows()) do\n\
               if w.pid ~= {my_pid} and w.mapped ~= false then\n\
                 local addr = string.lower(tostring(w.address or ''))\n\
                 local cls = string.lower(tostring(w.class or ''))\n\
                 local title = string.lower(tostring(w.title or ''))\n\
                 if addr == needle or string.find(cls, needle, 1, true) or string.find(title, needle, 1, true) then\n\
                   if not best or (w.focus_history_id or 0) < (best.focus_history_id or 0) then best = w end\n\
                 end\n\
               end\n\
             end\n"
        )
    };
    let dispatch = match action.as_str() {
        "focus" => "hl.dispatch(hl.dsp.focus({ window = best }))".to_owned(),
        "close" => "hl.dispatch(hl.dsp.window.close({ window = best }))".to_owned(),
        "fullscreen" => "hl.dispatch(hl.dsp.window.fullscreen({ window = best }))".to_owned(),
        "maximize" => {
            "hl.dispatch(hl.dsp.window.fullscreen({ window = best, mode = 'maximized' }))"
                .to_owned()
        }
        "float" => {
            "hl.dispatch(hl.dsp.window.float({ window = best, action = 'toggle' }))".to_owned()
        }
        "move_workspace" => {
            let ws = lua_escape(
                workspace
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        "move_workspace requires a workspace name or number.".to_owned()
                    })?,
            );
            format!("hl.dispatch(hl.dsp.window.move({{ window = best, workspace = '{ws}' }}))")
        }
        "move" => {
            let (px, py) = (
                x.ok_or_else(|| "move requires x and y.".to_owned())?,
                y.ok_or_else(|| "move requires x and y.".to_owned())?,
            );
            format!(
                "hl.dispatch(hl.dsp.window.move({{ window = best, x = {px}, y = {py}, exact = true }}))"
            )
        }
        "resize" => {
            let (pw, ph) = (
                width.ok_or_else(|| "resize requires width and height.".to_owned())?,
                height.ok_or_else(|| "resize requires width and height.".to_owned())?,
            );
            format!(
                "hl.dispatch(hl.dsp.window.resize({{ window = best, width = {pw}, height = {ph}, exact = true }}))"
            )
        }
        _ => {
            return Err(format!(
                "Unknown window_action '{action}'. Use focus, close, fullscreen, maximize, float, move_workspace, move, or resize. To click a visible button use click_text; to click at a position use computer_input."
            ));
        }
    };
    let script = format!(
        "{find_target}\n\
         if not best then return 'NONE' end\n\
         {dispatch}\n\
         return 'OK ' .. tostring(best.class or '') .. ' | ' .. tostring(best.title or '')"
    );
    let reply = hyprland(&script)?;
    if reply.starts_with("OK") {
        Ok(format!(
            "{action}: {}",
            reply.trim_start_matches("OK").trim()
        ))
    } else if reply.contains("NONE") {
        Err(match target.filter(|t| !t.trim().is_empty()) {
            Some(t) => format!("No open window matched '{t}'."),
            None => "No other open window was found.".to_owned(),
        })
    } else {
        Err(format!("Window action failed: {reply}"))
    }
}

// ---------------------------------------------------------------------------
// Clipboard
// ---------------------------------------------------------------------------

pub(crate) fn clipboard_get() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        return run_powershell("Get-Clipboard -Raw");
    }
    if cfg!(target_os = "macos") {
        return run_output("pbpaste", &[])
            .ok_or_else(|| "Could not read clipboard via pbpaste.".to_owned());
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() && on_path("wl-paste").is_some() {
        let out = engine_env::command("wl-paste")
            .args(["--no-newline"])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Failed to run wl-paste: {e}"))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
        if stderr.contains("nothing is copied") || stderr.contains("empty") {
            return Ok(String::new());
        }
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    if std::env::var_os("DISPLAY").is_some() && on_path("xclip").is_some() {
        return run_output("xclip", &["-o", "-selection", "clipboard"])
            .ok_or_else(|| "Could not read clipboard via xclip.".to_owned());
    }
    Err("No clipboard tool found (need wl-paste, xclip, or pbpaste).".to_owned())
}

pub(crate) fn clipboard_set(text: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let mut child = engine_env::command("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "$input | Set-Clipboard",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed starting Set-Clipboard: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| e.to_string())?;
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        return if status.success() {
            Ok(())
        } else {
            Err("Set-Clipboard failed.".to_owned())
        };
    }
    let (program, args): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("pbcopy", &[])
    } else if std::env::var_os("WAYLAND_DISPLAY").is_some() && on_path("wl-copy").is_some() {
        ("wl-copy", &[])
    } else if std::env::var_os("DISPLAY").is_some() && on_path("xclip").is_some() {
        ("xclip", &["-selection", "clipboard"])
    } else {
        return Err("No clipboard tool found (need wl-copy, xclip, or pbcopy).".to_owned());
    };
    let mut child = engine_env::command(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start {program}: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("Failed writing to {program}: {e}"))?;
    }
    let status = child
        .wait()
        .map_err(|e| format!("Failed waiting for {program}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} exited with {status}"))
    }
}

// ---------------------------------------------------------------------------
// Screen OCR with exact clickable logical coordinates
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub(crate) struct ScreenTextItem {
    pub text: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub conf: i32,
    #[serde(skip)]
    pub line_words: usize,
    #[serde(skip)]
    pub is_button: bool,
}

/// Normalize common OCR quirks on UI buttons (e.g. `| Accept` -> `i accept`, strip decorative icons).
pub(crate) fn normalize_ocr_text(raw: &str) -> String {
    let mut tokens = Vec::new();
    for tok in raw.split_whitespace() {
        let trimmed = tok.trim_matches(|c: char| !c.is_alphanumeric() && c != '|');
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "|" {
            tokens.push("i".to_owned());
        } else if let Some(rest) = trimmed.strip_prefix('|').filter(|r| !r.is_empty()) {
            tokens.push(format!("i{}", rest.to_lowercase()));
        } else {
            tokens.push(trimmed.to_lowercase());
        }
    }
    tokens.join(" ")
}

/// Strip leading filler words ("the", "button", "i") for secondary button fallback.
pub(crate) fn core_button_query(norm_query: &str) -> Option<String> {
    let words: Vec<&str> = norm_query
        .split_whitespace()
        .filter(|w| !matches!(*w, "the" | "a" | "an" | "button" | "knapp" | "knappen"))
        .collect();
    if words.len() >= 2 && matches!(words[0], "i" | "we") {
        let rest = words[1..].join(" ");
        if rest.len() >= 3 {
            return Some(rest);
        }
    }
    let joined = words.join(" ");
    (joined != norm_query && joined.len() >= 3).then_some(joined)
}

/// Parse `tesseract stdout ... tsv` output into grouped lines and tight matching spans.
pub(crate) fn parse_tesseract_tsv(
    tsv: &str,
    query: Option<&str>,
    scale_x: f64,
    scale_y: f64,
) -> Vec<ScreenTextItem> {
    use std::collections::BTreeMap;
    type LineKey = (i32, i32, i32, i32);
    type TsvWord = (i32, i32, i32, i32, i32, String);
    let mut lines: BTreeMap<LineKey, Vec<TsvWord>> = BTreeMap::new();
    for (idx, row) in tsv.lines().enumerate() {
        if idx == 0 {
            continue;
        }
        let cols: Vec<&str> = row.split('\t').collect();
        if cols.len() < 12 {
            continue;
        }
        if cols[0].parse::<i32>().ok() != Some(5) {
            continue;
        }
        let text = cols[11].trim();
        if text.is_empty() {
            continue;
        }
        let conf: f32 = cols[10].parse().unwrap_or(-1.0);
        if conf < 20.0 {
            continue;
        }
        let (Ok(page), Ok(block), Ok(par), Ok(line)) = (
            cols[1].parse(),
            cols[2].parse(),
            cols[3].parse(),
            cols[4].parse::<i32>(),
        ) else {
            continue;
        };
        let (Ok(left), Ok(top), Ok(w), Ok(h)) = (
            cols[6].parse::<i32>(),
            cols[7].parse::<i32>(),
            cols[8].parse::<i32>(),
            cols[9].parse::<i32>(),
        ) else {
            continue;
        };
        // Split wide gaps (> 45px in image space) inside the same OCR line into separate UI pills!
        let sub_line = lines
            .range((page, block, par, line * 100)..=(page, block, par, line * 100 + 99))
            .next_back()
            .map(|(k, prev_words)| {
                let prev_right = prev_words.last().map(|w| w.2).unwrap_or(left);
                if left - prev_right > 180 {
                    k.3 + 1
                } else {
                    k.3
                }
            })
            .unwrap_or(line * 100);
        lines
            .entry((page, block, par, sub_line))
            .or_default()
            .push((left, top, left + w, top + h, conf as i32, text.to_owned()));
    }
    let needle = query.map(normalize_ocr_text).filter(|q| !q.is_empty());
    let fallback_needle = needle.as_deref().and_then(core_button_query);
    let mut items = Vec::new();
    for words in lines.into_values() {
        if words.is_empty() {
            continue;
        }
        let total_words = words.len();
        let joined = words
            .iter()
            .map(|w| w.5.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let norm_joined = normalize_ocr_text(&joined);
        if let Some(q) = &needle {
            let matched_q = if norm_joined.contains(q.as_str()) {
                Some(q.as_str())
            } else if let Some(fb) = fallback_needle.as_deref()
                && norm_joined.contains(fb)
            {
                Some(fb)
            } else {
                None
            };
            if let Some(active_q) = matched_q {
                let q_words: Vec<&str> = active_q.split_whitespace().collect();
                let mut best_span: Option<&[TsvWord]> = None;
                if !q_words.is_empty() && q_words.len() <= words.len() {
                    for win in q_words.len()..=(q_words.len() + 1).min(words.len()) {
                        for start in 0..=words.len() - win {
                            let span_raw = words[start..start + win]
                                .iter()
                                .map(|w| w.5.as_str())
                                .collect::<Vec<_>>()
                                .join(" ");
                            if normalize_ocr_text(&span_raw).contains(active_q) {
                                best_span = Some(&words[start..start + win]);
                                break;
                            }
                        }
                        if best_span.is_some() {
                            break;
                        }
                    }
                }
                let chosen = best_span.unwrap_or(&words);
                let chosen_text = if total_words <= 5 {
                    joined
                } else {
                    chosen
                        .iter()
                        .map(|w| w.5.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                items.push(make_item(
                    chosen_text,
                    chosen,
                    total_words,
                    scale_x,
                    scale_y,
                ));
            }
        } else {
            items.push(make_item(joined, &words, total_words, scale_x, scale_y));
        }
    }
    if items.len() > MAX_OCR_ITEMS {
        items.truncate(MAX_OCR_ITEMS);
    }
    items
}

fn make_item(
    text: String,
    words: &[(i32, i32, i32, i32, i32, String)],
    line_words: usize,
    scale_x: f64,
    scale_y: f64,
) -> ScreenTextItem {
    let min_l = words.iter().map(|w| w.0).min().unwrap_or(0);
    let min_t = words.iter().map(|w| w.1).min().unwrap_or(0);
    let max_r = words.iter().map(|w| w.2).max().unwrap_or(0);
    let max_b = words.iter().map(|w| w.3).max().unwrap_or(0);
    let avg_conf = words.iter().map(|w| w.4).sum::<i32>() / words.len().max(1) as i32;
    let x = (((min_l + max_r) as f64) * 0.5 * scale_x).round() as i32;
    let y = (((min_t + max_b) as f64) * 0.5 * scale_y).round() as i32;
    let width = (((max_r - min_l) as f64) * scale_x).round() as i32;
    let height = (((max_b - min_t) as f64) * scale_y).round() as i32;
    ScreenTextItem {
        text,
        x,
        y,
        width,
        height,
        conf: avg_conf,
        line_words,
        is_button: false,
    }
}

/// Password managers and keyring windows are excluded from OCR and watchers.
pub(crate) fn is_sensitive_window(class: &str, title: &str) -> bool {
    let hay = format!(
        "{} {}",
        class.to_ascii_lowercase(),
        title.to_ascii_lowercase()
    );
    [
        "1password",
        "bitwarden",
        "keepass",
        "keepassxc",
        "gnome-keyring",
        "kwallet",
        "seahorse",
        "enpass",
        "proton pass",
        "protonpass",
        "dashlane",
        "lastpass",
    ]
    .iter()
    .any(|needle| hay.contains(needle))
}

fn png_dimensions(path: &Path) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut hdr = [0u8; 24];
    f.read_exact(&mut hdr).ok()?;
    if &hdr[0..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let w = u32::from_be_bytes([hdr[16], hdr[17], hdr[18], hdr[19]]);
    let h = u32::from_be_bytes([hdr[20], hdr[21], hdr[22], hdr[23]]);
    (w > 0 && h > 0).then_some((w, h))
}

/// Pure-Rust UI button-pill detector + parallel per-button `--psm 7` OCR.
/// Finds colored, dark, and gray button pills (e.g. orange "I Accept", blue "Sign in", gray "Reject all")
/// that full-page OCR drops due to window borders or dark/colored pill backgrounds.
fn detect_and_ocr_buttons(
    img_path: &str,
    tesseract: &Path,
    query: Option<&str>,
    scale_x: f64,
    scale_y: f64,
) -> Vec<ScreenTextItem> {
    let Some(ffmpeg) = on_path("ffmpeg") else {
        return Vec::new();
    };
    let Some((img_w, img_h)) = png_dimensions(Path::new(img_path)) else {
        return Vec::new();
    };
    let dw: usize = 720;
    let dh: usize =
        ((u64::from(img_h) * dw as u64) / u64::from(img_w).max(1)).clamp(120, 720) as usize;
    let out = match engine_env::command(&ffmpeg)
        .args([
            "-loglevel",
            "error",
            "-i",
            img_path,
            "-vf",
            &format!("scale={dw}:{dh}"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .stdin(Stdio::null())
        .output()
    {
        Ok(o) if o.status.success() && o.stdout.len() >= dw * dh * 3 => o.stdout,
        _ => return Vec::new(),
    };

    // Same-color connected components (works for light modals on dark screens AND dark modals on light screens!):
    // A button pill has a uniform fill color (e.g. orange, blue, gray, dark) distinct from its surrounding modal.
    // Note: text glyphs sit *inside* the button, so we measure the bounding box of the button's background color.
    let total = dw * dh;
    let mut visited = vec![0u8; total];
    let mut boxes: Vec<(u32, u32, u32, u32, bool)> = Vec::new();
    let sx = f64::from(img_w) / dw as f64;
    let sy = f64::from(img_h) / dh as f64;
    let mut stack = Vec::with_capacity(512);
    for y in 0..dh {
        for x in 0..dw {
            let start = y * dw + x;
            if visited[start] != 0 {
                continue;
            }
            let so = start * 3;
            let (sr, sg, sb) = (
                i16::from(out[so]),
                i16::from(out[so + 1]),
                i16::from(out[so + 2]),
            );
            stack.clear();
            stack.push(start);
            visited[start] = 1;
            let (mut minx, mut maxx, mut miny, mut maxy) = (x, x, y, y);
            let mut area: usize = 0;
            while let Some(cur) = stack.pop() {
                let cx = cur % dw;
                let cy = cur / dw;
                area += 1;
                minx = minx.min(cx);
                maxx = maxx.max(cx);
                miny = miny.min(cy);
                maxy = maxy.max(cy);
                // Early stop if component grows clearly larger than any UI button (saves CPU on big backgrounds!)
                if maxx - minx > 280 || maxy - miny > 64 {
                    // Still mark contiguous region visited? Just finish flood without storing box.
                }
                let mut try_push = |next: usize| {
                    if visited[next] == 0 {
                        let o = next * 3;
                        let diff = (i16::from(out[o]) - sr).abs()
                            + (i16::from(out[o + 1]) - sg).abs()
                            + (i16::from(out[o + 2]) - sb).abs();
                        if diff <= 36 {
                            visited[next] = 1;
                            stack.push(next);
                        }
                    }
                };
                if cx > 0 {
                    try_push(cur - 1);
                }
                if cx + 1 < dw {
                    try_push(cur + 1);
                }
                if cy > 0 {
                    try_push(cur - dw);
                }
                if cy + 1 < dh {
                    try_push(cur + dw);
                }
            }
            let bw = maxx - minx + 1;
            let bh = maxy - miny + 1;
            // Inside a button pill, text holes occupy ~10-35% of the bbox, so solid fill is ~0.35..0.95.
            let fill = area as f64 / (bw * bh).max(1) as f64;
            if (20..=260).contains(&bw) && (9..=48).contains(&bh) && fill >= 0.35 {
                let luma = 0.30 * f64::from(sr) + 0.59 * f64::from(sg) + 0.11 * f64::from(sb);
                let sat = sr.max(sg).max(sb) - sr.min(sg).min(sb);
                let is_dark_or_color = luma < 185.0 || sat > 55;
                let px = (minx as f64 * sx).round() as u32;
                let py = (miny as f64 * sy).round() as u32;
                let pw = (bw as f64 * sx).round() as u32;
                let ph = (bh as f64 * sy).round() as u32;
                boxes.push((px, py, pw, ph, is_dark_or_color));
            }
        }
    }
    if boxes.is_empty() {
        return Vec::new();
    }
    // Prioritize boxes inside the active non-Elucid window and sort by real button-pill geometry
    // (solid fill, button-like aspect ratio & size) BEFORE capping so top-bar icons never crowd out page buttons!
    let active_phys = active_other_window()
        .filter(|w| !w.class.eq_ignore_ascii_case("elucid") && w.width > 0 && w.height > 0)
        .map(|w| {
            (
                (w.x as f64 / scale_x).round() as i32,
                (w.y as f64 / scale_y).round() as i32,
                ((w.x + w.width) as f64 / scale_x).round() as i32,
                ((w.y + w.height) as f64 / scale_y).round() as i32,
            )
        });
    boxes.sort_by_key(|&(px, py, pw, ph, is_color)| {
        let cx = (px + pw / 2) as i32;
        let cy = (py + ph / 2) as i32;
        let in_active =
            active_phys.is_some_and(|(l, t, r, b)| cx >= l && cx <= r && cy >= t && cy <= b);
        let good_aspect = pw >= ph && pw <= ph * 10;
        std::cmp::Reverse((
            in_active,
            good_aspect,
            is_color,
            u64::from(pw) * u64::from(ph),
        ))
    });
    if boxes.len() > 64 {
        boxes.truncate(64);
    }

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let norm_q = query.map(normalize_ocr_text).filter(|q| !q.is_empty());
    let fb_q = norm_q.as_deref().and_then(core_button_query);

    let results: Vec<Option<ScreenTextItem>> = std::thread::scope(|scope| {
        let handles: Vec<_> = boxes
            .iter()
            .enumerate()
            .map(|(idx, &(bx, by, bw, bh, is_dark_or_color))| {
                let ff = &ffmpeg;
                let tess = tesseract;
                let norm_q = &norm_q;
                let fb_q = &fb_q;
                scope.spawn(move || {
                    let inset_x = (bw / 6).min(14);
                    let inset_y = (bh / 6).min(6);
                    let ix = bx + inset_x;
                    let iy = by + inset_y;
                    let iw = bw.saturating_sub(2 * inset_x).max(8);
                    let ih = bh.saturating_sub(2 * inset_y).max(8);
                    let crop_path = std::env::temp_dir()
                        .join(format!("elucid-btn-{pid}-{stamp}-{idx}.png"));
                    let crop_str = crop_path.to_string_lossy().into_owned();
                    let ok = if is_dark_or_color {
                        let lavfi = format!(
                            "[0:v]crop={iw}:{ih}:{ix}:{iy},format=rgb24,extractplanes=r+g+b[r][g][b];\
                             [r][g]blend=all_mode=darken[rg];[rg][b]blend=all_mode=darken,negate,\
                             eq=contrast=1.4:brightness=0.12,pad=iw+28:ih+28:14:14:white"
                        );
                        engine_env::command(ff)
                            .args(["-y", "-loglevel", "error", "-i", img_path, "-lavfi", &lavfi, &crop_str])
                            .stdin(Stdio::null())
                            .status()
                            .map(|s| s.success())
                            .unwrap_or(false)
                    } else {
                        let vf = format!(
                            "crop={iw}:{ih}:{ix}:{iy},format=gray,eq=contrast=1.3:brightness=0.08,pad=iw+28:ih+28:14:14:white"
                        );
                        engine_env::command(ff)
                            .args(["-y", "-loglevel", "error", "-i", img_path, "-vf", &vf, &crop_str])
                            .stdin(Stdio::null())
                            .status()
                            .map(|s| s.success())
                            .unwrap_or(false)
                    };
                    if !ok {
                        let _ = std::fs::remove_file(&crop_path);
                        return None;
                    }
                    let text = engine_env::command(tess)
                        .args([&crop_str, "stdout", "-l", "eng", "--psm", "7", "-c", "tessedit_do_invert=0"])
                        .stdin(Stdio::null())
                        .output()
                        .ok()
                        .filter(|o| o.status.success())
                        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                        .unwrap_or_default();
                    let _ = std::fs::remove_file(&crop_path);
                    let norm_t = normalize_ocr_text(&text);
                    if norm_t.is_empty() {
                        return None;
                    }
                    if let Some(q) = norm_q.as_deref() {
                        let q_compact = q.replace(' ', "");
                        let t_compact = norm_t.replace(' ', "");
                        let matched = norm_t.contains(q)
                            || t_compact.contains(&q_compact)
                            || fb_q.as_deref().is_some_and(|f| norm_t.contains(f));
                        if !matched {
                            return None;
                        }
                    }
                    let cx = (((bx as f64) + (bw as f64) * 0.5) * scale_x).round() as i32;
                    let cy = (((by as f64) + (bh as f64) * 0.5) * scale_y).round() as i32;
                    let lw = (bw as f64 * scale_x).round() as i32;
                    let lh = (bh as f64 * scale_y).round() as i32;
                    let word_count = norm_t.split_whitespace().count().max(1);
                    Some(ScreenTextItem {
                        text: text.trim_matches(|c: char| !c.is_alphanumeric() && !c.is_whitespace()).trim().to_owned(),
                        x: cx,
                        y: cy,
                        width: lw,
                        height: lh,
                        conf: 90,
                        line_words: word_count,
                        is_button: true,
                    })
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().ok().flatten())
            .collect()
    });
    results.into_iter().flatten().collect()
}

pub(crate) fn screen_text(
    query: Option<&str>,
) -> Result<(DesktopBounds, Vec<ScreenTextItem>), String> {
    if let Some(active) = active_other_window()
        && is_sensitive_window(&active.class, &active.title)
    {
        return Err(format!(
            "Privacy shield: refusing to read screen text while '{}' is active.",
            active.class
        ));
    }
    let tesseract = on_path("tesseract")
        .ok_or_else(|| "tesseract is not installed, so screen text cannot be read.".to_owned())?;
    let monitors = list_monitors();
    let bounds = compute_desktop_bounds(&monitors);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("elucid-ocr-{}-{stamp}.png", std::process::id()));
    let tmp_str = tmp.to_string_lossy().into_owned();
    // Capture at FULL physical retina resolution (no `-s 1` downscale!) so small button pills stay razor-sharp.
    #[cfg(target_os = "windows")]
    let captured = win_capture_png(&tmp_str);
    #[cfg(not(target_os = "windows"))]
    let captured = if cfg!(target_os = "macos") {
        engine_env::command("screencapture")
            .args(["-x", &tmp_str])
            .status()
            .map_err(|e| format!("screencapture failed: {e}"))?
            .success()
    } else {
        engine_env::command("grim")
            .args([&tmp_str])
            .status()
            .map_err(|e| format!("grim failed: {e}"))?
            .success()
    };
    if !captured {
        let _ = std::fs::remove_file(&tmp);
        return Err("Failed to capture the screen for OCR.".to_owned());
    }
    let (scale_x, scale_y) = match png_dimensions(&tmp) {
        Some((pw, ph)) => (bounds.width / f64::from(pw), bounds.height / f64::from(ph)),
        None => (1.0, 1.0),
    };

    let run_tess = |img_path: &str, psm: &str| -> Result<Vec<ScreenTextItem>, String> {
        let out = engine_env::command(&tesseract)
            .args([img_path, "stdout", "-l", "eng", "--psm", psm, "tsv"])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("tesseract failed: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
        }
        let tsv = String::from_utf8_lossy(&out.stdout);
        Ok(parse_tesseract_tsv(&tsv, query, scale_x, scale_y))
    };

    // Pass 1: PSM 3 preserves prose paragraphs (high line_words) while reading normal text.
    let mut ocr_error = None;
    let mut items = match run_tess(&tmp_str, "3") {
        Ok(items) => items,
        Err(error) => {
            ocr_error = Some(error);
            Vec::new()
        }
    };

    // Pass 2: Pure-Rust button-pill detector + parallel per-button PSM-7 OCR finds colored,
    // dark, and gray buttons (e.g. orange "I Accept", blue "Sign in", gray "Reject all").
    if query.is_some() || items.is_empty() {
        let btn_items = detect_and_ocr_buttons(&tmp_str, &tesseract, query, scale_x, scale_y);
        for cand in btn_items {
            let dup = items.iter().any(|e| {
                e.is_button
                    && (e.x - cand.x).abs() <= 16
                    && (e.y - cand.y).abs() <= 12
                    && normalize_ocr_text(&e.text) == normalize_ocr_text(&cand.text)
            });
            if !dup {
                items.push(cand);
            }
        }
    }
    let _ = std::fs::remove_file(&tmp);
    if items.is_empty()
        && let Some(error) = ocr_error
    {
        let error = error.trim();
        let error = if error.chars().count() > 240 {
            error.chars().take(240).collect::<String>()
        } else {
            error.to_owned()
        };
        return Err(format!("screen text OCR failed: {error}"));
    }

    // Offset by virtual desktop min_x/min_y and drop hits inside Elucid's own window.
    let self_rects = self_window_rects();
    let items = items
        .into_iter()
        .map(|mut item| {
            item.x += bounds.min_x.round() as i32;
            item.y += bounds.min_y.round() as i32;
            item
        })
        .filter(|item| !point_in_any_rect(item.x, item.y, &self_rects))
        .collect();
    Ok((bounds, items))
}

// ---------------------------------------------------------------------------
// Keyboard & mouse control (uinput on Linux, zero unsafe Rust)
// ---------------------------------------------------------------------------

/// Parse a key combo like `"ctrl+shift+v"`, `"Return"`, `"alt+tab"`, `"super+1"`.
/// Returns `(modifiers, primary_key)` using canonical lowercase Linux KEY_* names.
pub(crate) fn parse_key_combo(combo: &str) -> Result<(Vec<String>, String), String> {
    let raw = combo.trim();
    if raw.is_empty() {
        return Err("Empty key combo.".to_owned());
    }
    let parts: Vec<&str> = raw
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return Err(format!("Invalid key combo: {combo}"));
    }
    let normalize = |token: &str| -> String {
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "lctrl" => "ctrl".to_owned(),
            "shift" | "lshift" => "shift".to_owned(),
            "alt" | "opt" | "option" | "lalt" => "alt".to_owned(),
            "super" | "meta" | "win" | "cmd" | "command" | "mod" | "logo" => "super".to_owned(),
            "return" | "enter" | "cr" => "enter".to_owned(),
            "esc" | "escape" => "escape".to_owned(),
            "bs" | "backspace" => "backspace".to_owned(),
            "del" | "delete" => "delete".to_owned(),
            "space" | "spc" => "space".to_owned(),
            "tab" => "tab".to_owned(),
            "pgup" | "pageup" | "page_up" => "pageup".to_owned(),
            "pgdn" | "pagedown" | "page_down" => "pagedown".to_owned(),
            "up" | "arrowup" => "up".to_owned(),
            "down" | "arrowdown" => "down".to_owned(),
            "left" | "arrowleft" => "left".to_owned(),
            "right" | "arrowright" => "right".to_owned(),
            "home" => "home".to_owned(),
            "end" => "end".to_owned(),
            "minus" | "-" => "minus".to_owned(),
            "equal" | "plus" | "=" => "equal".to_owned(),
            "slash" | "/" => "slash".to_owned(),
            "dot" | "period" | "." => "dot".to_owned(),
            "comma" | "," => "comma".to_owned(),
            other => other.to_owned(),
        }
    };
    let mut mods = Vec::new();
    for part in &parts[..parts.len() - 1] {
        let m = normalize(part);
        if matches!(m.as_str(), "ctrl" | "shift" | "alt" | "super") {
            mods.push(m);
        } else {
            return Err(format!("Unsupported modifier '{part}' in '{combo}'."));
        }
    }
    let key = normalize(parts[parts.len() - 1]);
    Ok((mods, key))
}

const UINPUT_PYTHON_HELPER: &str = r#"
import fcntl, json, os, struct, sys, time

EV_SYN = 0x00
EV_KEY = 0x01
EV_REL = 0x02
EV_ABS = 0x03
SYN_REPORT = 0
REL_X = 0x00
REL_Y = 0x01
REL_HWHEEL = 0x06
REL_WHEEL = 0x08
ABS_X = 0x00
ABS_Y = 0x01
BTN_LEFT = 0x110
BTN_RIGHT = 0x111
BTN_MIDDLE = 0x112
INPUT_PROP_DIRECT = 0x01

UI_SET_EVBIT = 0x40045564
UI_SET_KEYBIT = 0x40045565
UI_SET_RELBIT = 0x40045566
UI_SET_ABSBIT = 0x40045567
UI_SET_PROPBIT = 0x4004556e
UI_ABS_SETUP = 0x401c5504
UI_DEV_SETUP = 0x405c5503
UI_DEV_CREATE = 0x5501
UI_DEV_DESTROY = 0x5502

KEYS = {
    "escape": 1, "1": 2, "2": 3, "3": 4, "4": 5, "5": 6, "6": 7, "7": 8, "8": 9, "9": 10, "0": 11,
    "minus": 12, "equal": 13, "backspace": 14, "tab": 15,
    "q": 16, "w": 17, "e": 18, "r": 19, "t": 20, "y": 21, "u": 22, "i": 23, "o": 24, "p": 25,
    "leftbrace": 26, "rightbrace": 27, "enter": 28, "ctrl": 29,
    "a": 30, "s": 31, "d": 32, "f": 33, "g": 34, "h": 35, "j": 36, "k": 37, "l": 38,
    "semicolon": 39, "apostrophe": 40, "grave": 41, "shift": 42, "backslash": 43,
    "z": 44, "x": 45, "c": 46, "v": 47, "b": 48, "n": 49, "m": 50,
    "comma": 51, "dot": 52, "slash": 53, "alt": 56, "space": 57, "capslock": 58,
    "f1": 59, "f2": 60, "f3": 61, "f4": 62, "f5": 63, "f6": 64,
    "f7": 65, "f8": 66, "f9": 67, "f10": 68, "f11": 87, "f12": 88,
    "home": 102, "up": 103, "pageup": 104, "left": 105, "right": 106,
    "end": 107, "down": 108, "pagedown": 109, "insert": 110, "delete": 111,
    "super": 125,
}

def emit(fd, t, c, v):
    os.write(fd, struct.pack("<qqHHi", 0, 0, t, c, v))

def syn(fd):
    emit(fd, EV_SYN, SYN_REPORT, 0)

def to_abs(val, lo, span):
    norm = (val - lo) / max(span, 1.0)
    return max(0, min(32767, int(round(norm * 32767))))

req = json.loads(sys.stdin.read())
ops = req["ops"] if req.get("kind") == "batch" else [req]
need_kbd = any(op["kind"] == "key" for op in ops)
need_ptr = any(op["kind"] != "key" and op["kind"] != "wait" for op in ops)

fd_kbd = fd_abs = fd_rel = None
try:
    if need_kbd:
        fd_kbd = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
        fcntl.ioctl(fd_kbd, UI_SET_EVBIT, EV_KEY)
        for code in set(KEYS.values()):
            fcntl.ioctl(fd_kbd, UI_SET_KEYBIT, code)
        fcntl.ioctl(fd_kbd, UI_DEV_SETUP, struct.pack("<4H80sI", 3, 0x1234, 0x0001, 1, b"elucid-kbd", 0))
        fcntl.ioctl(fd_kbd, UI_DEV_CREATE)
    if need_ptr:
        fd_abs = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
        fcntl.ioctl(fd_abs, UI_SET_EVBIT, EV_KEY)
        fcntl.ioctl(fd_abs, UI_SET_EVBIT, EV_ABS)
        fcntl.ioctl(fd_abs, UI_SET_PROPBIT, INPUT_PROP_DIRECT)
        fcntl.ioctl(fd_abs, UI_SET_KEYBIT, BTN_LEFT)
        for a in (ABS_X, ABS_Y):
            fcntl.ioctl(fd_abs, UI_SET_ABSBIT, a)
            fcntl.ioctl(fd_abs, UI_ABS_SETUP, struct.pack("<HH6i", a, 0, 0, 0, 32767, 0, 0, 0))
        fcntl.ioctl(fd_abs, UI_DEV_SETUP, struct.pack("<4H80sI", 3, 0x1234, 0x0002, 1, b"elucid-abs", 0))
        fcntl.ioctl(fd_abs, UI_DEV_CREATE)

        fd_rel = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
        fcntl.ioctl(fd_rel, UI_SET_EVBIT, EV_KEY)
        fcntl.ioctl(fd_rel, UI_SET_EVBIT, EV_REL)
        for b in (BTN_LEFT, BTN_RIGHT, BTN_MIDDLE):
            fcntl.ioctl(fd_rel, UI_SET_KEYBIT, b)
        for r in (REL_X, REL_Y, REL_WHEEL, REL_HWHEEL):
            fcntl.ioctl(fd_rel, UI_SET_RELBIT, r)
        fcntl.ioctl(fd_rel, UI_DEV_SETUP, struct.pack("<4H80sI", 3, 0x1234, 0x0003, 1, b"elucid-mouse", 0))
        fcntl.ioctl(fd_rel, UI_DEV_CREATE)

    if need_kbd or need_ptr:
        time.sleep(0.16)

    def move_to(px, py, bx, by, bw, bh):
        emit(fd_abs, EV_ABS, ABS_X, to_abs(px, bx, bw))
        emit(fd_abs, EV_ABS, ABS_Y, to_abs(py, by, bh))
        syn(fd_abs)
        time.sleep(0.03)
        emit(fd_rel, EV_REL, REL_X, 1); syn(fd_rel)
        time.sleep(0.015)
        emit(fd_rel, EV_REL, REL_X, -1); syn(fd_rel)
        time.sleep(0.025)

    for op in ops:
        kind = op["kind"]
        if kind == "wait":
            time.sleep(max(0.05, min(10.0, float(op.get("ms", 300)) / 1000.0)))
            continue
        if kind == "key":
            mods = [KEYS[m] for m in op["mods"]]
            key = KEYS[op["key"]]
            for m in mods:
                emit(fd_kbd, EV_KEY, m, 1); syn(fd_kbd); time.sleep(0.015)
            emit(fd_kbd, EV_KEY, key, 1); syn(fd_kbd); time.sleep(0.025)
            emit(fd_kbd, EV_KEY, key, 0); syn(fd_kbd); time.sleep(0.015)
            for m in reversed(mods):
                emit(fd_kbd, EV_KEY, m, 0); syn(fd_kbd); time.sleep(0.015)
            time.sleep(0.03)
            continue

        bx, by, bw, bh = op["minX"], op["minY"], op["width"], op["height"]
        btn = {"left": BTN_LEFT, "right": BTN_RIGHT, "middle": BTN_MIDDLE}.get(op.get("button", "left"), BTN_LEFT)
        if kind in ("move", "hover"):
            move_to(op["x"], op["y"], bx, by, bw, bh)
            if kind == "hover":
                time.sleep(0.18)
        elif kind == "click":
            move_to(op["x"], op["y"], bx, by, bw, bh)
            clicks = int(op.get("clicks", 1))
            for _ in range(clicks):
                emit(fd_rel, EV_KEY, btn, 1); syn(fd_rel); time.sleep(0.035)
                emit(fd_rel, EV_KEY, btn, 0); syn(fd_rel); time.sleep(0.055)
        elif kind == "long_press":
            move_to(op["x"], op["y"], bx, by, bw, bh)
            hold = max(0.2, min(5.0, float(op.get("durationMs", 600)) / 1000.0))
            emit(fd_rel, EV_KEY, btn, 1); syn(fd_rel)
            time.sleep(hold)
            emit(fd_rel, EV_KEY, btn, 0); syn(fd_rel)
        elif kind == "drag":
            move_to(op["x"], op["y"], bx, by, bw, bh)
            emit(fd_rel, EV_KEY, btn, 1); syn(fd_rel); time.sleep(0.05)
            steps = 12
            for step_i in range(1, steps + 1):
                t = step_i / steps
                emit(fd_abs, EV_ABS, ABS_X, to_abs(op["x"] + (op["x2"] - op["x"]) * t, bx, bw))
                emit(fd_abs, EV_ABS, ABS_Y, to_abs(op["y"] + (op["y2"] - op["y"]) * t, by, bh))
                syn(fd_abs)
                time.sleep(0.015)
            emit(fd_rel, EV_KEY, btn, 0); syn(fd_rel)
        elif kind == "scroll":
            if op.get("x") is not None and op.get("y") is not None:
                move_to(op["x"], op["y"], bx, by, bw, bh)
            delta = int(op.get("delta", 0))
            hdelta = int(op.get("hdelta", 0))
            if delta != 0:
                emit(fd_rel, EV_REL, REL_WHEEL, delta); syn(fd_rel)
            if hdelta != 0:
                emit(fd_rel, EV_REL, REL_HWHEEL, hdelta); syn(fd_rel)
        time.sleep(0.03)
    time.sleep(0.04)
finally:
    for fd in (fd_rel, fd_abs, fd_kbd):
        if fd is not None:
            try:
                fcntl.ioctl(fd, UI_DEV_DESTROY)
            except Exception:
                pass
            os.close(fd)
print("OK")
"#;

fn run_uinput(payload: &Value) -> Result<(), String> {
    let python =
        on_path("python3").ok_or_else(|| "python3 is required for /dev/uinput.".to_owned())?;
    let mut child = engine_env::command(python)
        .args(["-c", UINPUT_PYTHON_HELPER])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed launching uinput helper: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(payload.to_string().as_bytes())
            .map_err(|e| format!("Failed writing uinput payload: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for uinput helper: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        Err(if err.is_empty() {
            "uinput input failed".to_owned()
        } else {
            err
        })
    }
}

pub(crate) fn send_key_combo(combo: &str) -> Result<String, String> {
    let (mods, key) = parse_key_combo(combo)?;
    #[cfg(target_os = "windows")]
    {
        let mut prefix = String::new();
        for m in &mods {
            match m.as_str() {
                "ctrl" => prefix.push('^'),
                "shift" => prefix.push('+'),
                "alt" => prefix.push('%'),
                _ => {}
            }
        }
        let body = match key.as_str() {
            "enter" => "{ENTER}".to_owned(),
            "tab" => "{TAB}".to_owned(),
            "escape" => "{ESC}".to_owned(),
            "backspace" => "{BS}".to_owned(),
            "delete" => "{DEL}".to_owned(),
            "space" => " ".to_owned(),
            "up" => "{UP}".to_owned(),
            "down" => "{DOWN}".to_owned(),
            "left" => "{LEFT}".to_owned(),
            "right" => "{RIGHT}".to_owned(),
            "home" => "{HOME}".to_owned(),
            "end" => "{END}".to_owned(),
            "pageup" => "{PGUP}".to_owned(),
            "pagedown" => "{PGDN}".to_owned(),
            other if other.starts_with('f') && other.len() <= 3 => {
                format!("{{{}}}", other.to_uppercase())
            }
            other => other.to_owned(),
        };
        let seq = format!("{prefix}{body}").replace('\'', "''");
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('{seq}')"
        );
        run_powershell(&ps)?;
        return Ok(format!("Pressed {combo}"));
    }
    if cfg!(target_os = "macos") {
        let mut using = Vec::new();
        for m in &mods {
            match m.as_str() {
                "ctrl" => using.push("control down"),
                "shift" => using.push("shift down"),
                "alt" => using.push("option down"),
                "super" => using.push("command down"),
                _ => {}
            }
        }
        let code = match key.as_str() {
            "enter" => Some(36),
            "tab" => Some(48),
            "space" => Some(49),
            "backspace" => Some(51),
            "escape" => Some(53),
            "left" => Some(123),
            "right" => Some(124),
            "down" => Some(125),
            "up" => Some(126),
            _ => None,
        };
        let suffix = if using.is_empty() {
            String::new()
        } else {
            format!(" using {{{}}}", using.join(", "))
        };
        let body = if let Some(c) = code {
            format!("tell application \"System Events\" to key code {c}{suffix}")
        } else {
            format!(
                "tell application \"System Events\" to keystroke \"{}\"{suffix}",
                key.replace('\\', "\\\\").replace('"', "\\\"")
            )
        };
        run_output("osascript", &["-e", &body])
            .ok_or_else(|| format!("Failed pressing key '{combo}' via osascript."))?;
        return Ok(format!("Pressed {combo}"));
    }
    if uinput_writable() && on_path("python3").is_some() {
        run_uinput(&json!({ "kind": "key", "mods": mods, "key": key }))?;
        return Ok(format!("Pressed {combo}"));
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() && on_path("wtype").is_some() {
        let mut args = Vec::new();
        for m in &mods {
            args.push("-M".to_owned());
            args.push(match m.as_str() {
                "super" => "logo".to_owned(),
                other => other.to_owned(),
            });
        }
        args.push("-k".to_owned());
        args.push(match key.as_str() {
            "enter" => "Return".to_owned(),
            "escape" => "Escape".to_owned(),
            "backspace" => "BackSpace".to_owned(),
            other => other.to_owned(),
        });
        for m in mods.iter().rev() {
            args.push("-m".to_owned());
            args.push(match m.as_str() {
                "super" => "logo".to_owned(),
                other => other.to_owned(),
            });
        }
        let status = engine_env::command("wtype")
            .args(&args)
            .status()
            .map_err(|e| format!("wtype failed: {e}"))?;
        if status.success() {
            return Ok(format!("Pressed {combo}"));
        }
    }
    if std::env::var_os("DISPLAY").is_some() && on_path("xdotool").is_some() {
        let xcombo = mods
            .iter()
            .chain(std::iter::once(&key))
            .cloned()
            .collect::<Vec<_>>()
            .join("+");
        let status = engine_env::command("xdotool")
            .args(["key", &xcombo])
            .status()
            .map_err(|e| format!("xdotool failed: {e}"))?;
        if status.success() {
            return Ok(format!("Pressed {combo}"));
        }
    }
    Err("No keyboard input backend available (need /dev/uinput, wtype, or xdotool).".to_owned())
}

pub(crate) fn type_text(text: &str, press_enter: bool) -> Result<String, String> {
    if text.is_empty() && !press_enter {
        return Err("Nothing to type.".to_owned());
    }
    #[cfg(target_os = "windows")]
    {
        if !text.is_empty() {
            let prev = clipboard_get().ok();
            clipboard_set(text)?;
            std::thread::sleep(Duration::from_millis(30));
            let pasted = send_key_combo("ctrl+v");
            std::thread::sleep(Duration::from_millis(140));
            if let Some(p) = prev {
                let _ = clipboard_set(&p);
            }
            pasted?;
        }
        if press_enter {
            std::thread::sleep(Duration::from_millis(30));
            send_key_combo("enter")?;
        }
        return Ok(format!("Typed {} characters", text.chars().count()));
    }
    if cfg!(target_os = "macos") {
        if !text.is_empty() {
            let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
            run_output(
                "osascript",
                &[
                    "-e",
                    &format!("tell application \"System Events\" to keystroke \"{escaped}\""),
                ],
            )
            .ok_or_else(|| "Failed typing via osascript.".to_owned())?;
        }
        if press_enter {
            send_key_combo("enter")?;
        }
        return Ok(format!("Typed {} characters", text.chars().count()));
    }
    if !text.is_empty() {
        // On Wayland/Linux with a clipboard tool, paste preserves EVERY character
        // accurately regardless of keyboard layout (e.g. Swedish `se`, åäö, /, -).
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            && on_path("wl-copy").is_some()
            && (uinput_writable() || on_path("wtype").is_some())
        {
            let previous = clipboard_get().ok();
            let active_class = active_other_window().map(|w| w.class).unwrap_or_default();
            let paste_combo = if is_terminal_class(&active_class) {
                "ctrl+shift+v"
            } else {
                "ctrl+v"
            };
            clipboard_set(text)?;
            std::thread::sleep(Duration::from_millis(30));
            let pasted = send_key_combo(paste_combo);
            std::thread::sleep(Duration::from_millis(160));
            if let Some(prev) = previous {
                let _ = clipboard_set(&prev);
            }
            pasted?;
        } else if std::env::var_os("WAYLAND_DISPLAY").is_some() && on_path("wtype").is_some() {
            let status = engine_env::command("wtype")
                .args(["--", text])
                .status()
                .map_err(|e| format!("wtype failed: {e}"))?;
            if !status.success() {
                return Err("wtype failed to type text.".to_owned());
            }
        } else if std::env::var_os("DISPLAY").is_some() && on_path("xdotool").is_some() {
            let status = engine_env::command("xdotool")
                .args(["type", "--clearmodifiers", "--", text])
                .status()
                .map_err(|e| format!("xdotool failed: {e}"))?;
            if !status.success() {
                return Err("xdotool failed to type text.".to_owned());
            }
        } else {
            return Err(
                "No typing backend available (need wl-copy + /dev/uinput, wtype, or xdotool)."
                    .to_owned(),
            );
        }
    }
    if press_enter {
        std::thread::sleep(Duration::from_millis(30));
        send_key_combo("enter")?;
    }
    Ok(if press_enter {
        format!(
            "Typed {} characters and pressed Enter",
            text.chars().count()
        )
    } else {
        format!("Typed {} characters", text.chars().count())
    })
}

/// Focus the non-Elucid window under `(x, y)` (so clicking Approve on Elucid never steals/eats the click).
pub(crate) fn focus_window_at(x: i32, y: i32) {
    if !on_hyprland() {
        return;
    }
    let my_pid = std::process::id();
    let script = format!(
        "local best = nil
         for _, w in ipairs(hl.get_windows()) do
           local aw = hl.get_active_workspace()
             local aw_name = aw and tostring(aw.name or aw.id or '') or ''
             local w_ws = (w.workspace and tostring(w.workspace.name or w.workspace.id or '')) or ''
             local cls = string.lower(tostring(w.class or ''))
             if w.pid ~= {my_pid} and cls ~= 'elucid' and cls ~= 'engine-desktop' and w.mapped ~= false and (aw_name == '' or w_ws == aw_name) then
             local wx = math.floor((w.at and w.at.x) or 0)
             local wy = math.floor((w.at and w.at.y) or 0)
             local ww = math.floor((w.size and w.size.x) or 0)
             local wh = math.floor((w.size and w.size.y) or 0)
             if {x} >= wx and {x} <= wx + ww and {y} >= wy and {y} <= wy + wh then
               if not best or (w.focus_history_id or 0) < (best.focus_history_id or 0) then best = w end
             end
           end
         end
         if best then hl.dispatch(hl.dsp.focus({{ window = best }})) return 'OK' end
         return 'NONE'"
    );
    if hyprland(&script).is_ok_and(|r| r.contains("OK")) {
        std::thread::sleep(Duration::from_millis(65));
    }
}

/// Pick the strongest OCR match for a button/label click:
/// standalone buttons (`line_words <= 4`) ALWAYS beat words buried inside prose sentences!
pub(crate) fn best_text_match<'a>(
    items: &'a [ScreenTextItem],
    query: &str,
) -> Option<&'a ScreenTextItem> {
    let q = normalize_ocr_text(query);
    if q.is_empty() {
        return None;
    }
    let fb = core_button_query(&q);
    items
        .iter()
        .filter_map(|i| {
            let t = normalize_ocr_text(&i.text);
            let q_compact = q.replace(' ', "");
            let t_compact = t.replace(' ', "");
            let full_hit = t.contains(&q) || t_compact.contains(&q_compact);
            let fb_hit = !full_hit && fb.as_deref().is_some_and(|f| t.contains(f));
            if !full_hit && !fb_hit {
                return None;
            }
            let exact = i32::from(t == q || t_compact == q_compact);
            let fb_exact = i32::from(fb.as_deref().is_some_and(|f| t == f));
            // Detected UI button pills beat standalone labels, which ALWAYS beat words inside prose!
            let button = i32::from(i.is_button);
            let standalone = i32::from(i.line_words <= 4);
            let full_score = i32::from(full_hit);
            let tight = i32::from(t.len() <= q.len() + 6);
            Some((
                (
                    button,
                    standalone,
                    exact,
                    full_score,
                    fb_exact,
                    tight,
                    i.conf,
                    -(i.line_words as i32),
                ),
                i,
            ))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, item)| item)
}

pub(crate) fn find_best_text_target(query: &str) -> Result<ScreenTextItem, String> {
    let (_, items) = screen_text(Some(query))?;
    let active_rect = active_other_window()
        .filter(|w| !w.class.eq_ignore_ascii_case("elucid") && w.width > 0 && w.height > 0)
        .map(|w| vec![(w.x, w.y, w.x + w.width, w.y + w.height)]);
    let in_active: Vec<ScreenTextItem> = match &active_rect {
        Some(rect) => items
            .iter()
            .filter(|i| point_in_any_rect(i.x, i.y, rect))
            .cloned()
            .collect(),
        None => Vec::new(),
    };
    let pool = if in_active.iter().any(|i| i.line_words <= 4)
        || (!in_active.is_empty() && !items.iter().any(|i| i.line_words <= 4))
    {
        &in_active
    } else {
        &items
    };
    best_text_match(pool, query)
        .or_else(|| best_text_match(&items, query))
        .cloned()
        .ok_or_else(|| format!("Could not find '{query}' on screen (outside Elucid's bar)."))
}

pub(crate) fn click_text(
    query: &str,
    button: &str,
    double: bool,
) -> Result<(ScreenTextItem, String), String> {
    let hit = find_best_text_target(query)?;
    let action = if double {
        "double_click"
    } else if button.eq_ignore_ascii_case("right") {
        "right_click"
    } else {
        "click"
    };
    let msg = input_action(&json!({
        "action": action,
        "x": hit.x,
        "y": hit.y,
        "button": button,
    }))?;
    Ok((hit, msg))
}

// ---------------------------------------------------------------------------
// Fast screen-change verification (detects missed clicks & stalls)
// ---------------------------------------------------------------------------

/// Capture a tiny 160x100 grayscale screen fingerprint (~40ms) to verify whether a GUI action took effect.
pub(crate) fn screen_fingerprint() -> Option<Vec<u8>> {
    let ffmpeg = on_path("ffmpeg")?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("elucid-fp-{}-{stamp}.png", std::process::id()));
    let tmp_str = tmp.to_string_lossy().into_owned();
    #[cfg(target_os = "windows")]
    let ok = win_capture_png(&tmp_str);
    #[cfg(not(target_os = "windows"))]
    let ok = if cfg!(target_os = "macos") {
        engine_env::command("screencapture")
            .args(["-x", &tmp_str])
            .stdin(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    } else {
        engine_env::command("grim")
            .args(["-s", "0.25", &tmp_str])
            .stdin(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    if !ok {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    let out = engine_env::command(ffmpeg)
        .args([
            "-loglevel",
            "error",
            "-i",
            &tmp_str,
            "-vf",
            "scale=160:100,format=gray",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "gray",
            "-",
        ])
        .stdin(Stdio::null())
        .output()
        .ok();
    let _ = std::fs::remove_file(&tmp);
    out.filter(|o| o.status.success() && o.stdout.len() >= 16_000)
        .map(|o| o.stdout)
}

/// Percentage (0.0..100.0) of pixels that changed significantly (>12 gray levels) between two fingerprints.
pub(crate) fn screen_diff_percent(before: &[u8], after: &[u8]) -> f32 {
    let n = before.len().min(after.len());
    if n == 0 {
        return 0.0;
    }
    let changed = before[..n]
        .iter()
        .zip(&after[..n])
        .filter(|(a, b)| a.abs_diff(**b) > 12)
        .count();
    (changed as f32 * 100.0) / (n as f32)
}

/// Resolve either logical desktop coordinates or Elucid [0..999] normalized coordinates.
pub(crate) fn resolve_screen_xy(
    arguments: &Value,
    x_key: &str,
    y_key: &str,
    bounds: DesktopBounds,
) -> Option<(f64, f64)> {
    let x = arguments.get(x_key).and_then(Value::as_f64)?;
    let y = arguments.get(y_key).and_then(Value::as_f64)?;
    let normalized = arguments
        .get("normalized")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if normalized {
        let nx = (x.clamp(0.0, 999.0) / 999.0) * bounds.width + bounds.min_x;
        let ny = (y.clamp(0.0, 999.0) / 999.0) * bounds.height + bounds.min_y;
        Some((nx, ny))
    } else {
        Some((x, y))
    }
}

/// Resolve scroll `(delta, hdelta)` supporting Elucid `direction` + `amount` (1..8) OR legacy `delta`.
pub(crate) fn resolve_scroll_deltas(arguments: &Value) -> (i64, i64) {
    if let Some(dir) = arguments.get("direction").and_then(Value::as_str) {
        let amount = arguments
            .get("amount")
            .and_then(Value::as_i64)
            .unwrap_or(4)
            .clamp(1, 12);
        return match dir.trim().to_ascii_lowercase().as_str() {
            "up" => (amount, 0),
            "down" => (-amount, 0),
            "left" => (0, -amount),
            "right" => (0, amount),
            _ => (-amount, 0),
        };
    }
    let delta = arguments.get("delta").and_then(Value::as_i64).unwrap_or(-4);
    let hdelta = arguments.get("hdelta").and_then(Value::as_i64).unwrap_or(0);
    (delta, hdelta)
}

/// Pre-flight validation of `computer_input` (including `key`/`hotkey` chords and every `batch` step)
/// so invalid arguments fail immediately BEFORE requesting user approval!
pub(crate) fn validate_input_action(arguments: &Value) -> Result<(), String> {
    let action = arguments
        .get("action")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "computer_input requires 'action' (type, key, hotkey, click, double_click, triple_click, right_click, long_press, hover, move, drag, scroll, wait, or batch)."
                .to_owned()
        })?;
    match action.as_str() {
        "type" => {
            let text = arguments.get("text").and_then(Value::as_str).unwrap_or("");
            let enter = arguments
                .get("enter")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let clear = arguments
                .get("clear")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if text.is_empty() && !enter && !clear {
                return Err("type action requires 'text', 'clear', or 'enter'.".to_owned());
            }
            Ok(())
        }
        "key" | "hotkey" => {
            let combo = arguments
                .get("key")
                .or_else(|| arguments.get("combo"))
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    format!(
                        "{action} requires a 'key' or 'combo' string (e.g. 'ctrl+l', 'Return')."
                    )
                })?;
            parse_key_combo(combo).map(|_| ())
        }
        "click" | "double_click" | "triple_click" | "right_click" | "long_press" => {
            let has_xy = arguments.get("x").and_then(Value::as_f64).is_some()
                && arguments.get("y").and_then(Value::as_f64).is_some();
            let has_text = arguments
                .get("text")
                .and_then(Value::as_str)
                .is_some_and(|t| !t.trim().is_empty());
            if !has_xy && !has_text {
                if arguments.get("ref").is_some() {
                    return Err("Do not pass 'ref' to computer_input. Use click_text {\"text\":\"Button label\"} or numeric x and y.".to_owned());
                }
                return Err(format!(
                    "{action} requires numeric x and y (or 'text' label)."
                ));
            }
            Ok(())
        }
        "move" | "hover" => {
            if arguments.get("x").and_then(Value::as_f64).is_none()
                || arguments.get("y").and_then(Value::as_f64).is_none()
            {
                return Err(format!("{action} requires numeric x and y coordinates."));
            }
            Ok(())
        }
        "drag" => {
            if arguments.get("x").and_then(Value::as_f64).is_none()
                || arguments.get("y").and_then(Value::as_f64).is_none()
                || arguments.get("x2").and_then(Value::as_f64).is_none()
                || arguments.get("y2").and_then(Value::as_f64).is_none()
            {
                return Err("drag requires numeric x, y, x2, and y2 coordinates.".to_owned());
            }
            Ok(())
        }
        "scroll" | "wait" => Ok(()),
        "batch" => {
            let steps = arguments
                .get("steps")
                .and_then(Value::as_array)
                .filter(|arr| !arr.is_empty())
                .ok_or_else(|| "batch requires a non-empty 'steps' array.".to_owned())?;
            if steps.len() > 8 {
                return Err("batch supports at most 8 steps per approval.".to_owned());
            }
            for (i, step) in steps.iter().enumerate() {
                if step.get("action").and_then(Value::as_str) == Some("batch") {
                    return Err("Nested batch actions are not allowed.".to_owned());
                }
                validate_input_action(step).map_err(|e| format!("Step {}: {e}", i + 1))?;
            }
            Ok(())
        }
        _ => Err(format!(
            "Unknown computer_input action '{action}'. Use type, key, hotkey, click, double_click, triple_click, right_click, long_press, hover, move, drag, scroll, wait, or batch."
        )),
    }
}

pub(crate) fn input_action(arguments: &Value) -> Result<String, String> {
    validate_input_action(arguments)?;
    let action = arguments
        .get("action")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let bounds = compute_desktop_bounds(&list_monitors());
    match action.as_str() {
        "wait" => {
            let ms = arguments
                .get("ms")
                .and_then(Value::as_u64)
                .unwrap_or(500)
                .clamp(50, 10_000);
            std::thread::sleep(Duration::from_millis(ms));
            Ok(format!("Waited {ms} ms"))
        }
        "batch" => {
            let steps = arguments
                .get("steps")
                .and_then(Value::as_array)
                .ok_or_else(|| "batch requires steps array.".to_owned())?;
            // Fast path: if all steps are pure uinput ops (no text/click-by-label), run in ONE uinput session!
            let can_fuse = uinput_writable()
                && on_path("python3").is_some()
                && steps.iter().all(|st| {
                    let a = st.get("action").and_then(Value::as_str).unwrap_or("");
                    matches!(
                        a,
                        "key" | "hotkey" | "move" | "hover" | "drag" | "scroll" | "wait"
                    ) || (matches!(
                        a,
                        "click" | "double_click" | "triple_click" | "right_click" | "long_press"
                    ) && st.get("x").is_some()
                        && st.get("y").is_some())
                });
            if can_fuse {
                let mut ops = Vec::with_capacity(steps.len());
                for st in steps {
                    let a = st
                        .get("action")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    match a.as_str() {
                        "wait" => ops.push(json!({ "kind": "wait", "ms": st.get("ms").and_then(Value::as_u64).unwrap_or(400) })),
                        "key" | "hotkey" => {
                            let combo = st.get("key").or_else(|| st.get("combo")).and_then(Value::as_str).unwrap_or("");
                            let (mods, key) = parse_key_combo(combo)?;
                            ops.push(json!({ "kind": "key", "mods": mods, "key": key }));
                        }
                        "scroll" => {
                            let (delta, hdelta) = resolve_scroll_deltas(st);
                            let xy = resolve_screen_xy(st, "x", "y", bounds);
                            ops.push(json!({
                                "kind": "scroll",
                                "minX": bounds.min_x, "minY": bounds.min_y, "width": bounds.width, "height": bounds.height,
                                "x": xy.map(|p| p.0), "y": xy.map(|p| p.1),
                                "delta": delta, "hdelta": hdelta,
                            }));
                        }
                        _ => {
                            let (px, py) = resolve_screen_xy(st, "x", "y", bounds)
                                .ok_or_else(|| format!("{a} requires x and y."))?;
                            if matches!(a.as_str(), "click" | "double_click" | "triple_click" | "right_click" | "long_press") {
                                focus_window_at(px.round() as i32, py.round() as i32);
                            }
                            let p2 = resolve_screen_xy(st, "x2", "y2", bounds);
                            let clicks = match a.as_str() {
                                "double_click" => 2,
                                "triple_click" => 3,
                                _ => 1,
                            };
                            let button = if a == "right_click" {
                                "right"
                            } else {
                                st.get("button").and_then(Value::as_str).unwrap_or("left")
                            };
                            let kind = match a.as_str() {
                                "click" | "double_click" | "triple_click" | "right_click" => "click",
                                other => other,
                            };
                            ops.push(json!({
                                "kind": kind,
                                "minX": bounds.min_x, "minY": bounds.min_y, "width": bounds.width, "height": bounds.height,
                                "x": px, "y": py,
                                "x2": p2.map(|p| p.0), "y2": p2.map(|p| p.1),
                                "button": button, "clicks": clicks,
                                "durationMs": st.get("duration_ms").and_then(Value::as_u64).unwrap_or(600),
                            }));
                        }
                    }
                }
                run_uinput(&json!({ "kind": "batch", "ops": ops }))?;
                return Ok(format!("Completed {} fused desktop steps", ops.len()));
            }
            let mut results = Vec::with_capacity(steps.len());
            for step in steps {
                results.push(input_action(step)?);
            }
            Ok(results.join(" → "))
        }
        "type" => {
            // Elucid atomic compound type: optional (x, y) click-to-focus + clear + multiline Enter + enter!
            if let Some((px, py)) = resolve_screen_xy(arguments, "x", "y", bounds) {
                input_action(&json!({ "action": "click", "x": px, "y": py }))?;
                std::thread::sleep(Duration::from_millis(45));
            }
            let clear = arguments
                .get("clear")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if clear {
                let select_all = if cfg!(target_os = "macos") {
                    "super+a"
                } else {
                    "ctrl+a"
                };
                send_key_combo(select_all)?;
                std::thread::sleep(Duration::from_millis(25));
                send_key_combo("backspace")?;
                std::thread::sleep(Duration::from_millis(25));
            }
            let text = arguments
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .replace("\r\n", "\n")
                .replace('\r', "\n");
            let press_enter = arguments
                .get("enter")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let lines: Vec<&str> = text.split('\n').collect();
            if lines.len() <= 1 {
                type_text(&text, press_enter)
            } else {
                for (idx, chunk) in lines.iter().enumerate() {
                    if idx > 0 {
                        send_key_combo("enter")?;
                        std::thread::sleep(Duration::from_millis(30));
                    }
                    if !chunk.is_empty() {
                        type_text(chunk, false)?;
                    }
                }
                if press_enter && !text.ends_with('\n') {
                    send_key_combo("enter")?;
                }
                Ok(format!("Typed {} lines", lines.len()))
            }
        }
        "key" | "hotkey" => {
            let key = arguments
                .get("key")
                .or_else(|| arguments.get("combo"))
                .and_then(Value::as_str)
                .ok_or_else(|| "key requires a 'key' or 'combo' string.".to_owned())?;
            send_key_combo(key)
        }
        "click" | "double_click" | "triple_click" | "right_click" | "long_press" | "hover"
        | "move" | "drag" | "scroll" => {
            let xy = resolve_screen_xy(arguments, "x", "y", bounds);
            let xy2 = resolve_screen_xy(arguments, "x2", "y2", bounds);
            let button = match action.as_str() {
                "right_click" => "right",
                _ => arguments
                    .get("button")
                    .and_then(Value::as_str)
                    .unwrap_or("left"),
            };
            let clicks = match action.as_str() {
                "double_click" => 2,
                "triple_click" => 3,
                _ => 1,
            };
            let (delta, hdelta) = resolve_scroll_deltas(arguments);
            let duration_ms = arguments
                .get("duration_ms")
                .and_then(Value::as_u64)
                .unwrap_or(600);
            let kind = match action.as_str() {
                "click" | "double_click" | "triple_click" | "right_click" => "click",
                other => other,
            };
            if kind == "click"
                && xy.is_none()
                && let Some(label) = arguments
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|t| !t.trim().is_empty())
            {
                let (hit, msg) = click_text(label, button, action == "double_click")?;
                return Ok(format!(
                    "Clicked '{}' at ({}, {}): {msg}",
                    hit.text, hit.x, hit.y
                ));
            }
            if matches!(kind, "click" | "long_press")
                && let Some((px, py)) = xy
            {
                focus_window_at(px.round() as i32, py.round() as i32);
            }
            if uinput_writable() && on_path("python3").is_some() {
                run_uinput(&json!({
                    "kind": kind,
                    "minX": bounds.min_x,
                    "minY": bounds.min_y,
                    "width": bounds.width,
                    "height": bounds.height,
                    "x": xy.map(|p| p.0),
                    "y": xy.map(|p| p.1),
                    "x2": xy2.map(|p| p.0),
                    "y2": xy2.map(|p| p.1),
                    "button": button,
                    "clicks": clicks,
                    "delta": delta,
                    "hdelta": hdelta,
                    "durationMs": duration_ms,
                }))?;
                return Ok(match action.as_str() {
                    "move" | "hover" => format!(
                        "{action} at ({:.0}, {:.0})",
                        xy.map(|p| p.0).unwrap_or(0.0),
                        xy.map(|p| p.1).unwrap_or(0.0)
                    ),
                    "scroll" => format!("Scrolled v={delta} h={hdelta}"),
                    "drag" => format!(
                        "Dragged ({:.0}, {:.0}) -> ({:.0}, {:.0})",
                        xy.map(|p| p.0).unwrap_or(0.0),
                        xy.map(|p| p.1).unwrap_or(0.0),
                        xy2.map(|p| p.0).unwrap_or(0.0),
                        xy2.map(|p| p.1).unwrap_or(0.0)
                    ),
                    "long_press" => format!(
                        "Long-pressed ({:.0}, {:.0}) for {duration_ms}ms",
                        xy.map(|p| p.0).unwrap_or(0.0),
                        xy.map(|p| p.1).unwrap_or(0.0)
                    ),
                    _ => format!(
                        "{action} at ({:.0}, {:.0})",
                        xy.map(|p| p.0).unwrap_or(0.0),
                        xy.map(|p| p.1).unwrap_or(0.0)
                    ),
                });
            }
            #[cfg(target_os = "windows")]
            {
                let px = xy.map(|p| p.0.round() as i32).unwrap_or(0);
                let py = xy.map(|p| p.1.round() as i32).unwrap_or(0);
                let win_decl = "Add-Type 'using System; using System.Runtime.InteropServices; public class M { [DllImport(\"user32.dll\")] public static extern bool SetCursorPos(int x, int y); [DllImport(\"user32.dll\")] public static extern void mouse_event(uint f, int dx, int dy, int d, UIntPtr e); }';";
                let ps = match kind {
                    "move" | "hover" => {
                        format!("{win_decl} [M]::SetCursorPos({px},{py}) | Out-Null")
                    }
                    "click" => {
                        let (down, up) = match button {
                            "right" => ("0x0008", "0x0010"),
                            "middle" => ("0x0020", "0x0040"),
                            _ => ("0x0002", "0x0004"),
                        };
                        format!(
                            "{win_decl} [M]::SetCursorPos({px},{py}) | Out-Null; Start-Sleep -Milliseconds 30; for($i=0;$i -lt {clicks};$i++){{ [M]::mouse_event({down},0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 35; [M]::mouse_event({up},0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 50 }}"
                        )
                    }
                    "long_press" => format!(
                        "{win_decl} [M]::SetCursorPos({px},{py}) | Out-Null; [M]::mouse_event(0x0002,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds {duration_ms}; [M]::mouse_event(0x0004,0,0,0,[UIntPtr]::Zero)"
                    ),
                    "scroll" => {
                        let wheel = delta * 120;
                        format!("{win_decl} [M]::mouse_event(0x0800,0,0,{wheel},[UIntPtr]::Zero)")
                    }
                    "drag" => {
                        let px2 = xy2.map(|p| p.0.round() as i32).unwrap_or(px);
                        let py2 = xy2.map(|p| p.1.round() as i32).unwrap_or(py);
                        format!(
                            "{win_decl} [M]::SetCursorPos({px},{py}) | Out-Null; [M]::mouse_event(0x0002,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [M]::SetCursorPos({px2},{py2}) | Out-Null; Start-Sleep -Milliseconds 60; [M]::mouse_event(0x0004,0,0,0,[UIntPtr]::Zero)"
                        )
                    }
                    _ => return Err(format!("Unsupported Windows mouse action: {action}")),
                };
                run_powershell(&ps)?;
                return Ok(format!("{action} at ({px}, {py})"));
            }
            #[cfg(not(target_os = "windows"))]
            Err(
                "No mouse input backend available (need writable /dev/uinput and python3)."
                    .to_owned(),
            )
        }
        _ => Err(format!("Unknown computer_input action '{action}'.")),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CameraDevice {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CameraCapture {
    pub data_url: String,
    pub device: String,
    pub device_name: String,
    pub bytes: usize,
    pub captured_at_ms: i64,
}

pub fn list_cameras() -> Vec<CameraDevice> {
    #[cfg(target_os = "windows")]
    {
        let Some(ffmpeg) = on_path("ffmpeg").or_else(|| on_path("ffmpeg.exe")) else {
            return Vec::new();
        };
        let out = engine_env::command(ffmpeg)
            .args(["-list_devices", "true", "-f", "dshow", "-i", "dummy"])
            .stdin(Stdio::null())
            .output()
            .ok();
        let mut cams = Vec::new();
        if let Some(o) = out {
            let text = String::from_utf8_lossy(&o.stderr);
            for line in text.lines() {
                if line.contains("(video)")
                    && let Some(first) = line.find('"')
                    && let Some(end) = line[first + 1..].find('"')
                {
                    let name = line[first + 1..first + 1 + end].to_owned();
                    cams.push(CameraDevice {
                        id: format!("video={name}"),
                        name,
                    });
                }
            }
        }
        return cams;
    }
    #[cfg(not(target_os = "windows"))]
    {
        if cfg!(target_os = "macos") {
            if on_path("ffmpeg").is_some() {
                return vec![CameraDevice {
                    id: "0".to_owned(),
                    name: "Default camera".to_owned(),
                }];
            }
            return Vec::new();
        }
        let mut devices = Vec::new();
        let Ok(entries) = std::fs::read_dir("/sys/class/video4linux") else {
            return devices;
        };
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().into_owned();
            if !fname.starts_with("video") {
                continue;
            }
            let dev_path = format!("/dev/{fname}");
            if !Path::new(&dev_path).exists() {
                continue;
            }
            // Only primary capture nodes (`index == 0`) — `index == 1` is metadata.
            let idx = std::fs::read_to_string(entry.path().join("index"))
                .unwrap_or_default()
                .trim()
                .to_owned();
            if !idx.is_empty() && idx != "0" {
                continue;
            }
            let raw_name = std::fs::read_to_string(entry.path().join("name"))
                .unwrap_or_else(|_| fname.clone())
                .trim()
                .to_owned();
            // Deduplicate repeated colon prefixes while keeping distinct suffixes like "ASUS IR camera".
            let clean_name = match raw_name.split_once(':') {
                Some((a, b)) => {
                    let (a, b) = (a.trim(), b.trim());
                    if b.to_lowercase().contains("ir") && !a.to_lowercase().contains("ir") {
                        b.to_owned()
                    } else if !a.is_empty() {
                        a.to_owned()
                    } else {
                        raw_name.clone()
                    }
                }
                None => raw_name.clone(),
            };
            devices.push(CameraDevice {
                id: dev_path,
                name: clean_name,
            });
        }
        // Prefer standard RGB cameras ahead of IR / Windows Hello cameras.
        devices.sort_by_key(|d| {
            let lower = d.name.to_lowercase();
            let is_ir = lower.contains(" ir ")
                || lower.ends_with(" ir")
                || lower.contains("infrared")
                || lower.contains("ir camera");
            (is_ir, d.id.clone())
        });
        devices
    }
}

pub fn capture_camera(preferred_device: Option<&str>) -> Result<CameraCapture, String> {
    let ffmpeg =
        on_path("ffmpeg").ok_or_else(|| "ffmpeg is required for camera capture.".to_owned())?;
    let cameras = list_cameras();
    let chosen = preferred_device
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|id| {
            cameras
                .iter()
                .find(|c| c.id == id)
                .cloned()
                .unwrap_or_else(|| CameraDevice {
                    id: id.to_owned(),
                    name: id.to_owned(),
                })
        })
        .or_else(|| cameras.first().cloned())
        .ok_or_else(|| "No camera was found on this computer.".to_owned())?;

    let tmp = std::env::temp_dir().join(format!(
        "elucid-cam-{}-{}.jpg",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));
    let tmp_str = tmp.to_string_lossy().into_owned();
    let input_args: Vec<&str> = if cfg!(target_os = "windows") {
        vec!["-f", "dshow", "-i", &chosen.id]
    } else if cfg!(target_os = "macos") {
        vec!["-f", "avfoundation", "-framerate", "30", "-i", &chosen.id]
    } else {
        vec!["-f", "v4l2", "-i", &chosen.id]
    };

    // Skip the first 2 frames so auto-exposure settles on whiteboards/paper diagrams.
    let mut args = vec!["-y", "-loglevel", "error"];
    args.extend(&input_args);
    args.extend([
        "-vf",
        "select='gte(n,2)',scale='min(1280,iw)':-1",
        "-fps_mode",
        "vfr",
        "-frames:v",
        "1",
        "-q:v",
        "4",
        &tmp_str,
    ]);
    let ok = engine_env::command(&ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
        && tmp.exists()
        && std::fs::metadata(&tmp)
            .map(|m| m.len() > 0)
            .unwrap_or(false);

    if !ok {
        // Fallback: single immediate frame for virtual cameras that only deliver 1 frame.
        let mut fallback = vec!["-y", "-loglevel", "error"];
        fallback.extend(&input_args);
        fallback.extend([
            "-vf",
            "scale='min(1280,iw)':-1",
            "-frames:v",
            "1",
            "-q:v",
            "4",
            &tmp_str,
        ]);
        let out = engine_env::command(&ffmpeg)
            .args(&fallback)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Failed to run ffmpeg: {e}"))?;
        if !out.status.success() || !tmp.exists() {
            let _ = std::fs::remove_file(&tmp);
            let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            return Err(if err.is_empty() {
                format!("Could not capture a frame from {}.", chosen.name)
            } else {
                err
            });
        }
    }

    let bytes = std::fs::read(&tmp).map_err(|e| format!("Failed reading camera frame: {e}"))?;
    let _ = std::fs::remove_file(&tmp);
    if bytes.is_empty() {
        return Err(format!("Camera {} returned an empty image.", chosen.name));
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let captured_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Ok(CameraCapture {
        data_url: format!("data:image/jpeg;base64,{encoded}"),
        device: chosen.id,
        device_name: chosen.name,
        bytes: bytes.len(),
        captured_at_ms,
    })
}

// ---------------------------------------------------------------------------
// Audio output switching, mic mute, and read-only PC diagnostics
// ---------------------------------------------------------------------------

pub(crate) fn switch_audio_output(headphones: bool) -> Result<String, String> {
    if cfg!(target_os = "macos") {
        return Err(
            "Audio output switching via voice is currently Linux/PipeWire only.".to_owned(),
        );
    }
    let status = run_output("wpctl", &["status"])
        .ok_or_else(|| "wpctl is not available for switching audio outputs.".to_owned())?;
    let needles: &[&str] = if headphones {
        &[
            "headphone",
            "headset",
            "bluetooth",
            "airpods",
            "buds",
            "earphone",
        ]
    } else {
        &["speaker", "hdmi", "monitor", "line out", "analog"]
    };
    let mut in_sinks = false;
    let mut found: Option<(String, String)> = None;
    for line in status.lines() {
        let trimmed = line.trim();
        if trimmed.contains("Sinks:") {
            in_sinks = true;
            continue;
        }
        if in_sinks
            && (trimmed.contains("Sources:")
                || trimmed.contains("Filters:")
                || trimmed.contains("Streams:")
                || trimmed.starts_with("Video"))
        {
            break;
        }
        if !in_sinks {
            continue;
        }
        let cleaned = trimmed.trim_start_matches(['│', '├', '└', '─', ' ', '*']);
        let Some((id_str, rest)) = cleaned.split_once('.') else {
            continue;
        };
        let id = id_str.trim();
        if !id.chars().all(|c| c.is_ascii_digit()) || id.is_empty() {
            continue;
        }
        let name = rest.split('[').next().unwrap_or(rest).trim();
        let lower = name.to_lowercase();
        if needles.iter().any(|n| lower.contains(n)) {
            found = Some((id.to_owned(), name.to_owned()));
            break;
        }
    }
    let (id, name) = found.ok_or_else(|| {
        if headphones {
            "No headphones audio output was found.".to_owned()
        } else {
            "No speaker audio output was found.".to_owned()
        }
    })?;
    run_output("wpctl", &["set-default", &id])
        .ok_or_else(|| format!("Could not switch audio output to {name}."))?;
    Ok(name)
}

pub(crate) fn set_mic_mute(muted: bool) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        let vol = if muted { "0" } else { "80" };
        run_output(
            "osascript",
            &["-e", &format!("set volume input volume {vol}")],
        )
        .ok_or_else(|| "Could not change microphone mute state.".to_owned())?;
        return Ok(());
    }
    let state = if muted { "1" } else { "0" };
    run_output("wpctl", &["set-mute", "@DEFAULT_AUDIO_SOURCE@", state])
        .or_else(|| run_output("pactl", &["set-source-mute", "@DEFAULT_SOURCE@", state]))
        .ok_or_else(|| "Could not change microphone mute state.".to_owned())?;
    Ok(())
}

/// Read-only PC diagnostics (CPU, RAM, disk, battery, top processes, audio).
pub(crate) fn system_info() -> Value {
    #[cfg(target_os = "windows")]
    {
        let info = run_powershell(
            "$os=Get-CimInstance Win32_OperatingSystem; $d=Get-CimInstance Win32_LogicalDisk -Filter \"DeviceID='C:'\"; $p=Get-Process | Sort-Object CPU -Descending | Select-Object -First 5 | ForEach-Object { \"$($_.ProcessName) $([math]::Round($_.CPU,1))s\" }; @{ memory=\"$([math]::Round(($os.TotalVisibleMemorySize-$os.FreePhysicalMemory)/1MB,1))GiB used of $([math]::Round($os.TotalVisibleMemorySize/1MB,1))GiB\"; diskC=\"$([math]::Round(($d.Size-$d.FreeSpace)/1GB,1))G used of $([math]::Round($d.Size/1GB,1))G ($([math]::Round($d.FreeSpace/1GB,1))G free)\"; topProcesses=$p } | ConvertTo-Json -Compress",
        );
        if let Ok(raw) = info
            && let Ok(parsed) = serde_json::from_str::<Value>(&raw)
        {
            return parsed;
        }
    }
    let load = std::fs::read_to_string("/proc/loadavg").ok().and_then(|t| {
        let mut p = t.split_whitespace();
        Some(format!("{} / {} / {}", p.next()?, p.next()?, p.next()?))
    });
    let memory = run_output("free", &["-h"]).and_then(|t| {
        let cols: Vec<&str> = t.lines().nth(1)?.split_whitespace().collect();
        Some(format!(
            "{} used of {} ({} available)",
            cols.get(2)?,
            cols.get(1)?,
            cols.get(6)?
        ))
    });
    let disk = run_output("df", &["-h", "/"]).and_then(|t| {
        let cols: Vec<&str> = t.lines().nth(1)?.split_whitespace().collect();
        Some(format!(
            "{} used of {} ({}, {} free)",
            cols.get(2)?,
            cols.get(1)?,
            cols.get(4)?,
            cols.get(3)?
        ))
    });
    let battery = std::fs::read_dir("/sys/class/power_supply")
        .ok()
        .and_then(|entries| {
            for entry in entries.flatten() {
                let path = entry.path();
                let kind = std::fs::read_to_string(path.join("type")).unwrap_or_default();
                if kind.trim().eq_ignore_ascii_case("battery") {
                    let cap = std::fs::read_to_string(path.join("capacity")).ok()?;
                    let st = std::fs::read_to_string(path.join("status")).unwrap_or_default();
                    return Some(format!("{}% ({})", cap.trim(), st.trim()));
                }
            }
            None
        });
    let top_cpu: Vec<String> = run_output("ps", &["-eo", "comm,%cpu,%mem", "--sort=-%cpu"])
        .map(|t| {
            t.lines()
                .skip(1)
                .take(5)
                .map(|l| l.trim().to_owned())
                .collect()
        })
        .unwrap_or_default();
    let cameras: Vec<String> = list_cameras().into_iter().map(|c| c.name).collect();
    json!({
        "loadAvg": load,
        "memory": memory,
        "diskRoot": disk,
        "battery": battery,
        "topCpuProcesses": top_cpu,
        "cameras": cameras,
    })
}

// ---------------------------------------------------------------------------
// Live real-time camera stream (persistent ffmpeg MJPEG pipe, ~5 fps)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CameraLiveEvent {
    #[serde(rename_all = "camelCase")]
    Ready {
        device: String,
        device_name: String,
    },
    #[serde(rename_all = "camelCase")]
    Frame {
        data_url: String,
        bytes: usize,
        captured_at_ms: i64,
        change_score: f32,
    },
    Stopped {
        error: Option<String>,
    },
}

/// Fast coarse visual-change estimate between two JPEG frames (0.0 = same, 1.0 = very different).
pub(crate) fn jpeg_change_score(prev: &[u8], curr: &[u8]) -> f32 {
    if prev.is_empty() || curr.is_empty() {
        return 1.0;
    }
    let len_diff = (prev.len() as f32 - curr.len() as f32).abs()
        / (prev.len().max(curr.len()) as f32).max(1.0);
    // Compare 32-bin coarse byte histograms from the middle entropy payload (skipping JPEG headers).
    let hist = |bytes: &[u8]| -> [f32; 32] {
        let mut h = [0.0f32; 32];
        let start = bytes.len().min(600);
        let slice = &bytes[start..];
        let step = (slice.len() / 512).max(1);
        let mut count = 0.0f32;
        for &b in slice.iter().step_by(step) {
            h[(b >> 3) as usize] += 1.0;
            count += 1.0;
        }
        if count > 0.0 {
            for v in &mut h {
                *v /= count;
            }
        }
        h
    };
    let ha = hist(prev);
    let hb = hist(curr);
    let l1: f32 = ha
        .iter()
        .zip(hb.iter())
        .map(|(a, b)| (a - b).abs())
        .sum::<f32>()
        * 0.5;
    (len_diff * 0.55 + l1 * 0.85).clamp(0.0, 1.0)
}

#[derive(Default)]
pub(crate) struct CameraLive {
    state: std::sync::Mutex<Option<CameraLiveHandle>>,
    latest: std::sync::Arc<std::sync::Mutex<Option<CameraCapture>>>,
}

struct CameraLiveHandle {
    stop: std::sync::Arc<AtomicBool>,
    child: std::sync::Arc<std::sync::Mutex<Option<std::process::Child>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for CameraLive {
    fn drop(&mut self) {
        self.stop();
    }
}

impl CameraLive {
    pub(crate) fn latest(&self) -> Option<CameraCapture> {
        self.latest.lock().ok().and_then(|guard| guard.clone())
    }

    pub(crate) fn stop(&self) {
        let handle = self.state.lock().ok().and_then(|mut guard| guard.take());
        if let Some(mut handle) = handle {
            handle.stop.store(true, Ordering::SeqCst);
            if let Ok(mut child_guard) = handle.child.lock()
                && let Some(mut child) = child_guard.take()
            {
                let _ = child.kill();
                let _ = child.wait();
            }
            if let Some(thread) = handle.thread.take() {
                let _ = thread.join();
            }
        }
        if let Ok(mut guard) = self.latest.lock() {
            *guard = None;
        }
    }

    pub(crate) fn start(
        &self,
        preferred_device: Option<&str>,
        sink: tokio::sync::mpsc::UnboundedSender<CameraLiveEvent>,
    ) -> Result<(), String> {
        self.stop();
        let ffmpeg = on_path("ffmpeg")
            .ok_or_else(|| "ffmpeg is required for live camera vision.".to_owned())?;
        let cameras = list_cameras();
        let chosen = preferred_device
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|id| {
                cameras
                    .iter()
                    .find(|c| c.id == id)
                    .cloned()
                    .unwrap_or_else(|| CameraDevice {
                        id: id.to_owned(),
                        name: id.to_owned(),
                    })
            })
            .or_else(|| cameras.first().cloned())
            .ok_or_else(|| "No camera was found on this computer.".to_owned())?;

        let mut args: Vec<String> = vec![
            "-nostdin".to_owned(),
            "-loglevel".to_owned(),
            "error".to_owned(),
        ];
        if cfg!(target_os = "windows") {
            args.extend([
                "-f".to_owned(),
                "dshow".to_owned(),
                "-i".to_owned(),
                chosen.id.clone(),
            ]);
        } else if cfg!(target_os = "macos") {
            args.extend([
                "-f".to_owned(),
                "avfoundation".to_owned(),
                "-framerate".to_owned(),
                "30".to_owned(),
                "-i".to_owned(),
                chosen.id.clone(),
            ]);
        } else {
            args.extend([
                "-f".to_owned(),
                "v4l2".to_owned(),
                "-i".to_owned(),
                chosen.id.clone(),
            ]);
        }
        args.extend([
            "-vf".to_owned(),
            "fps=5,scale='min(960,iw)':-1".to_owned(),
            "-f".to_owned(),
            "image2pipe".to_owned(),
            "-vcodec".to_owned(),
            "mjpeg".to_owned(),
            "-q:v".to_owned(),
            "5".to_owned(),
            "-".to_owned(),
        ]);

        let mut child = engine_env::command(&ffmpeg)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed starting live camera stream: {e}"))?;

        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Failed to read live camera stream.".to_owned())?;
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let stop_bg = std::sync::Arc::clone(&stop);
        let child_arc = std::sync::Arc::new(std::sync::Mutex::new(Some(child)));
        let child_bg = std::sync::Arc::clone(&child_arc);
        let latest_bg = std::sync::Arc::clone(&self.latest);
        let dev_id = chosen.id.clone();
        let dev_name = chosen.name.clone();

        let _ = sink.send(CameraLiveEvent::Ready {
            device: dev_id.clone(),
            device_name: dev_name.clone(),
        });

        let thread = std::thread::Builder::new()
            .name("elucid-camera-live".to_owned())
            .spawn(move || {
                use std::io::Read;
                let mut buf = Vec::with_capacity(65_536);
                let mut chunk = [0u8; 8192];
                let mut prev_frame: Vec<u8> = Vec::new();
                let mut frame_index: u64 = 0;
                let mut end_error: Option<String> = None;

                while !stop_bg.load(Ordering::SeqCst) {
                    match stdout.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if buf.len() > 2 * 1024 * 1024 {
                                buf.clear();
                                continue;
                            }
                            loop {
                                let Some(soi) = buf.windows(2).position(|w| w == [0xFF, 0xD8])
                                else {
                                    buf.clear();
                                    break;
                                };
                                let search_start = soi + 2;
                                let Some(rel_eoi) = buf[search_start..]
                                    .windows(2)
                                    .position(|w| w == [0xFF, 0xD9])
                                else {
                                    if soi > 0 {
                                        buf.drain(..soi);
                                    }
                                    break;
                                };
                                let end = search_start + rel_eoi + 2;
                                let jpeg = buf[soi..end].to_vec();
                                buf.drain(..end);
                                frame_index += 1;
                                // Skip the very first 2 dark auto-exposure warm-up frames.
                                if frame_index <= 2 {
                                    continue;
                                }
                                let change_score = if prev_frame.is_empty() {
                                    1.0
                                } else {
                                    jpeg_change_score(&prev_frame, &jpeg)
                                };
                                prev_frame = jpeg.clone();
                                let encoded =
                                    base64::engine::general_purpose::STANDARD.encode(&jpeg);
                                let data_url = format!("data:image/jpeg;base64,{encoded}");
                                let captured_at_ms = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_millis() as i64)
                                    .unwrap_or(0);
                                if let Ok(mut guard) = latest_bg.lock() {
                                    *guard = Some(CameraCapture {
                                        data_url: data_url.clone(),
                                        device: dev_id.clone(),
                                        device_name: dev_name.clone(),
                                        bytes: jpeg.len(),
                                        captured_at_ms,
                                    });
                                }
                                if sink
                                    .send(CameraLiveEvent::Frame {
                                        data_url,
                                        bytes: jpeg.len(),
                                        captured_at_ms,
                                        change_score,
                                    })
                                    .is_err()
                                {
                                    stop_bg.store(true, Ordering::SeqCst);
                                    break;
                                }
                            }
                        }
                        Err(err) => {
                            if !stop_bg.load(Ordering::SeqCst) {
                                end_error = Some(err.to_string());
                            }
                            break;
                        }
                    }
                }
                if let Ok(mut child_guard) = child_bg.lock()
                    && let Some(mut c) = child_guard.take()
                {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                if let Ok(mut guard) = latest_bg.lock() {
                    *guard = None;
                }
                let _ = sink.send(CameraLiveEvent::Stopped { error: end_error });
            })
            .map_err(|e| format!("Failed spawning camera thread: {e}"))?;

        if let Ok(mut guard) = self.state.lock() {
            *guard = Some(CameraLiveHandle {
                stop,
                child: child_arc,
                thread: Some(thread),
            });
        }
        Ok(())
    }
}

impl crate::engine::Engine {
    pub fn computer_capabilities(&self) -> ComputerCapabilities {
        capabilities()
    }

    pub fn list_cameras(&self) -> Vec<CameraDevice> {
        list_cameras()
    }

    pub fn capture_camera(&self, device: Option<&str>) -> Result<CameraCapture, String> {
        if device.is_none()
            && let Some(live) = self.inner.camera_live.latest()
        {
            return Ok(live);
        }
        capture_camera(device)
    }

    pub fn camera_live_start(
        &self,
        device: Option<&str>,
        sink: tokio::sync::mpsc::UnboundedSender<CameraLiveEvent>,
    ) -> Result<(), String> {
        self.inner.camera_live.start(device, sink)
    }

    pub fn camera_live_stop(&self) {
        self.inner.camera_live.stop();
    }
}

#[derive(Debug, Clone)]
pub(crate) struct WatchSpec {
    pub kind: String,
    pub target: String,
    pub message: String,
    pub timeout_secs: u64,
    pub poll_secs: u64,
}

/// Evaluate whether a watch condition is already satisfied (works on Wayland & macOS).
pub(crate) fn check_watch_condition(spec: &WatchSpec) -> Result<bool, String> {
    let needle = spec.target.trim().to_lowercase();
    match spec.kind.as_str() {
        "window_opened" => Ok(list_windows()?.iter().any(|w| {
            w.class.to_lowercase().contains(&needle) || w.title.to_lowercase().contains(&needle)
        })),
        "window_closed" => Ok(!list_windows()?.iter().any(|w| {
            w.class.to_lowercase().contains(&needle) || w.title.to_lowercase().contains(&needle)
        })),
        "screen_contains" => {
            let (_, hits) = screen_text(Some(&spec.target))?;
            Ok(!hits.is_empty())
        }
        "screen_missing" => {
            let (_, hits) = screen_text(Some(&spec.target))?;
            Ok(hits.is_empty())
        }
        "process_exited" => {
            let pid: u32 = spec
                .target
                .trim()
                .parse()
                .map_err(|_| "process_exited requires a numeric PID.".to_owned())?;
            #[cfg(unix)]
            {
                let alive = Path::new(&format!("/proc/{pid}")).exists();
                Ok(!alive)
            }
            #[cfg(not(unix))]
            {
                let _ = pid;
                Err("process_exited is only supported on Unix systems.".to_owned())
            }
        }
        other => Err(format!(
            "Unknown watch condition '{other}'. Use window_opened, window_closed, screen_contains, screen_missing, or process_exited."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_key_combos_and_aliases() {
        assert_eq!(
            parse_key_combo("ctrl+shift+v").unwrap(),
            (vec!["ctrl".to_owned(), "shift".to_owned()], "v".to_owned())
        );
        assert_eq!(
            parse_key_combo("Return").unwrap(),
            (vec![], "enter".to_owned())
        );
        assert_eq!(
            parse_key_combo("Cmd+L").unwrap(),
            (vec!["super".to_owned()], "l".to_owned())
        );
        assert!(parse_key_combo("").is_err());
        assert!(parse_key_combo("banana+a").is_err());
    }

    #[test]
    fn detects_terminal_window_classes() {
        assert!(is_terminal_class("kitty"));
        assert!(is_terminal_class("org.wezfurlong.wezterm"));
        assert!(is_terminal_class("gnome-terminal-server"));
        assert!(!is_terminal_class("librewolf"));
        assert!(!is_terminal_class("code"));
    }

    #[test]
    fn computes_logical_bounds_across_scaled_monitors() {
        let monitors = vec![
            MonitorRect {
                name: "eDP-1".to_owned(),
                x: 0.0,
                y: 0.0,
                width: 2880.0,
                height: 1800.0,
                scale: 2.0,
            },
            MonitorRect {
                name: "DP-1".to_owned(),
                x: 1440.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
                scale: 1.0,
            },
        ];
        let b = compute_desktop_bounds(&monitors);
        assert_eq!(b.min_x, 0.0);
        assert_eq!(b.width, 3360.0);
        assert_eq!(b.height, 1080.0);
    }

    #[test]
    fn parses_tesseract_tsv_and_filters_query() {
        let tsv = "\
level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext
1\t1\t0\t0\t0\t0\t0\t0\t1440\t900\t-1\t
5\t1\t1\t1\t1\t1\t100\t200\t60\t20\t95.0\tReject
5\t1\t1\t1\t1\t2\t170\t200\t30\t20\t92.0\tall
5\t1\t1\t1\t2\t1\t100\t260\t60\t20\t96.0\tAccept
5\t1\t1\t1\t2\t2\t170\t260\t30\t20\t94.0\tall
";
        let all = parse_tesseract_tsv(tsv, None, 1.0, 1.0);
        assert_eq!(all.len(), 2);
        let hits = parse_tesseract_tsv(tsv, Some("reject"), 1.0, 1.0);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].text, "Reject all");
        assert_eq!(hits[0].x, 130);
        assert_eq!(hits[0].y, 210);
    }

    #[test]
    fn expands_home_and_relative_paths() {
        let base = Path::new("/tmp/proj");
        assert_eq!(
            expand_user_path("a/b.txt", base),
            PathBuf::from("/tmp/proj/a/b.txt")
        );
        assert_eq!(
            expand_user_path("/etc/hosts", base),
            PathBuf::from("/etc/hosts")
        );
    }

    #[test]
    fn privacy_shield_blocks_password_managers() {
        assert!(is_sensitive_window("1Password", "Vault"));
        assert!(is_sensitive_window("org.keepassxc.KeePassXC", "Passwords"));
        assert!(is_sensitive_window("librewolf", "Bitwarden Web Vault"));
        assert!(!is_sensitive_window("kitty", "~/project"));
        assert!(!is_sensitive_window("librewolf", "GitHub"));
    }

    #[test]
    fn excludes_self_window_and_picks_exact_button_match() {
        let rects = vec![(380, 16, 1060, 72)];
        assert!(point_in_any_rect(587, 38, &rects));
        assert!(!point_in_any_rect(735, 612, &rects));
        let items = vec![
            ScreenTextItem {
                text: "Your device. Selecting | Accept enables tracking technologies".to_owned(),
                x: 191,
                y: 728,
                width: 420,
                height: 16,
                conf: 95,
                line_words: 9,
                is_button: false,
            },
            ScreenTextItem {
                text: "| Accept".to_owned(),
                x: 735,
                y: 612,
                width: 80,
                height: 22,
                conf: 72,
                line_words: 2,
                is_button: true,
            },
        ];
        let best = best_text_match(&items, "I Accept").unwrap();
        assert_eq!(best.x, 735);
        assert_eq!(best.y, 612);
    }

    #[test]
    fn elucid_normalized_coords_scroll_diff_and_batch_validation() {
        let bounds = DesktopBounds {
            min_x: 0.0,
            min_y: 0.0,
            width: 1440.0,
            height: 900.0,
        };
        let (x, y) = resolve_screen_xy(
            &json!({"x": 500, "y": 500, "normalized": true}),
            "x",
            "y",
            bounds,
        )
        .unwrap();
        assert!((x - 720.72).abs() < 1.0 && (y - 450.45).abs() < 1.0);
        assert_eq!(
            resolve_scroll_deltas(&json!({"direction": "down", "amount": 5})),
            (-5, 0)
        );
        assert_eq!(
            resolve_scroll_deltas(&json!({"direction": "right", "amount": 3})),
            (0, 3)
        );
        assert_eq!(screen_diff_percent(&[100; 100], &[100; 100]), 0.0);
        assert!((screen_diff_percent(&[100; 100], &[200; 100]) - 100.0).abs() < 0.01);
        assert!(
            validate_input_action(&json!({"action": "hotkey", "combo": "ctrl+shift+t"})).is_ok()
        );
        assert!(validate_input_action(&json!({"action": "hotkey", "combo": "banana+t"})).is_err());
        assert!(validate_input_action(&json!({"action": "batch", "steps": [{"action": "hover", "x": 100, "y": 200}, {"action": "wait", "ms": 200}]})).is_ok());
        assert!(validate_input_action(&json!({"action": "batch", "steps": []})).is_err());
    }
}
