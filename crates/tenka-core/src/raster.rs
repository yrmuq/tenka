use std::{borrow::Cow, io::Cursor};

use image::{
    DynamicImage, GenericImageView, ImageDecoder, ImageFormat, Limits, Rgba, RgbaImage,
    codecs::{jpeg::JpegDecoder, png::PngDecoder, webp::WebPDecoder},
    imageops::{FilterType, crop_imm, resize},
    metadata::Orientation,
};
use moxcms::{ColorProfile, DataColorSpace, Layout};
use ssimulacra2::{ColorPrimaries, Rgb, TransferCharacteristic, compute_frame_ssimulacra2};

use crate::{Error, MAX_JPEG_XL_PIXELS, MAX_PIXELS, MAX_SIDE, Result};

pub fn decode(bytes: &[u8]) -> Result<RgbaImage> {
    let reader = Cursor::new(bytes);
    match image::guess_format(bytes) {
        Ok(ImageFormat::Jpeg) => decode_jpeg(bytes, MAX_PIXELS),
        Ok(ImageFormat::Png) => {
            let decoder = PngDecoder::with_limits(reader, limits(MAX_PIXELS))?;
            if decoder.is_apng()? {
                return Err(Error::Animation);
            }
            // png 0.18 stores gAMA in gama_chunk, while image's gamma_value reads source_gamma.
            let gamma = png_gamma(bytes)?;
            decode_with_limit(decoder, MAX_PIXELS, gamma)
        }
        Ok(ImageFormat::WebP) => {
            let decoder = WebPDecoder::new(reader)?;
            if decoder.has_animation() {
                return Err(Error::Animation);
            }
            decode_still(decoder)
        }
        _ => Err(Error::Format),
    }
}

fn png_gamma(bytes: &[u8]) -> Result<Option<f64>> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let reader = decoder.read_info().map_err(|_| Error::Color)?;
    let info = reader.info();
    Ok(if info.srgb.is_some() {
        None
    } else {
        info.gama_chunk
            .map(|g| f64::from(g.into_scaled()) / 100000.0)
    })
}

pub fn decode_large_jpeg(bytes: &[u8]) -> Result<RgbaImage> {
    decode_jpeg(bytes, MAX_JPEG_XL_PIXELS)
}

fn limits(max_pixels: u64) -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(max_pixels * 12);
    limits
}

fn decode_still(decoder: impl ImageDecoder) -> Result<RgbaImage> {
    decode_with_limit(decoder, MAX_PIXELS, None)
}

fn decode_with_limit(
    mut decoder: impl ImageDecoder,
    max_pixels: u64,
    gamma: Option<f64>,
) -> Result<RgbaImage> {
    decoder.set_limits(limits(max_pixels))?;
    let (width, height) = decoder.dimensions();
    check_dimension_limits(width, height, max_pixels)?;
    let color = decoder.color_type();
    if color.bits_per_pixel() / u16::from(color.channel_count()) != 8 {
        return Err(Error::BitDepth);
    }
    let orientation = decoder.orientation()?;
    let profile = decoder.icc_profile()?;
    let mut decoded = DynamicImage::from_decoder(decoder)?;
    decoded.apply_orientation(orientation);
    match profile {
        Some(icc) => to_srgb(decoded, &icc),
        None => {
            let mut image = decoded.into_rgba8();
            if let Some(gamma) = gamma {
                if gamma <= 0.0 {
                    return Err(Error::Color);
                }
                let table: [u8; 256] = std::array::from_fn(|i| {
                    let v = (i as f64 / 255.0).powf(1.0 / gamma);
                    let value = if v <= 0.0031308 {
                        12.92 * v
                    } else {
                        1.055 * v.powf(1.0 / 2.4) - 0.055
                    };
                    (value * 255.0).round() as u8
                });
                for pixel in image.pixels_mut() {
                    for channel in &mut pixel.0[..3] {
                        *channel = table[usize::from(*channel)];
                    }
                }
            }
            Ok(image)
        }
    }
}

