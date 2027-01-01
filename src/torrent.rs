use anyhow::{Context, Result, ensure};
use bendy::decoding::Decoder;
use gio::glib::{Checksum, ChecksumType};
use reqwest::Url;
use std::{fs::File, io::Read, path::Path};

const LIMIT: u64 = 16 * 1024 * 1024;

pub fn read(path: &Path) -> Result<String> {
    ensure!(
        path.is_file()
            && path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("torrent")),
        tr!("Choose a .torrent file.")
    );
    let mut bytes = Vec::new();
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        tr!("Torrent metadata exceeds 16 MiB.")
    );
    magnet(&bytes).context(tr!("Cannot read this torrent. Check the file format."))
}

fn magnet(bytes: &[u8]) -> Result<String> {
    let mut decoder = Decoder::new(bytes).with_max_depth(64);
    let mut info = None;
    let mut trackers = Vec::new();
    {
        let mut root = decoder
            .next_object()?
            .context("Empty torrent")?
            .try_into_dictionary()?;
        while let Some((key, value)) = root.next_pair()? {
            match key {
                b"info" => info = Some(value.try_into_dictionary()?.into_raw()?),
                b"announce" => trackers.push(value.try_into_bytes()?),
                b"announce-list" => {
                    let mut list = value.try_into_list()?;
                    while let Some(tier) = list.next_object()? {
                        let mut tier = tier.try_into_list()?;
                        while let Some(item) = tier.next_object()? {
                            if trackers.len() < 32 {
                                trackers.push(item.try_into_bytes()?);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    ensure!(
        decoder.next_object()?.is_none(),
        "Unexpected data after torrent"
    );
    let info = info.context("Missing info")?;
    let mut inner = Decoder::new(info).with_max_depth(64);
    let mut fields = inner
        .next_object()?
        .context("Missing info")?
        .try_into_dictionary()?;
    let (mut v1, mut v2, mut tree, mut name, mut length) = (false, false, false, None, false);
    while let Some((key, value)) = fields.next_pair()? {
        match key {
            b"name" | b"name.utf-8" => {
                name = Some(String::from_utf8_lossy(value.try_into_bytes()?))
            }
            b"pieces" => {
                let hashes = value.try_into_bytes()?;
                v1 = !hashes.is_empty() && hashes.len().is_multiple_of(20);
            }
            b"meta version" => v2 = value.try_into_integer()? == "2",
            b"file tree" => {
                value.try_into_dictionary()?.consume_all()?;
                tree = true;
            }
            b"piece length" => length = value.try_into_integer()?.parse::<u64>()? > 0,
            _ => {}
        }
    }
    ensure!(length && (v1 || (v2 && tree)), "Missing torrent metadata");
    let mut link = Url::parse("magnet:?")?;
    // The identifier is over the original encoded info dictionary, not a re-serialization.
    for (include, kind, prefix) in [
        (v1, ChecksumType::Sha1, "urn:btih:"),
        (v2 && tree, ChecksumType::Sha256, "urn:btmh:1220"),
    ] {
        if include {
            let mut digest = Checksum::new(kind).context("Checksum unavailable")?;
            digest.update(info);
            let key = digest.string().context("Missing digest")?;
            link.query_pairs_mut()
                .append_pair("xt", &format!("{prefix}{key}"));
        }
    }
    link.query_pairs_mut()
        .append_pair("dn", &name.context("Missing name")?);
    let mut seen = std::collections::HashSet::new();
    for tracker in trackers {
        if let Ok(value) = std::str::from_utf8(tracker)
            && let Ok(url) = Url::parse(value)
            && matches!(url.scheme(), "https" | "http" | "udp")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && seen.insert(value)
        {
            link.query_pairs_mut().append_pair("tr", value);
        }
    }
    let link = link
        .to_string()
        .replace("urn%3Abtih%3A", "urn:btih:")
        .replace("urn%3Abtmh%3A", "urn:btmh:");
    crate::operations::incoming_magnet(&link)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_v1_metadata_and_rejects_damage() {
        let bytes =
            b"d4:infod6:lengthi5e4:name5:a.mp412:piece lengthi16e6:pieces20:01234567890123456789ee";
        let url = magnet(bytes).unwrap();
        assert!(url.starts_with("magnet:?xt=urn:btih:") && url.ends_with("&dn=a.mp4"));
        assert_eq!(url.split('&').next().unwrap().len(), 60);
        assert!(magnet(&bytes[..bytes.len() - 1]).is_err());
        assert!(magnet(b"d4:infodee").is_err());
    }
    #[test]
    fn reads_v2_metadata() {
        let link =
            magnet(b"d4:infod9:file treede12:meta versioni2e4:name5:a.mp412:piece lengthi16384eee")
                .unwrap();
        assert!(link.starts_with("magnet:?xt=urn:btmh:1220"));
    }
}
