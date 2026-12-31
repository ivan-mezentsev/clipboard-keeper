//! Decode only a display-sized preview. The original pasteboard representation
//! is retained independently, including metadata and additional image frames.

use crate::clip::Format;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::CGImage;
use objc2_image_io::{
    CGImageSource, kCGImageSourceCreateThumbnailFromImageAlways,
    kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceShouldCache,
    kCGImageSourceThumbnailMaxPixelSize,
};

pub fn thumbnail(format: &Format, max_pixels: usize) -> Option<CFRetained<CGImage>> {
    let data = format.original()?;
    // SAFETY: The ImageIO keys below are immutable CFStrings. Their corresponding
    // values are a CFNumber for the pixel bound and CFBooleans for the switches.
    unsafe {
        let options = CFDictionary::<CFString, CFType>::from_slices(
            &[
                kCGImageSourceThumbnailMaxPixelSize,
                kCGImageSourceCreateThumbnailFromImageAlways,
                kCGImageSourceCreateThumbnailWithTransform,
                kCGImageSourceShouldCache,
            ],
            &[
                CFNumber::new_isize(max_pixels as isize).as_ref(),
                CFBoolean::new(true).as_ref(),
                CFBoolean::new(true).as_ref(),
                CFBoolean::new(false).as_ref(),
            ],
        );
        let source = CGImageSource::with_data((*data).as_ref(), None)?;
        source.thumbnail_at_index(0, Some(options.as_opaque()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_is_bounded_and_does_not_change_the_original() {
        let png = include_bytes!("../../tests/fixtures/clipboard.png");
        let mut format = Format {
            kind: "public.png".into(),
            data: png.to_vec(),
            expanded_len: None,
        };
        let small = thumbnail(&format, 12).unwrap();
        assert!((1..=12).contains(&CGImage::width(Some(&small))));
        assert!((1..=12).contains(&CGImage::height(Some(&small))));
        assert_eq!(format.data, png);
        format.data.truncate(5);
        assert!(thumbnail(&format, 12).is_none());
    }
}
