//! Small pictures of saved captures. They are needed once Xbox has deleted the originals.

use crate::xbox::storage::Store;
use crate::xbox::{log, Error, Result};
use image::codecs::jpeg::{JpegEncoder, PixelDensity};
use image::DynamicImage;
use std::collections::HashSet;
use std::io::Cursor;

/// Fills a card, even on a screen with small pixels.
const CARD_WIDTH: u32 = 640;
/// What a user sees under the pointer while dragging.
const DRAG_WIDTH: u32 = 160;
/// Macs with small pixels show two of them for each point. Elsewhere, a picture would get larger.
const DRAG_SCALE: u32 = if cfg!(target_os = "macos") { 2 } else { 1 };

/// The pictures of all accounts, one file for each capture.
pub struct Album(Store);

impl Album {
    pub fn new(store: &Store) -> Self {
        Self(store.folder("pictures"))
    }

    /// Only ids that are safe to use as a file name have pictures. Xbox's own always are.
    fn name(id: &str) -> Option<String> {
        let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | ':');
        // Windows doesn't allow colons.
        (!id.is_empty() && id.len() <= 100 && id.chars().all(safe))
            .then(|| format!("{}.jpg", id.replace(':', "-")))
    }

    /// Those of these captures that have a picture.
    pub fn having<'a>(&self, ids: impl Iterator<Item = &'a String>) -> HashSet<String> {
        let entries = std::fs::read_dir(self.0.dir()).into_iter().flatten().flatten();
        let names: HashSet<_> = entries
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        ids.filter(|id| Self::name(id).is_some_and(|name| names.contains(&name)))
            .cloned()
            .collect()
    }

    pub fn load(&self, id: &str) -> Option<Vec<u8>> {
        std::fs::read(self.0.path(&Self::name(id)?)).ok()
    }

    /// Returns whether it worked. Everything goes on without a picture.
    pub fn save(&self, id: &str, picture: &[u8]) -> bool {
        let saved = Self::name(id).is_some_and(|name| self.0.write(&name, picture).is_ok());
        if !saved {
            log::write("capture: could not save its picture");
        }
        saved
    }
}

/// Reads a picture from Xbox or from a file, unless it is absurdly large.
pub fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|_| {
        log::write("capture: picture decode failed");
        Error::msg("Couldn't read this picture.")
    })
}

/// The picture for a card.
pub fn for_card(bytes: &[u8]) -> Result<Vec<u8>> {
    encode(&fit(decode(bytes)?, CARD_WIDTH), 1)
}

/// The picture for a drag, made from the one for a card.
pub fn for_drag(card: &[u8]) -> Result<Vec<u8>> {
    encode(&fit(decode(card)?, DRAG_WIDTH * DRAG_SCALE), DRAG_SCALE)
}

fn fit(picture: DynamicImage, width: u32) -> DynamicImage {
    if picture.width() > width {
        picture.thumbnail(width, u32::MAX)
    } else {
        picture
    }
}

fn encode(picture: &DynamicImage, scale: u32) -> Result<Vec<u8>> {
    let mut jpeg = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, 85);
    // macOS sizes a dragged picture by this.
    encoder.set_pixel_density(PixelDensity::dpi(72 * scale as u16));
    encoder
        .encode_image(&picture.to_rgb8())
        .map_err(|_| Error::msg("Couldn't make a picture."))?;
    Ok(jpeg)
}

#[cfg(test)]
pub(crate) fn sample(width: u32, height: u32) -> Vec<u8> {
    let picture = image::RgbaImage::from_pixel(width, height, image::Rgba([16, 124, 16, 255]));
    let mut png = Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
    png.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(jpeg: &[u8]) -> (u32, u32) {
        assert_eq!(image::guess_format(jpeg).unwrap(), image::ImageFormat::Jpeg);
        let picture = decode(jpeg).unwrap();
        (picture.width(), picture.height())
    }

    #[test]
    fn pictures_are_small_and_keep_their_shape() {
        let card = for_card(&sample(1920, 1080)).unwrap();
        assert_eq!(size(&card), (640, 360));
        assert_eq!(size(&for_card(&sample(300, 169)).unwrap()), (300, 169));
        let drag = for_drag(&card).unwrap();
        assert_eq!(size(&drag), (160 * DRAG_SCALE, 90 * DRAG_SCALE));
        // JFIF header: the unit is inches, followed by both densities.
        let dpi = 72 * DRAG_SCALE as u8;
        assert_eq!(&drag[6..11], b"JFIF\0");
        assert_eq!(&drag[13..18], [1, 0, dpi, 0, dpi]);
        assert!(for_card(b"no picture").is_err());
    }

    #[test]
    fn an_album_knows_its_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let album = Album::new(&Store::new(dir.path()));
        let ids = ["gameclips:0a-1b", "screenshots:0a-1b", "../tokens", ""].map(String::from);
        assert!(album.having(ids.iter()).is_empty());
        assert!(album.save(&ids[0], b"clip"));
        assert_eq!(album.having(ids.iter()), HashSet::from([ids[0].clone()]));
        assert_eq!(album.load(&ids[0]).unwrap(), b"clip");
        assert!(album.load(&ids[1]).is_none());
        // Nothing gets out of the album's folder.
        assert!(!album.save(&ids[2], b"") && !album.save(&ids[3], b""));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
