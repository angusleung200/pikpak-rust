#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod cloud;
#[cfg_attr(windows, path = "instance_windows.rs")]
mod instance;
mod media;
mod operations;
mod platform;
mod runtime;
mod thumbnails;
mod torrent;
mod workspace;

use gio::prelude::TlsBackendExt;

slint::include_modules!();

fn main() -> anyhow::Result<()> {
    let bundle = runtime::Bundle::configure()?;
    let argument = std::env::args_os().nth(1);
    match argument.as_deref().and_then(|s| s.to_str()) {
        Some("--check-runtime") => return runtime::check(bundle.as_ref(), false),
        Some("--check-bundle") => return runtime::check(bundle.as_ref(), true),
        Some("--check-update-bundle") => {
            anyhow::ensure!(
                std::env::args_os().nth(2).as_deref()
                    == Some(std::ffi::OsStr::new(env!("CARGO_PKG_VERSION"))),
                "Unexpected update version"
            );
            return runtime::check(bundle.as_ref(), true);
        }
        _ => {}
    }
    let profile = cloud::xdg("XDG_CONFIG_HOME", ".config").join("pikpak-media-rust");
    let launch = argument
        .as_ref()
        .map(|value| value.to_str().unwrap_or_default());
    let Some(instance) = instance::Instance::claim(&profile, launch)? else {
        return Ok(());
    };
    if let Some(anchors) = std::env::var_os("SSL_CERT_FILE") {
        let database = gio::TlsFileDatabase::new(std::path::PathBuf::from(anchors))?;
        gio::TlsBackend::default().set_default_database(Some(&database));
    }
    gstreamer::init()?;
    workspace::run(profile, instance, launch)
}
