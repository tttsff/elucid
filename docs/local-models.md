# Local uncensored models

Elucid can download and run current uncensored GGUF models entirely on your
computer. Open **Models & AI → On-device models → Local uncensored models**, pick
a model and quant, and use **Download & use recommended** (or **Use locally**
after downloading). Elucid starts a managed `llama-server` on loopback and
creates an OpenAI-compatible AI provider named **Local <model>**, ready for the
Agent panel, Voice Code and the phone messaging gateway. No cloud key or network
connection is needed after the model is downloaded.

## Catalog

Every entry is pinned to a Hugging Face revision and exact file sizes + SHA-256
hashes (`crates/engine/src/local_models.rs`):

| Model | Params | Quants offered | Vision | License |
| --- | --- | --- | --- | --- |
| Qwen4 35B-A3B Uncensored | 35B · 3B active | Q8_0, Q4_K_M, IQ3_S | F16 mmproj (0.90 GB) | Apache-2.0 |
| Qwen3.8 27B Uncensored | 27B | Q8_0, Q5_K_M, Q4_K_M, IQ4_XS | F16 mmproj (0.93 GB) | Apache-2.0 |
| Muse-Glimmer 1.5 30B Uncensored | 30B | Q8_0, Q5_K_M, Q4_K_M, Q3_K_M | F16 mmproj (3.85 GB) | Apache-2.0 |
| Gemma 4 26B A4B Uncensored | 26B · 4B active | Q8_0, Q5_K_M, Q4_K_M, Q3_K_M | BF16 mmproj (1.19 GB) | Gemma 4 license |
| Gemma 4 12B Uncensored | 12B | Q8_0, Q6_K, Q4_K_M | BF16 mmproj (0.18 GB) | Gemma 4 license |
| Inkling 2 Mini Uncensored | Mini | Q8_0, AD Q4_K, AD IQ2_M | F16 mmproj (0.64 GB) | Apache-2.0 |
| DeepSeek-V4-Pro Qwen3.5 9B Uncensored | 9B | Q8_0, Q6_K, Q4_K_M, Q3_K_M | Q8_0 mmproj (0.62 GB) | Apache-2.0 |
| DeepSeek-V4-Pro Qwen3.5 4B Uncensored | 4B | Q8_0, Q4_K_M, Q3_K_M | Q8_0 mmproj (0.37 GB) | Apache-2.0 |
| NVIDIA Dory 2.0 4B Uncensored | 4B | Q4_K_M, Q5_K_M, Q6_K, Q8_0 | text only | OpenMDW-1.1 |

Nine families and 32 quants. Sizes range from about 2.7 GB (DeepSeek 4B Q3_K_M
including its projector, or Dory 2.0 Q4_K_M) to about 60 GB (Qwen4 35B Q8_0).
The catalog shows the source repository, license, context size (32K safe
default), vision projector size, quant notes and whether a quant fits this
computer. NVIDIA Dory 2.0 4B needs a recent `llama.cpp` build with Dory 2.0
support; if the installed `llama-server` is older, its startup error and log
tail are shown and another model can be selected.

## Hardware recommendation

The card reads CPU, RAM, GPU/VRAM (including unified memory on AMD APUs and
Apple Silicon) and free disk space with the same hardware probe as the local
voice model. A quant fits when its weight bytes plus the shared vision projector (when
present) plus 2 GiB memory headroom fit the usable memory (dedicated VRAM, unified GPU memory or RAM) and its bytes plus
2 GiB disk headroom fit free disk. Elucid recommends the first (newest/flagship)
model that has a fitting quant and the highest-quality quant of that model that
fits. On small machines it falls through to the 4B models; if nothing fits it
names the smallest entry and explains why.

## Download and verification

Models are saved to
`<Elucid data dir>/models/local-uncensored/<model-id>/<quant-id>/`. Downloads
write a `.part` file, check HTTP size and stream SHA-256 while writing, rename
to the final filename only after the hash matches, and write a `.verified`
marker containing the pinned `repo@revision`. Progress is shown live. Only one
download runs at a time. The status request is fast (size + marker check); the
full SHA-256 is verified again when a model is started after an Elucid restart.

## Running locally

`llama-server` comes from [llama.cpp](https://github.com/ggml-org/llama.cpp).
Elucid looks for it in this order:

1. The **llama-server binary** path saved in the Local uncensored models card.
2. `ELUCID_LLAMA_SERVER` or `LLAMA_SERVER` environment variables.
3. `llama-server` (or `llama-server.exe`) on `PATH`.
4. Common install folders (`/usr/bin`, `/usr/local/bin`, Homebrew, and
   `~/Developer/llama.cpp/build/bin`, `~/llama.cpp/build/bin`, `~/.local/bin`,
   `~/models/llama.cpp/build/bin`).

Elucid starts it on `127.0.0.1` with the first free port in `19096–19127`, 32K
context and full GPU layer offload (`--n-gpu-layers 999`; llama.cpp falls back
to CPU when no GPU backend is available). Models with a vision projector also
receive `--mmproj <path>`; the OpenAI-compatible provider then accepts
`image_url` data URLs, so screenshots and photos work in the Agent panel, Voice
Code and from chat apps. stdout/stderr go to
`<Elucid data dir>/models/local-uncensored/llama-server.log`. A monitor thread
polls `/health` and marks the server ready; if the process exits or times out
after 300 seconds the error and log tail are shown.

Using a model creates or updates the AI provider **Local <model name>**
(`OpenAI-compatible`, `http://127.0.0.1:<port>/v1`, model id = catalog id,
600 s timeout, 32K context) and makes it the default. **Stop local model** stops
the process and clears the active model, while the downloaded files stay for
next time. When Elucid starts again, an active downloaded model is restarted
automatically and the existing provider is repointed without changing whether
it is default.

## Live test

The ignored integration test downloads the real DeepSeek-V4-Pro-Qwen3.5 4B
Q3_K_M model plus its 0.37 GB Q8_0 vision projector, verifies both hashes,
starts `llama-server`, checks the generated local provider, asks the model
directly for `OK`, sends a generated red PNG through OpenAI-style
`image_url` input and expects `red`, then runs a complete Elucid agent Ask
turn with that image attached and expects a red answer:

```bash
cargo test -p engine --test local_models_live -- --ignored --nocapture
```
