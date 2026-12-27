//! Image bytes to pixels (docs/PROJECT.md 23.3, 23.4): the size is read before anything else,
//! then one frame, turned as its EXIF says and reduced to what a panel can use.

use std::io::Cursor;

use image::{
    AnimationDecoder as _, DynamicImage, ImageDecoder as _, ImageFormat, ImageReader, RgbaImage,
    codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
    metadata::Orientation,
};

use super::detect::FileType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureLimits {
    pub pixels: u64,
    /// The longest side taken.
    pub side: u32,
    /// The most the pixels may take once decoded.
    pub decoded_bytes: u64,
    /// The longest side of what is kept and drawn.
    pub shown_side: u32,
}

impl Default for PictureLimits {
    fn default() -> Self {
        Self {
            pixels: 50_000_000,
            side: 16_384,
            decoded_bytes: 256 * 1024 * 1024,
            shown_side: 2_048,
        }
    }
}

pub struct Picture {
    /// Ready for the screen: blue and red are swapped, as GPUI draws them.
    pub pixels: RgbaImage,
    /// The size of the stored image, turned.
    pub width: u32,
    pub height: u32,
    /// Only the first frame is here.
    pub is_animated: bool,
}

impl Picture {
    pub fn is_reduced(&self) -> bool {
        self.pixels.width().max(self.pixels.height()) < self.width.max(self.height)
    }
}

// @NOTE: values are never logged, so only sizes are printed.
impl std::fmt::Debug for Picture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Picture")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("is_animated", &self.is_animated)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureError {
    TooLarge { width: u32, height: u32 },
    Damaged,
}

pub fn decode(
    bytes: &[u8],
    file: FileType,
    limits: &PictureLimits,
) -> Result<Picture, PictureError> {
    let format = format_of(file).ok_or(PictureError::Damaged)?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut reading = image::Limits::default();
    reading.max_alloc = Some(limits.decoded_bytes);
    reader.limits(reading);
    let mut decoder = reader.into_decoder().map_err(|_| PictureError::Damaged)?;
    let (width, height) = decoder.dimensions();
    let too_large = width > limits.side
        || height > limits.side
        || u64::from(width) * u64::from(height) > limits.pixels
        || decoder.total_bytes() > limits.decoded_bytes;
    if too_large {
        return Err(PictureError::TooLarge { width, height });
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let decoded = DynamicImage::from_decoder(decoder).map_err(|_| PictureError::Damaged)?;
    let mut shown = reduced(decoded, limits.shown_side);
    shown.apply_orientation(orientation);
    let mut pixels = shown.into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let turned = matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    let (width, height) = if turned {
        (height, width)
    } else {
        (width, height)
    };
    Ok(Picture {
        pixels,
        width,
        height,
        is_animated: is_animated(bytes, file),
    })
}

fn format_of(file: FileType) -> Option<ImageFormat> {
    match file {
        FileType::Png => Some(ImageFormat::Png),
        FileType::Jpeg => Some(ImageFormat::Jpeg),
        FileType::Gif => Some(ImageFormat::Gif),
        FileType::Webp => Some(ImageFormat::WebP),
        FileType::Bmp => Some(ImageFormat::Bmp),
        _ => None,
    }
}

/// Never enlarged.
fn reduced(image: DynamicImage, side: u32) -> DynamicImage {
    if image.width().max(image.height()) <= side {
        return image;
    }
    image.thumbnail(side, side)
}

fn is_animated(bytes: &[u8], file: FileType) -> bool {
    let bytes = Cursor::new(bytes);
    match file {
        FileType::Png => PngDecoder::new(bytes)
            .and_then(|decoder| decoder.is_apng())
            .unwrap_or(false),
        FileType::Webp => WebPDecoder::new(bytes).is_ok_and(|decoder| decoder.has_animation()),
        // @NOTE: only a second frame tells; the first one already fitted the limits.
        FileType::Gif => {
            GifDecoder::new(bytes).is_ok_and(|decoder| decoder.into_frames().take(2).count() > 1)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../commands/src/fake/samples");

    fn sample(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(SAMPLES).join(name)).expect("a sample")
    }

    fn decoded(name: &str) -> Picture {
        let bytes = sample(name);
        let file = FileType::of(&bytes).expect("a known type");
        decode(&bytes, file, &PictureLimits::default()).expect("a picture")
    }

    #[test]
    fn every_drawn_format_is_decoded() {
        for name in [
            "landscape.png",
            "landscape.jpg",
            "landscape.bmp",
            "animated.gif",
            "animated.webp",
        ] {
            let picture = decoded(name);
            assert!(picture.width > 0 && picture.height > 0, "{name}");
            assert_eq!(picture.pixels.dimensions(), (picture.width, picture.height));
        }
    }

    #[test]
    fn a_turned_photo_is_turned_and_animations_say_so() {
        let turned = decoded("turned.jpg");
        assert!(turned.height > turned.width);
        assert!(decoded("animated.gif").is_animated);
        assert!(decoded("animated.webp").is_animated);
        assert!(!decoded("landscape.png").is_animated);
    }

    #[test]
    fn a_large_picture_is_reduced() {
        let limits = PictureLimits {
            shown_side: 100,
            ..PictureLimits::default()
        };
        let picture = decode(&sample("landscape.png"), FileType::Png, &limits).expect("a picture");

        assert!(picture.is_reduced());
        assert_eq!((picture.width, picture.height), (320, 200));
        assert!(picture.pixels.width() <= 100);
    }

    #[test]
    fn a_header_claiming_a_huge_picture_is_refused_before_decoding() {
        // A BMP header saying 60000 x 60000 with no pixels behind it.
        let mut bytes = sample("landscape.bmp")[..54].to_vec();
        bytes[18..22].copy_from_slice(&60_000_u32.to_le_bytes());
        bytes[22..26].copy_from_slice(&60_000_u32.to_le_bytes());

        let refused = decode(&bytes, FileType::Bmp, &PictureLimits::default());

        assert!(matches!(
            refused,
            Err(PictureError::TooLarge { .. } | PictureError::Damaged)
        ));
    }

    #[test]
    fn a_cut_file_is_damaged() {
        let bytes = sample("landscape.png");

        let refused = decode(&bytes[..40], FileType::Png, &PictureLimits::default());

        assert!(matches!(refused, Err(PictureError::Damaged)));
    }
}
