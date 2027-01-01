# macOS notes

Elucid runs on macOS 11+ using the system WebKit. Builds are produced by the
CI macOS job (`.app`/`.dmg`, Apple Silicon); signing and notarization need your
Apple Developer credentials.

## Install a release build

```sh
curl -fsSL https://raw.githubusercontent.com/tttsff/elucid/main/scripts/install.sh | sh
```

The installer unpacks the latest release's `.app` archive into `~/Applications`,
clears the quarantine flag for that app only, and installs an `elucid` command
in `~/.local/bin`:

```sh
elucid            # start Elucid
elucid update     # download and install the latest release
elucid --version  # print the installed version
elucid stories list --project /path/to/project
                  # read masked Stories for another agent, when access is on
elucid uninstall  # remove the app and the command
```

Because release builds are not yet notarized, Gatekeeper would otherwise block
them; Control-click → Open also works, and the `.dmg` on the release page can be
dragged to Applications manually. Intel Macs and other architectures build from
source below.

## Build from source

1. Install Xcode command-line tools, Rust 1.100.1 (via `rustup`), Node 24, and
   (for the bundled JVM resources) JDK 21 and Maven.
2. Build the UI, the bundled resources and the app:

   ```sh
   npm ci --prefix ui
   npm --prefix ui run build
   scripts/prepare-jvm-agent.sh
   mvn -B -q -DskipTests -f agents/jvm/pom.xml package
   cargo build --release -p engine --bin engine-daemon
   cargo run --release -p elucid
   # or with the Tauri bundler:
   cd apps/desktop && ../../ui/node_modules/.bin/tauri build --bundles app,dmg
   ```

3. Open a project from the CLI or Finder:

   ```sh
   target/release/elucid ~/Developer/my-project
   /Applications/Elucid.app/Contents/MacOS/elucid ~/Developer/my-project
   open -a Elucid ~/Developer/my-project
   ```

## Local voice (optional)

- **TinyASR speech-to-text** needs no extra engine: it runs in-process and is
  downloaded from the Models & AI dialog.
- **MiniCPM-o 5.5** voice (see, listen, speak) needs `llama-omni-server` built
  with Metal from [llama.cpp-omni](https://github.com/tc-mb/llama.cpp-omni):

  ```sh
  cmake -B build -G Ninja -DCMAKE_BUILD_TYPE=Release -DGGML_METAL=ON \
    -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF
  cmake --build build --target llama-omni-server -j
  ```

  Elucid looks for `llama-omni-server` in `PATH`, `/opt/homebrew/bin`,
  `/usr/local/bin` and common `~/Developer/llama.cpp-omni/build*/bin` folders;
  the path can also be set in Voice setup. The bundled bridge needs `python3`
  (provided by the Xcode command-line tools).

## Permissions

- Screen capture for voice "look at the screen" uses `screencapture`; grant
  **Screen Recording** to Elucid in System Settings → Privacy & Security.
- Microphone access is requested the first time voice mode records, and camera
  access the first time the camera is turned on in voice mode. The app says why
  in `apps/desktop/src-tauri/Info.plist`; without those texts macOS ends the app
  instead of asking. Builds that are signed and notarized for distribution
  outside the App Store also need the
  `com.apple.security.device.audio-input` entitlement once the hardened runtime
  is on.

## Data locations

- App data: `~/Library/Application Support/dev.engine.desktop` (models, voice
  bridge, cache and the SQLite database).
- API keys: macOS Keychain.
