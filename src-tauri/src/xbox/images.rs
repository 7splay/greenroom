//! Image URL clean-up. Xbox services return `http://` art URLs, which webviews block as mixed
//! content; the same CDNs serve https.

use url::Url;

/// https version of an Xbox/Microsoft image URL; `width` requests a resized store image.
pub fn secure_image_url(raw: Option<&str>, width: Option<u32>) -> Option<String> {
    let mut text = raw?.trim().to_string();
    if text.is_empty() {
        return None;
    }
    if text.starts_with("//") {
        text = format!("https:{text}");
    }
    if text.len() >= 7 && text[..7].eq_ignore_ascii_case("http://") {
        text = format!("https://{}", &text[7..]);
    }
    let mut url = Url::parse(&text).ok().filter(|u| u.scheme() == "https")?;
    if url.host_str() == Some("images-eds.xboxlive.com") {
        url.set_host(Some("images-eds-ssl.xboxlive.com")).ok()?;
    }
    if let Some(width) = width {
        if url
            .host_str()
            .is_some_and(|h| h.ends_with("store-images.s-microsoft.com"))
        {
            let kept: Vec<(String, String)> = url
                .query_pairs()
                .filter(|(k, _)| !k.eq_ignore_ascii_case("w") && !k.eq_ignore_ascii_case("h"))
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();
            url.query_pairs_mut()
                .clear()
                .extend_pairs(kept)
                .append_pair("w", &width.to_string());
        }
    }
    Some(url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_images_are_upgraded_and_sized() {
        assert_eq!(
            secure_image_url(
                Some("http://store-images.s-microsoft.com/image/apps.1.2.3?w=50&h=60&x=1"),
                Some(360)
            )
            .as_deref(),
            Some("https://store-images.s-microsoft.com/image/apps.1.2.3?x=1&w=360")
        );
        assert_eq!(
            secure_image_url(Some("http://store-images.s-microsoft.com/image/a"), None).as_deref(),
            Some("https://store-images.s-microsoft.com/image/a")
        );
    }

    #[test]
    fn other_hosts_and_rejections() {
        assert_eq!(
            secure_image_url(Some("//images-eds.xboxlive.com/image?url=abc"), Some(100)).as_deref(),
            Some("https://images-eds-ssl.xboxlive.com/image?url=abc")
        );
        assert_eq!(secure_image_url(Some("file:///etc/passwd"), None), None);
        assert_eq!(secure_image_url(Some("  "), None), None);
        assert_eq!(secure_image_url(None, None), None);
    }
}