pub fn check_dimensions(width: u32, height: u32) -> Result<()> {
    check_dimension_limits(width, height, MAX_PIXELS)
}

pub fn check_dimension_limits(width: u32, height: u32, max_pixels: u64) -> Result<()> {
    if width.min(height) == 0
        || width.max(height) > MAX_SIDE
        || u64::from(width) * u64::from(height) > max_pixels
    {
        return Err(Error::Limits);
    }
    Ok(())
}

// Skip length-delimited metadata (including embedded thumbnails) before examining scan markers.
fn validate_jpeg(bytes: &[u8]) -> Result<()> {
    let mut index = 2;
    let mut scan = false;
    while index < bytes.len() {
        if scan {
            index += bytes[index..]
                .iter()
                .position(|&b| b == 0xff)
                .ok_or(Error::InvalidJpeg)?;
        }
        if bytes.get(index) != Some(&0xff) {
            return Err(Error::InvalidJpeg);
        }
        while bytes.get(index) == Some(&0xff) {
            index += 1;
        }
        let marker = *bytes.get(index).ok_or(Error::InvalidJpeg)?;
        index += 1;
        match marker {
            0 | 0xd0..=0xd7 if scan => continue,
            0xd9 if scan => {
                if bytes[index..].windows(2).any(|p| p == [0xff, 0xd8]) {
                    return Err(Error::MultiPicture);
                }
                if bytes[index..].iter().any(|&v| !matches!(v, 0 | 0xff)) {
                    return Err(Error::InvalidJpeg);
                }
                return Ok(());
            }
            0xd8 => return Err(Error::MultiPicture),
            0 | 0xd9 => return Err(Error::InvalidJpeg),
            _ => {}
        }
        let length = u16::from_be_bytes(
            bytes
                .get(index..index + 2)
                .ok_or(Error::InvalidJpeg)?
                .try_into()
                .unwrap(),
        ) as usize;
        if length < 2 || index + length > bytes.len() {
            return Err(Error::InvalidJpeg);
        }
        if marker == 0xe2 && bytes[index + 2..index + length].starts_with(b"MPF\0") {
            return Err(Error::MultiPicture);
        }
        scan = marker == 0xda;
        index += length;
    }
    Err(Error::InvalidJpeg)
}

fn decode_jpeg(bytes: &[u8], max_pixels: u64) -> Result<RgbaImage> {
    use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    validate_jpeg(bytes)?;
    let options = DecoderOptions::default()
        .set_strict_mode(true)
        .set_max_width(usize::MAX)
        .set_max_height(usize::MAX)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(|_| Error::InvalidJpeg)?;
    let (w, h) = decoder.dimensions().ok_or(Error::InvalidJpeg)?;
    check_dimension_limits(w as u32, h as u32, max_pixels)?;
    let orientation = decoder
        .exif()
        .and_then(|exif| Orientation::from_exif_chunk(exif))
        .unwrap_or(Orientation::NoTransforms);
    let profile = decoder.icc_profile();
    let pixels = decoder.decode().map_err(|_| Error::InvalidJpeg)?;
    let mut decoded = DynamicImage::ImageRgb8(
        image::RgbImage::from_raw(w as u32, h as u32, pixels).ok_or(Error::InvalidJpeg)?,
    );
    decoded.apply_orientation(orientation);
    match profile {
        Some(icc) => to_srgb(decoded, &icc),
        None => Ok(decoded.into_rgba8()),
    }
}

pub fn reversible_jpeg_dimensions(bytes: &[u8]) -> Result<(u32, u32)> {
    validate_jpeg(bytes)?;
    let mut decoder = JpegDecoder::new(Cursor::new(bytes))?;
    let (width, height) = decoder.dimensions();
    // Bound the coefficient buffers allocated by libjxl before invoking the encoder.
    check_dimension_limits(width, height, MAX_JPEG_XL_PIXELS)?;
    Ok(match decoder.orientation()? {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    })
}

