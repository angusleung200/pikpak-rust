// Packaged builds carry a private plug-in tree. Cargo builds keep using the SDK.
use anyhow::{Context, Result, ensure};
use gio::prelude::TlsBackendExt;
use gstreamer::{self as gst, prelude::*};
use std::path::{Path, PathBuf};

pub struct Bundle {
    cli: PathBuf,
    plugins: PathBuf,
    scanner: PathBuf,
    registry_suffix: &'static str,
    #[cfg(not(target_os = "linux"))]
    gio_modules: PathBuf,
}

impl Bundle {
    fn at(directory: &Path) -> Option<Self> {
        #[cfg(target_os = "macos")]
        let root = directory
            .parent()?
            .join("Frameworks/GStreamer.framework/Versions/1.0");
        #[cfg(not(target_os = "macos"))]
        let root = directory.join("runtime");
        // launch.sh selects the libraries before the loader starts. Match their
        // scanner and plug-ins, while keeping the single shared CLI in runtime/bin.
        let ubuntu26 = cfg!(target_os = "linux")
            && std::env::var_os("PIKPAK_GST_UBUNTU26").as_deref()
                == Some(std::ffi::OsStr::new("1"));
        let media = if ubuntu26 {
            root.join("ubuntu-26.04")
        } else {
            root.clone()
        };
        let manifest = if cfg!(target_os = "macos") {
            "Resources/gstreamer.manifest"
        } else {
            "gstreamer.manifest"
        };
        if !media.join(manifest).is_file() {
            return None;
        }
        Some(Self {
            registry_suffix: if ubuntu26 { "-ubuntu26" } else { "" },
            #[cfg(target_os = "macos")]
            cli: directory.parent()?.join("Helpers/pikpak"),
            #[cfg(not(target_os = "macos"))]
            cli: root.join("bin").join(if cfg!(windows) {
                "pikpak.exe"
            } else {
                "pikpak"
            }),
            plugins: media.join("lib/gstreamer-1.0"),
            scanner: media.join("libexec/gstreamer-1.0").join(if cfg!(windows) {
                "gst-plugin-scanner.exe"
            } else {
                "gst-plugin-scanner"
            }),
            #[cfg(not(target_os = "linux"))]
            gio_modules: root.join("lib/gio/modules"),
        })
    }

    pub fn cli_path() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        Some(Self::at(exe.parent()?)?.cli)
    }

    // Must run at process entry, before any library initialization or workers.
    pub fn configure() -> Result<Option<Self>> {
        let exe = std::env::current_exe()?;
        let directory = exe
            .parent()
            .context("Cannot locate the application directory")?;
        let Some(bundle) = Self::at(directory) else {
            return Ok(None);
        };
        ensure!(
            bundle.plugins.is_dir() && bundle.scanner.is_file(),
            "Incomplete GStreamer runtime. Reinstall the full PikPak Rust package."
        );
        #[cfg(windows)]
        let search = std::env::join_paths(std::iter::once(directory.to_owned()).chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
        ))?;
        // SAFETY: main calls this before any threads, GLib, Slint or GStreamer
        // are started. All temporary environment borrows above have ended.
        unsafe {
            std::env::set_var("GST_PLUGIN_SYSTEM_PATH_1_0", &bundle.plugins);
            std::env::set_var("GST_PLUGIN_PATH_1_0", "");
            std::env::set_var("GST_PLUGIN_SCANNER_1_0", &bundle.scanner);
            #[cfg(windows)]
            std::env::set_var("PATH", search);
            #[cfg(not(target_os = "linux"))]
            std::env::set_var("GIO_MODULE_DIR", &bundle.gio_modules);
            // Never put a writable registry in the installed application.
            if let Some(path) = cache_dir() {
                std::env::set_var(
                    "GST_REGISTRY_1_0",
                    path.join("pikpak-media-rust").join(format!(
                        "gst-{}-{}-{}{}.bin",
                        std::env::consts::OS,
                        std::env::consts::ARCH,
                        env!("CARGO_PKG_VERSION"),
                        bundle.registry_suffix,
                    )),
                );
            }
        }
        Ok(Some(bundle))
    }
}

fn cache_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let key = "LOCALAPPDATA";
    #[cfg(not(windows))]
    let key = "XDG_CACHE_HOME";
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::home_dir().map(|p| {
                p.join(if cfg!(target_os = "macos") {
                    "Library/Caches"
                } else {
                    ".cache"
                })
            })
        })
}

pub fn check(bundle: Option<&Bundle>, require_bundle: bool) -> Result<()> {
    if require_bundle {
        let bundle = bundle.context("Packaged GStreamer runtime not found")?;
        crate::cloud::Cloud::check_bundled_cli(&bundle.cli)?;
    }
    gst::init()?;
    for element in [
        "playbin3",
        "appsrc",
        "appsink",
        "videoconvert",
        "videoscale",
    ] {
        ensure!(
            gst::ElementFactory::find(element).is_some(),
            "Missing GStreamer element {element}"
        );
    }
    let Some(bundle) = bundle else { return Ok(()) };
    let plugins = bundle.plugins.canonicalize()?;
    // Use a cold registry in packaging tests and verify each factory's actual
    // origin. A working build machine must not conceal missing plug-ins.
    for name in [
        "playbin3",
        "appsrc",
        "appsink",
        "videoconvertscale",
        "audioconvert",
        "audioresample",
        "scaletempo",
        "autoaudiosink",
        "souphttpsrc",
        "qtdemux",
        "matroskademux",
        "tsdemux",
        "hlsdemux2",
        "h264parse",
        "h265parse",
        "avdec_h264",
        "avdec_h265",
        "avdec_aac",
        "subparse",
        #[cfg(target_os = "linux")]
        "pulsesink",
        #[cfg(target_os = "macos")]
        "osxaudiosink",
        #[cfg(windows)]
        "wasapi2sink",
    ] {
        let factory = gst::ElementFactory::find(name)
            .with_context(|| format!("Missing bundled element {name}"))?;
        let file = factory
            .plugin()
            .and_then(|p| p.filename())
            .with_context(|| format!("No plug-in file for {name}"))?;
        ensure!(
            file.canonicalize()?.starts_with(&plugins),
            "External plug-in for {name}"
        );
        factory
            .load()
            .with_context(|| format!("Cannot load {name}"))?;
    }
    ensure!(
        gio::TlsBackend::default().supports_tls(),
        "No TLS provider for HTTPS playback"
    );
    Ok(())
}
