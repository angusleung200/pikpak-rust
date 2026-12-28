fn main() {
    // GStreamer's universal macOS SDK uses @rpath in its install names.
    // Include the same search path for the Finder app and Cargo test executables.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!(
            "cargo::rustc-link-arg=-Wl,-rpath,/Library/Frameworks/GStreamer.framework/Versions/1.0/lib"
        );
    }
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/workspace.slint", config).expect("compile PikPak Rust UI");
}
