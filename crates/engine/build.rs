fn main() {
    // ONNX Runtime's prebuilt macOS library calls the compiler-rt helper that
    // checks the running macOS version. Rust links with -nodefaultlibs, so that
    // helper is not linked in; a small C file provides the same function.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/macos_compat.c");
        cc::Build::new()
            .file("src/macos_compat.c")
            .compile("elucid_macos_compat");
    }
}
