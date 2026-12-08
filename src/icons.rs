//! Bounded image intake and reproducible, single-colour default artwork.

use std::{io::Cursor, net::IpAddr, time::Duration};

use anyhow::{Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageFormat, ImageReader, Limits};
use sha2::{Digest, Sha256};

pub const MAX_ICON_BYTES: usize = 2 << 20;
const PALETTE: [&str; 8] = [
    "#2563eb", "#7c3aed", "#0f766e", "#be123c", "#b45309", "#0369a1", "#4d7c0f", "#a21caf",
];
const GLYPHS: [&str; 8] = [
    "M8 7h6c4 0 7 2 10 4 3-2 6-4 10-4h6v29h-6c-4 0-7 2-10 4-3-2-6-4-10-4H8z M24 11v29",
    "M9 15h30v24H9z M16 15V9h16v6 M9 24h30 M20 24v5h8v-5",
    "M14 10h20v28H14z M9 16H6v28h22v-6 M20 18h8 M20 24h8 M20 30h5",
    "M24 5 40 14v20l-16 9-16-9V14z M8 14l16 9 16-9 M24 23v20",
    "M15 12 4 24l11 12 M33 12l11 12-11 12 M28 7l-8 34",
    "M10 9h28v23H23l-9 8v-8h-4z M17 17h14 M17 24h9",
    "M24 5 40 12v11c0 10-8 17-16 20-8-3-16-10-16-20V12z M16 24l5 5 12-12",
    "M24 6v8 M24 34v8 M6 24h8 M34 24h8 M11 11l6 6 M31 31l6 6 M11 37l6-6 M31 17l6-6 M24 17a7 7 0 1 0 0 14 7 7 0 0 0 0-14",
];

pub fn default_icon(seed: &str) -> String {
    let digest = Sha256::digest(seed.as_bytes());
    let colour = PALETTE[digest[0] as usize % PALETTE.len()];
    let path = GLYPHS[digest[1] as usize % GLYPHS.len()];
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><path d="{path}" fill="none" stroke="{colour}" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    );
    format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg))
}

/// Decode only supported raster formats and strip metadata by re-encoding PNG.
pub fn normalise(bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.is_empty() || bytes.len() > MAX_ICON_BYTES {
        bail!("icon must be between 1 byte and 2 MiB");
    }
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        bail!("icon must be PNG, JPEG or WebP");
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 << 20);
    reader.limits(limits);
    let image = reader.decode()?.thumbnail(256, 256);
    let mut output = Cursor::new(Vec::new());
    image.write_to(&mut output, ImageFormat::Png)?;
    Ok(output.into_inner())
}

/// Pin all resolved addresses after validation; no redirects, proxies or credentials.
pub async fn download(url: &str) -> Result<Vec<u8>> {
    if url.len() > 4096 {
        bail!("icon URL is too long");
    }
    let url = reqwest::Url::parse(url)?;
    if url.scheme() != "https"
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        bail!("icon URL must use HTTPS on port 443 without credentials or a fragment");
    }
    let host = url
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("missing icon host"))?;
    let addresses =
        tokio::time::timeout(Duration::from_secs(3), tokio::net::lookup_host((host, 443)))
            .await??
            .collect::<Vec<_>>();
    if addresses.is_empty()
        || addresses
            .iter()
            .any(|address| !public_address(address.ip()))
    {
        bail!("icon host must resolve only to public internet addresses");
    }
    let client = reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, &addresses)
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(8))
        .build()?;
    let response = client.get(url).send().await?.error_for_status()?;
    normalise_response(response).await
}
/// Validate the bounded HTTP response after DNS pinning and HTTPS checks.
pub async fn normalise_response(mut response: reqwest::Response) -> Result<Vec<u8>> {
    response.error_for_status_ref()?;
    if response.status().is_redirection()
        || response
            .content_length()
            .is_some_and(|size| size > MAX_ICON_BYTES as u64)
    {
        bail!("icon redirects and oversized responses are not accepted");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > MAX_ICON_BYTES {
            bail!("icon response is too large");
        }
        bytes.extend_from_slice(&chunk);
    }
    tokio::task::spawn_blocking(move || normalise(&bytes)).await?
}

fn public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && !ip.is_multicast()
                && a != 0
                && a < 224
                && !(a == 100 && (64..=127).contains(&b))
                && !(a == 192 && b == 0 && (c == 0 || c == 2))
                && !(a == 192 && b == 88 && c == 99)
                && !(a == 198 && (18..=19).contains(&b))
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            // Accept global unicast only, excluding special-purpose and documentation ranges.
            segments[0] & 0xe000 == 0x2000
                && !(segments[0] == 0x2001 && segments[1] < 0x200)
                && !(segments[0] == 0x2001 && segments[1] == 0xdb8)
                && segments[0] != 0x2002
                && !(segments[0] == 0x3fff && segments[1] < 0x1000)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_reproducible_single_colour_and_varied() {
        let icons = (0..100)
            .map(|n| default_icon(&n.to_string()))
            .collect::<std::collections::BTreeSet<_>>();
        assert!(icons.len() > 30);
        assert_eq!(default_icon("example"), default_icon("example"));
        for icon in icons {
            let svg = String::from_utf8(STANDARD.decode(icon.split_once(',').unwrap().1).unwrap())
                .unwrap();
            assert_eq!(svg.matches("stroke=\"").count(), 1);
            assert!(!svg.contains("<script"));
        }
    }

    #[test]
    fn unsafe_addresses_and_payloads_are_rejected() {
        for address in [
            "127.0.0.1",
            "169.254.169.254",
            "10.0.0.1",
            "192.168.1.1",
            "100.100.1.1",
            "198.18.0.1",
            "224.0.0.1",
            "0.0.0.0",
            "240.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "fc00::1",
            "fe80::1",
            "2001:db8::1",
            "2002::1",
        ] {
            assert!(!public_address(address.parse().unwrap()), "{address}");
        }
        for address in ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111"] {
            assert!(public_address(address.parse().unwrap()));
        }
        for bytes in [
            vec![],
            b"<svg/>".to_vec(),
            vec![0; MAX_ICON_BYTES + 1],
            b"not an image".to_vec(),
        ] {
            assert!(normalise(&bytes).is_err());
        }
        let image = image::DynamicImage::new_rgba8(512, 512);
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Png).unwrap();
        let output = normalise(bytes.get_ref()).unwrap();
        let decoded = image::load_from_memory(&output).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (256, 256));
    }

    #[tokio::test]
    async fn unsafe_urls_are_rejected_without_a_fetch() {
        for url in [
            "http://example.com/a",
            "https://example.com:8443/a",
            "https://example.com/a#fragment",
            "https://127.0.0.1/a",
            "https://169.254.169.254/latest/meta-data/",
        ] {
            assert!(download(url).await.is_err());
        }
        let mut userinfo = reqwest::Url::parse("https://example.com/a").unwrap();
        userinfo.set_username("example").unwrap();
        userinfo.set_password(Some("example")).unwrap();
        assert!(download(userinfo.as_str()).await.is_err());
    }
}
