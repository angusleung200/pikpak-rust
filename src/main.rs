mod cloud;
mod instance;
mod media;
mod operations;
mod thumbnails;
mod torrent;
mod workspace;

use gio::prelude::TlsBackendExt;

slint::include_modules!();

fn main() -> anyhow::Result<()> {
    let profile = cloud::xdg("XDG_CONFIG_HOME", ".config").join("pikpak-media-rust");
    let argument = std::env::args_os().nth(1);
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
