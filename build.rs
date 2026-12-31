fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo::rerun-if-changed=assets/pikpak.ico");
        winresource::WindowsResource::new()
            .set("ProductName", "PikPak Rust")
            .set("FileDescription", "PikPak Rust")
            .set_icon("assets/pikpak.ico")
            .compile()
            .expect("embed PikPak Rust application icon");
    }

    // GStreamer's universal macOS SDK uses @rpath in its install names.
    // Include the same search path for the Finder app and Cargo test executables.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let lib = "/Library/Frameworks/GStreamer.framework/Versions/1.0/lib";
        println!("cargo::rustc-link-arg=-Wl,-headerpad_max_install_names,-rpath,{lib}");
        // souphttpsrc uses dlopen with a bare library name. Load it through
        // the same relocatable rpath as GStreamer before playback starts.
        if std::path::Path::new(lib)
            .join("libsoup-3.0.0.dylib")
            .is_file()
        {
            println!("cargo::rustc-link-arg=-Wl,-needed_library,{lib}/libsoup-3.0.0.dylib");
        }
    }
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/workspace.slint", config).expect("compile PikPak Rust UI");
}
