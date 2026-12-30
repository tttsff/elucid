Vendored copy of the tinyasr Rust library (source only; the model files are downloaded at runtime).

- Upstream: https://github.com/dkaraush/tinyasr
- Commit: `c2e03f26442ab2e4b9e14c3919a85eede2f86d84`
- Models: https://huggingface.co/TelegramMessenger/TinyASR
- License: Apache-2.0 (see LICENSE)

The vendored source is formatted with rustfmt (project style) so `cargo fmt --all --check` passes; behaviour is unchanged. The crate is excluded from the Cargo workspace so workspace lints do not apply to upstream code.