pub fn to_srgb(image: DynamicImage, icc: &[u8]) -> Result<RgbaImage> {
    let source = ColorProfile::new_from_slice(icc).map_err(|_| Error::Color)?;
    let target = ColorProfile::new_srgb();
    let (layout, width, height, data) = match source.color_space {
        DataColorSpace::Rgb => {
            let rgba = image.into_rgba8();
            (Layout::Rgba, rgba.width(), rgba.height(), rgba.into_raw())
        }
        DataColorSpace::Gray => {
            let la = image.into_luma_alpha8();
            (Layout::GrayAlpha, la.width(), la.height(), la.into_raw())
        }
        _ => return Err(Error::Color),
    };
    let transform = source
        .create_transform_8bit(layout, &target, Layout::Rgba, Default::default())
        .map_err(|_| Error::Color)?;
    let mut pixels = vec![0; width as usize * height as usize * 4];
    transform
        .transform(&data, &mut pixels)
        .map_err(|_| Error::Color)?;
    RgbaImage::from_raw(width, height, pixels).ok_or(Error::Color)
}

pub fn limit_size(image: &RgbaImage, longest: u32) -> Cow<'_, RgbaImage> {
    let (width, height) = image.dimensions();
    let side = width.max(height);
    if side <= longest {
        return Cow::Borrowed(image);
    }

    let width_out = ((width * longest + side / 2) / side).max(1);
    let height_out = ((height * longest + side / 2) / side).max(1);
    resize_to(image, (width_out, height_out))
}

fn resize_to(image: &RgbaImage, (width, height): (u32, u32)) -> Cow<'_, RgbaImage> {
    if image.dimensions() == (width, height) {
        return Cow::Borrowed(image);
    }

    let linear = linear_table();
    let resized = {
        // Keep the same filter without allocating a full-resolution float buffer.
        resize(
            &LinearRgba { image, linear },
            width,
            height,
            FilterType::Lanczos3,
        )
    };
    Cow::Owned(RgbaImage::from_fn(width, height, |x, y| {
        from_linear(resized.get_pixel(x, y).0)
    }))
}

struct LinearRgba<'a> {
    image: &'a RgbaImage,
    linear: [f32; 256],
}

impl GenericImageView for LinearRgba<'_> {
    type Pixel = Rgba<f32>;

    fn dimensions(&self) -> (u32, u32) {
        self.image.dimensions()
    }

    fn get_pixel(&self, x: u32, y: u32) -> Self::Pixel {
        Rgba(to_linear(*self.image.get_pixel(x, y), &self.linear))
    }
}

