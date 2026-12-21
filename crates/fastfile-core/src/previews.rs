//! Thumbnails of the photos in an offer, so the receiver sees what it is asked to accept.
//!
//! Made by the sender while the receiver is looking at the offer. They are a courtesy: a file
//! that cannot be decoded in time simply has no preview.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbImage};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::constants::{MAX_PREVIEW_BYTES, MAX_PREVIEWS};
use crate::files::FileSource;
use crate::messages::Preview;

/// Longest edge of a thumbnail, in pixels (sharp at 2x in a ~120 px tile).
const EDGE: u32 = 256;
/// Photos larger than this are not read for a preview.
const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
/// All previews together may take this long; the rest are left out.
const DEADLINE: Duration = Duration::from_secs(3);
/// Photos decoded at once: decoding is CPU- and memory-heavy, and phones are small.
const MAX_PARALLEL: usize = 3;
/// JPEG qualities tried in turn until the thumbnail fits [`MAX_PREVIEW_BYTES`].
const QUALITIES: [u8; 3] = [75, 60, 40];

/// Whether a file name looks like a photo we can decode.
pub(crate) fn is_photo(name: &str) -> bool {
    let Some((_, extension)) = name.rsplit_once('.') else { return false };
    ["jpg", "jpeg", "png", "webp", "gif"].iter().any(|known| extension.eq_ignore_ascii_case(known))
}

/// Thumbnails of the first [`MAX_PREVIEWS`] photos among `files`, in file order. Those not
/// ready by the deadline are left out.
pub(crate) async fn make(files: Vec<FileSource>) -> Vec<Preview> {
    let permits = Arc::new(Semaphore::new(MAX_PARALLEL));
    let mut jobs = JoinSet::new();
    let photos = files.into_iter().enumerate().filter(|(_, file)| is_photo(&file.name)).take(MAX_PREVIEWS);
    for (index, file) in photos {
        let permits = Arc::clone(&permits);
        jobs.spawn(async move {
            let _permit = permits.acquire_owned().await.ok()?;
            // Reading uses explicit offsets, so a job still running after the deadline cannot
            // disturb the transfer that reads the same file.
            let jpeg = tokio::task::spawn_blocking(move || thumbnail(&file.read_whole(MAX_SOURCE_BYTES).ok()?))
                .await
                .ok()??;
            Some(Preview::new(index as u32, &jpeg))
        });
    }
    let mut previews = Vec::new();
    let _ = tokio::time::timeout(DEADLINE, async {
        while let Some(done) = jobs.join_next().await {
            previews.extend(done.ok().flatten());
        }
    })
    .await;
    previews.sort_by_key(|preview| preview.file_index);
    previews
}

/// A JPEG of at most [`EDGE`] pixels on the longest side, upright, or `None` if the image
/// cannot be decoded or will not shrink enough.
pub(crate) fn thumbnail(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.into_decoder().ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(512 * 1024 * 1024);
    decoder.set_limits(limits).ok()?;
    // Phones store photos sideways and say how to turn them in EXIF.
    let orientation = decoder.orientation().ok()?;
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    let small = flatten(&image.thumbnail(EDGE, EDGE));
    QUALITIES.iter().find_map(|&quality| {
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, quality).encode_image(&small).ok()?;
        (jpeg.len() <= MAX_PREVIEW_BYTES).then_some(jpeg)
    })
}

/// JPEG has no transparency: transparent areas become white (as most viewers show them).
fn flatten(image: &DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let rgba = image.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let over_white = |channel: u8| ((u16::from(channel) * u16::from(a) + 255 * u16::from(255 - a)) / 255) as u8;
        image::Rgb([over_white(r), over_white(g), over_white(b)])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(image: &DynamicImage, format: image::ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn recognises_photo_names() {
        assert!(is_photo("IMG_0001.JPG"));
        assert!(is_photo("Holiday/beach.webp"));
        assert!(!is_photo("notes.txt"));
        assert!(!is_photo("jpg"));
    }

    #[test]
    fn makes_small_upright_jpegs() {
        let photo = DynamicImage::ImageRgb8(RgbImage::from_fn(1200, 800, |x, y| image::Rgb([x as u8, y as u8, 90])));
        let jpeg = thumbnail(&encoded(&photo, image::ImageFormat::Png)).unwrap();
        assert!(jpeg.starts_with(&[0xff, 0xd8, 0xff]) && jpeg.len() <= MAX_PREVIEW_BYTES);
        let decoded = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (256, 171));
    }

    #[test]
    fn transparent_pixels_become_white() {
        let clear = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(10, 10, image::Rgba([0, 0, 0, 0])));
        assert_eq!(flatten(&clear).get_pixel(0, 0).0, [255, 255, 255]);
    }

    #[test]
    fn garbage_has_no_preview() {
        assert_eq!(thumbnail(b"definitely not a photo"), None);
    }
}
