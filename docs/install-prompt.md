# Install Elucid with your AI agent

Copy the prompt below to any coding agent with shell access (Claude Code, Codex, Cursor,
Gemini CLI, opencode, or a chat agent that can run commands) and it will install Elucid on
your machine.

```text
Install Elucid on this computer from its official GitHub repository
(tttsff/elucid).

1. Check my platform: run `uname -s` and `uname -m`.
2. If I am on Linux x86_64 or macOS Apple Silicon, run the official installer:

   curl -fsSL https://raw.githubusercontent.com/tttsff/elucid/main/scripts/install.sh | sh

   The script downloads the latest release from GitHub, verifies its SHA-256
   checksum against the release's SHA256SUMS file, and installs the app:
   on Linux an AppImage payload under ~/.local/share/elucid with a launcher at
   ~/.local/bin/elucid; on macOS Elucid.app in ~/Applications plus the same
   launcher. On macOS it also clears the quarantine flag for that app only,
   because the build is not signed or notarized yet.
3. Make sure ~/.local/bin is on my PATH (add it to my shell profile if it is
   missing), then verify the install with `elucid --version`.
4. Tell me how to start it: `elucid` starts the app, `elucid /absolute/path/to/project`
   opens a project directly, `elucid update` installs the latest release, and
   `elucid uninstall` removes it.
5. If my platform has no prebuilt package (for example Intel Mac, Linux arm64 or
   another OS), build from source instead: follow the "Build from source" section
   of https://github.com/tttsff/elucid#build-from-source. It needs Rust 1.100.1,
   Node.js 24+, JDK 21 and Maven, and the Tauri 2 prerequisites for my system.
6. Do not skip the SHA-256 verification, do not use sudo except for system
   packages, and only download Elucid from https://github.com/tttsff/elucid.

When it is installed, tell me that local voice setup (TinyASR and MiniCPM-o 5.5)
lives in the Models & AI dialog, and that TinyASR speech-to-text works out of
the box.
```
