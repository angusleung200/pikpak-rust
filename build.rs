use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

fn catalog(locale: &str) -> BTreeMap<String, String> {
    let path = format!("i18n/{locale}/LC_MESSAGES/pikpak-rust.po");
    println!("cargo::rerun-if-changed={path}");
    let mut messages = BTreeMap::new();
    for entry in rspolib::pofile(Path::new(&path))
        .expect("read translation catalog")
        .entries
    {
        let value = entry.msgstr.expect("missing translation");
        assert!(
            !value.is_empty(),
            "empty message in {path}: {}",
            entry.msgid
        );
        assert!(
            messages.insert(entry.msgid, value).is_none(),
            "duplicate message in {path}"
        );
    }
    messages
}

// Share Slint's catalogs with Rust, including worker threads without a UI context.
// Literal-only rules catch missing messages and let format! check all three templates.
fn compile_messages() {
    let hant = catalog("zh-Hant");
    let hans = catalog("zh-Hans");
    assert!(hant.keys().eq(hans.keys()), "translation catalogs disagree");
    let mut entries = String::from("static MESSAGES: &[[&str; 3]] = &[\n");
    let mut rules = String::from("macro_rules! tr {\n");
    let mut index = 0;
    for (en, traditional) in &hant {
        let simplified = &hans[en];
        if en.contains('{') {
            writeln!(
                rules,
                r#"({en:?}, $($args:tt)+) => {{
                match $crate::i18n::Language::current() {{
                    $crate::i18n::Language::English => format!({en:?}, $($args)+),
                    $crate::i18n::Language::Traditional => format!({traditional:?}, $($args)+),
                    $crate::i18n::Language::Simplified => format!({simplified:?}, $($args)+),
                }}
            }};"#
            )
            .unwrap();
        } else {
            writeln!(entries, "[{en:?}, {traditional:?}, {simplified:?}],").unwrap();
            writeln!(rules, "({en:?}) => {{ $crate::i18n::message({index}) }};").unwrap();
            index += 1;
        }
    }
    let out = std::env::var_os("OUT_DIR").unwrap();
    std::fs::write(
        Path::new(&out).join("messages.rs"),
        entries + "];\n" + &rules + "}\n",
    )
    .unwrap();
}

fn main() {
    compile_messages();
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
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .with_bundled_translations("i18n")
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/workspace.slint", config).expect("compile PikPak Rust UI");
}