fn linear_table() -> [f32; 256] {
    std::array::from_fn(|v| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn to_linear(Rgba([r, g, b, a]): Rgba<u8>, linear: &[f32; 256]) -> [f32; 4] {
    let alpha = f32::from(a) / 255.0;
    [
        linear[usize::from(r)] * alpha,
        linear[usize::from(g)] * alpha,
        linear[usize::from(b)] * alpha,
        alpha,
    ]
}

fn from_linear([r, g, b, a]: [f32; 4]) -> Rgba<u8> {
    let alpha = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    if alpha == 0 {
        return Rgba([0, 0, 0, 0]);
    }
    let gamma = |value: f32| {
        let linear = (value / a).clamp(0.0, 1.0);
        let srgb = if linear <= 0.003_130_8 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        (srgb * 255.0).round() as u8
    };
    Rgba([gamma(r), gamma(g), gamma(b), alpha])
}

pub fn alpha_equal(source: &RgbaImage, output: &RgbaImage) -> bool {
    source.dimensions() == output.dimensions()
        && source
            .pixels()
            .zip(output.pixels())
            .all(|(left, right)| left[3] == right[3])
}

pub struct Similarity {
    pub score: f64,
    pub max_block_error: f64,
}

impl Similarity {
    fn sample(source: &RgbaImage, candidate: &RgbaImage) -> Result<Self> {
        Ok(Self {
            score: score(source, candidate)?,
            max_block_error: block_error(source, candidate, None)?,
        })
    }

    fn merge(&mut self, other: Self) {
        self.score = self.score.min(other.score);
        self.max_block_error = self.max_block_error.max(other.max_block_error);
    }
}

pub struct QualityReference<'a> {
    original: &'a RgbaImage,
    overview: Cow<'a, RgbaImage>,
}

impl<'a> QualityReference<'a> {
    pub fn new(original: &'a RgbaImage) -> Self {
        Self {
            original,
            overview: limit_size(original, 1024),
        }
    }

    pub fn compare(&self, candidate: &RgbaImage) -> Result<Option<Similarity>> {
        self.compare_checked(candidate, None)
    }

    pub fn compare_checked(
        &self,
        candidate: &RgbaImage,
        cancelled: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<Option<Similarity>> {
        crate::check_cancelled(cancelled)?;
        if self.original == candidate {
            return Ok(Some(Similarity {
                score: 100.0,
                max_block_error: 0.0,
            }));
        }
        let (width, height) = self.original.dimensions();
        if width.min(height) < 8 || candidate.width().min(candidate.height()) < 8 {
            return Ok(None);
        }

        let mut lowest = None;
        if self.overview.width().min(self.overview.height()) >= 8 {
            let candidate_overview = resize_to(candidate, self.overview.dimensions());
            crate::check_cancelled(cancelled)?;
            lowest = Some(Similarity::sample(&self.overview, &candidate_overview)?);
        }

        if width.max(height) > 1024 {
            // Native-scale samples catch detail lost when both overviews are downscaled.
            let sample_size = (width.min(192), height.min(192));
            for (x, y) in [(1, 1), (3, 1), (2, 2), (1, 3), (3, 3)] {
                crate::check_cancelled(cancelled)?;
                let left = (width - sample_size.0) * x / 4;
                let top = (height - sample_size.1) * y / 4;
                let source =
                    crop_imm(self.original, left, top, sample_size.0, sample_size.1).to_image();
                let encoded = projected_crop(candidate, (width, height), (left, top), sample_size);
                let sample = Similarity::sample(&source, &encoded)?;
                match &mut lowest {
                    Some(similarity) => similarity.merge(sample),
                    None => lowest = Some(sample),
                }
            }
        }
        if width.max(height) > 1024
            && self.original.dimensions() == candidate.dimensions()
            && let Some(value) = &mut lowest
        {
            value.max_block_error =
                value
                    .max_block_error
                    .max(block_error(self.original, candidate, cancelled)?);
        }
        Ok(lowest)
    }
}

fn projected_crop(
    candidate: &RgbaImage,
    reference_size: (u32, u32),
    (left, top): (u32, u32),
    (width, height): (u32, u32),
) -> RgbaImage {
    if candidate.dimensions() == reference_size {
        return crop_imm(candidate, left, top, width, height).to_image();
    }

    // Reconstruct only the crop, keeping allocations independent of the full resolution.
    let (cols, rows) = candidate.dimensions();
    let x_scale = cols as f32 / reference_size.0 as f32;
    let y_scale = rows as f32 / reference_size.1 as f32;
    let pixel_position = |px: u32, scale: f32, limit: u32| {
        let position = ((px as f32 + 0.5) * scale - 0.5).clamp(0.0, (limit - 1) as f32);
        let first = position.floor() as u32;
        (first, (first + 1).min(limit - 1), position - first as f32)
    };
    let linear = linear_table();
    RgbaImage::from_fn(width, height, |x, y| {
        let (x0, x1, tx) = pixel_position(left + x, x_scale, cols);
        let (y0, y1, ty) = pixel_position(top + y, y_scale, rows);
        let (a, b, c, d) = (
            to_linear(*candidate.get_pixel(x0, y0), &linear),
            to_linear(*candidate.get_pixel(x1, y0), &linear),
            to_linear(*candidate.get_pixel(x0, y1), &linear),
            to_linear(*candidate.get_pixel(x1, y1), &linear),
        );
        from_linear(std::array::from_fn(|i| {
            let upper = a[i] + (b[i] - a[i]) * tx;
            let lower = c[i] + (d[i] - c[i]) * tx;
            upper + (lower - upper) * ty
        }))
    })
}

fn block_error(
    source: &RgbaImage,
    candidate: &RgbaImage,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<f64> {
    // Local differences expose fine contrast that a structure score can miss.
    const BLOCK: u32 = 8;
    let (width, height) = source.dimensions();
    let mut worst: f64 = 0.0;
    for top in (0..height).step_by(BLOCK as usize) {
        crate::check_cancelled(cancelled)?;
        for left in (0..width).step_by(BLOCK as usize) {
            let right = (left + BLOCK).min(width);
            let bottom = (top + BLOCK).min(height);
            let mut error = 0_u32;
            for y in top..bottom {
                for x in left..right {
                    let a = source.get_pixel(x, y).0.map(u32::from);
                    let b = candidate.get_pixel(x, y).0.map(u32::from);
                    let mut peak = 0;
                    for channel in 0..3 {
                        let dark_a = a[channel] * a[3];
                        let dark_b = b[channel] * b[3];
                        let light_a = dark_a + (255 - a[3]) * 255;
                        let light_b = dark_b + (255 - b[3]) * 255;
                        peak = peak
                            .max(dark_a.abs_diff(dark_b))
                            .max(light_a.abs_diff(light_b));
                    }
                    error += peak;
                }
            }
            let count = (right - left) * (bottom - top);
            worst = worst.max(f64::from(error) / (255.0 * f64::from(count)));
        }
    }
    Ok(worst)
}

fn score(source: &RgbaImage, output: &RgbaImage) -> Result<f64> {
    let rgb = |image: &RgbaImage, background: f32| {
        let pixels = image
            .pixels()
            .map(|&Rgba([r, g, b, a])| {
                let alpha = f32::from(a) / 255.0;
                [r, g, b].map(|c| (f32::from(c) / 255.0) * alpha + background * (1.0 - alpha))
            })
            .collect();
        Rgb::new(
            pixels,
            image.width() as usize,
            image.height() as usize,
            TransferCharacteristic::SRGB,
            ColorPrimaries::BT709,
        )
        .map_err(|_| Error::QualitySample)
    };
    let mut rating = compute_frame_ssimulacra2(rgb(source, 0.0)?, rgb(output, 0.0)?)
        .map_err(|_| Error::Measurement)?;
    if source.pixels().chain(output.pixels()).any(|p| p[3] != 255) {
        let light = compute_frame_ssimulacra2(rgb(source, 1.0)?, rgb(output, 1.0)?)
            .map_err(|_| Error::Measurement)?;
        rating = rating.min(light);
    }
    Ok(rating)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lazy_linear_resize_matches_resizing_a_full_float_buffer() {
        let image = RgbaImage::from_fn(24, 32, |x, y| {
            Rgba([(x * 9) as u8, (y * 7) as u8, 70, (x * 3 + y * 2) as u8])
        });
        let view = LinearRgba {
            image: &image,
            linear: linear_table(),
        };
        let buffer = image::Rgba32FImage::from_fn(24, 32, |x, y| view.get_pixel(x, y));
        let lazy = resize(&view, 9, 12, FilterType::Lanczos3);
        let eager = resize(&buffer, 9, 12, FilterType::Lanczos3);
        assert_eq!(lazy, eager);
    }

    #[test]
    fn png_gamma_is_applied_without_changing_alpha() {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_source_gamma(png::ScaledFloat::from_scaled(100000));
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[128, 0, 255, 42])
            .unwrap();
        assert_eq!(decode(&bytes).unwrap().get_pixel(0, 0).0, [188, 0, 255, 42]);
    }

    #[test]
    fn corner_damage_is_measured_at_native_resolution() {
        let original = RgbaImage::from_pixel(1200, 64, Rgba([128, 128, 128, 255]));
        let mut changed = original.clone();
        for x in 0..8 {
            for y in 0..8 {
                changed.put_pixel(x, y, Rgba([244, 0, 0, 255]));
            }
        }
        let value = QualityReference::new(&original)
            .compare(&changed)
            .unwrap()
            .unwrap();
        assert!(value.max_block_error >= 128.0);
    }
}
