use crate::{Error, Result};
use image::{ImageDecoder, ImageReader, metadata::Orientation};
use jpegxl_rs::encode::{JxlEncoder, Metadata};
use std::io::Cursor;

#[derive(Default)]
pub(crate) struct Tags {
    exif: Option<Vec<u8>>,
    xmp: Option<Vec<u8>>,
}

impl Tags {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let mut decoder = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|_| Error::Metadata)?
            .into_decoder()?;
        if decoder.iptc_metadata()?.is_some() {
            return Err(Error::Metadata);
        }
        let mut exif = decoder.exif_metadata()?;
        if let Some(raw) = &mut exif {
            if raw.starts_with(b"Exif\0\0") {
                raw.drain(..6);
            }
            let _ = Orientation::remove_from_exif_chunk(raw);
        }
        let xmp = decoder.xmp_metadata()?;
        Ok(Self { exif, xmp })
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
