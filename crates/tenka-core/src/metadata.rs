mod jpeg;
mod xmp;

use crate::{Error, Result};
use image::{ImageDecoder, ImageFormat, codecs::webp::WebPDecoder, metadata::Orientation};
use jpegxl_rs::encode::{JxlEncoder, Metadata};
use std::io::Cursor;

#[derive(Default)]
pub(crate) struct Tags {
    pub exif: Option<Vec<u8>>,
    xmp: Option<Vec<u8>>,
    xmp_orientation: Option<Orientation>,
    pub original_only: bool,
    pub png_icc: bool,
    pub gamma: Option<png::ScaledFloat>,
    pub chromaticities: Option<png::SourceChromaticities>,
}

impl Tags {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let mut tags = match image::guess_format(bytes) {
            Ok(ImageFormat::Jpeg) => jpeg::read(bytes)?,
            Ok(ImageFormat::Png) => Self::png(bytes)?,
            Ok(ImageFormat::WebP) => {
                let mut decoder = WebPDecoder::new(Cursor::new(bytes))?;
                Self {
                    exif: decoder.exif_metadata()?,
                    xmp: decoder.xmp_metadata()?,
                    ..Self::default()
                }
            }
            _ => return Err(Error::Format),
        };
        if let Some(raw) = &mut tags.exif
            && raw.starts_with(b"Exif\0\0")
        {
            raw.drain(..6);
        }
        if let Some(packet) = &mut tags.xmp {
            match xmp::normalize(packet) {
                Ok(direction) => tags.xmp_orientation = direction,
                Err(_) => tags.original_only = true,
            }
        }
        Ok(tags)
    }

    fn png(mut bytes: &[u8]) -> Result<Self> {
        use png::{Decoded, chunk};
        // The high-level decoder silently ignores malformed ancillary chunks.
        let mut decoder = png::StreamingDecoder::new();
        decoder.set_ignore_iccp_chunk(true);
        let mut remaining = png::Limits::default().bytes;
        let mut png_icc = false;
        loop {
            if bytes.is_empty() {
                return Err(Error::Metadata);
            }
            let (consumed, event) = decoder.update(bytes, None).map_err(|_| Error::Metadata)?;
            bytes = &bytes[consumed..];
            match event {
                Decoded::BadAncillaryChunk(_) => return Err(Error::Metadata),
                Decoded::ChunkBegin(_, chunk::iCCP) => png_icc = true,
                Decoded::ChunkBegin(
                    size,
                    chunk::eXIf | chunk::iTXt | chunk::zTXt | chunk::tEXt,
                ) => {
                    let allocation =
                        size as usize + std::mem::size_of::<png::text_metadata::ITXtChunk>();
                    remaining = remaining.checked_sub(allocation).ok_or(Error::Metadata)?;
                }
                Decoded::ChunkComplete(chunk::IEND) => break,
                _ => {}
            }
        }
        let info = decoder.info().ok_or(Error::Metadata)?;
        let mut tags = Self {
            png_icc,
            exif: info.exif_metadata.as_deref().map(<[u8]>::to_vec),
            ..Self::default()
        };
        if info.srgb.is_none() {
            tags.gamma = info.gama_chunk;
            tags.chromaticities = info.chrm_chunk;
        }
        const XMP: &str = "XML:com.adobe.xmp";
        for key in info
            .uncompressed_latin1_text
            .iter()
            .map(|t| &t.keyword)
            .chain(info.compressed_latin1_text.iter().map(|t| &t.keyword))
        {
            if key.to_ascii_lowercase().starts_with("raw profile type ") || key == XMP {
                tags.original_only = true;
            }
        }
        for packet in &info.utf8_text {
            if packet.keyword != XMP {
                tags.original_only |= packet
                    .keyword
                    .to_ascii_lowercase()
                    .starts_with("raw profile type ");
                continue;
            }
            if tags.xmp.is_some() {
                tags.original_only = true;
                break;
            }
            let mut packet = packet.clone();
            packet.decompress_text().map_err(|_| Error::Metadata)?;
            tags.xmp = Some(packet.get_text().map_err(|_| Error::Metadata)?.into_bytes());
        }
        Ok(tags)
    }

    pub fn orientation(&self) -> Orientation {
        self.exif
            .as_deref()
            .and_then(Orientation::from_exif_chunk)
            .or(self.xmp_orientation)
            .unwrap_or(Orientation::NoTransforms)
    }

    pub fn needs_pixel_rotation(&self) -> bool {
        self.orientation() != Orientation::NoTransforms
            && self
                .exif
                .as_deref()
                .and_then(Orientation::from_exif_chunk)
                .is_none()
    }

    pub fn for_pixels(mut self) -> Result<Self> {
        if self.original_only {
            return Err(Error::Metadata);
        }
        if let Some(exif) = &mut self.exif {
            let _ = Orientation::remove_from_exif_chunk(exif);
        }
        Ok(self)
    }

    pub fn payload_size(&self) -> usize {
        self.exif.as_ref().map_or(0, Vec::len) + self.xmp.as_ref().map_or(0, Vec::len)
    }

    pub fn present(&self) -> bool {
        self.exif.is_some() || self.xmp.is_some()
    }

    pub fn add_to_jxl(&self, encoder: &mut JxlEncoder<'_, '_>) {
        if let Some(raw) = &self.exif {
            let mut data = vec![0; 4];
            data.extend_from_slice(raw);
            encoder.add_metadata(&Metadata::Exif(&data), false);
        }
        if let Some(data) = &self.xmp {
            encoder.add_metadata(&Metadata::Xmp(data), false);
        }
    }

    pub fn add_to_webp(&self, encoded: Vec<u8>) -> Result<Vec<u8>> {
        use libwebp_sys::{
            WebPData, WebPFree, WebPGetMuxABIVersion, WebPMuxAssemble, WebPMuxCreateInternal,
            WebPMuxDelete, WebPMuxError::WEBP_MUX_OK, WebPMuxSetChunk,
        };
        if !self.present() {
            return Ok(encoded);
        }
        let data = |bytes: &[u8]| WebPData {
            bytes: bytes.as_ptr(),
            size: bytes.len(),
        };
        // SAFETY: all borrowed chunks live through assembly. The mux and assembled buffer have separate owners.
        unsafe {
            let mux = WebPMuxCreateInternal(&data(&encoded), 0, WebPGetMuxABIVersion());
            if mux.is_null() {
                return Err(Error::Metadata);
            }
            let mut output = WebPData {
                bytes: std::ptr::null(),
                size: 0,
            };
            let ok = [(c"EXIF", &self.exif), (c"XMP ", &self.xmp)]
                .into_iter()
                .all(|(name, chunk)| {
                    chunk.as_ref().is_none_or(|bytes| {
                        WebPMuxSetChunk(mux, name.as_ptr(), &data(bytes), 0) == WEBP_MUX_OK
                    })
                })
                && WebPMuxAssemble(mux, &mut output) == WEBP_MUX_OK;
            WebPMuxDelete(mux);
            let result = if ok && !output.bytes.is_null() {
                Ok(std::slice::from_raw_parts(output.bytes, output.size).to_vec())
            } else {
                Err(Error::Metadata)
            };
            WebPFree(output.bytes.cast_mut().cast());
            result
        }
    }
}

#[cfg(test)]
mod tests;
