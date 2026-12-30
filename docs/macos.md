# macOS notes

Elucid runs on macOS 11+ using the system WebKit. Builds are produced by the
CI macOS job (`.app`/`.dmg`); signing and notarization need your Apple
Developer credentials.

## Build from source

1. Install Xcode command-line tools, Rust 1.100.1 (via `rustup`) and Node 24.
2. Build the UI and run the app:

   ```sh
   npm ci --prefix ui
   npm --prefix ui run build
   cargo run -p engine-desktop --release
   # or with the Tauri bundler:
   cd apps/desktop && ../../ui/node_modules/.bin/tauri build --bundles app,dmg
   ```

3. Open a project from the CLI or Finder:

   ```sh
   /Applications/Elucid.app/Contents/MacOS/engine-desktop ~/Developer/my-project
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
- Microphone access is requested the first time voice mode records.

## Data locations

- App data: `~/Library/Application Support/dev.engine.desktop` (models, voice
  bridge, cache and the SQLite database).
- API keys: macOS Keychain.
