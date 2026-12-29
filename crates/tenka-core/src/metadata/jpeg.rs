use super::Tags;
use crate::{Error, Result};

// Scan marker boundaries, never the contents of length-prefixed segments or embedded thumbnails.
pub(super) fn read(bytes: &[u8]) -> Result<Tags> {
    let mut tags = Tags::default();
    let mut extensions = Vec::new();
    let mut index = 2;
    let mut scan = false;
    let mut saw_scan = false;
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
            0xd9 if saw_scan => {
                if bytes[index..].windows(2).any(|p| p == [0xff, 0xd8]) {
                    return Err(Error::MultiPicture);
                }
                if bytes[index..].iter().any(|&v| !matches!(v, 0 | 0xff)) {
                    return Err(Error::InvalidJpeg);
                }
                super::xmp::verify_extensions(tags.xmp.as_deref(), extensions)?;
                return Ok(tags);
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
        let payload = &bytes[index + 2..index + length];
        match marker {
            0xe1 => {
                if let Some(raw) = payload.strip_prefix(b"Exif\0\0") {
                    tags.original_only |= tags.exif.replace(raw.to_vec()).is_some();
                } else if let Some(packet) = payload.strip_prefix(b"http://ns.adobe.com/xap/1.0/\0")
                {
                    tags.original_only |= tags.xmp.replace(packet.to_vec()).is_some();
                } else if let Some(part) =
                    payload.strip_prefix(b"http://ns.adobe.com/xmp/extension/\0")
                {
                    extensions.push(part);
                    tags.original_only = true;
                } else if payload.starts_with(b"http://ns.adobe.com/xmp/") {
                    return Err(Error::Metadata);
                }
            }
            0xe2 if payload.starts_with(b"MPF\0") => return Err(Error::MultiPicture),
            0xed if payload.starts_with(b"Photoshop 3.0\0") => {
                if tags.exif.is_none()
                    && let Some(exif) = resolution_exif(payload)
                {
                    tags.exif = Some(exif);
                } else {
                    tags.original_only = true;
                }
            }
            _ => {}
        }
        scan = marker == 0xda;
        saw_scan |= scan;
        index += length;
    }
    Err(Error::InvalidJpeg)
}

// A standalone, unnamed ResolutionInfo (1005) in pixels/inch maps exactly to TIFF rationals.
// Every other Photoshop block, including IPTC and mixed resources, requires the original JPEG.
fn resolution_exif(payload: &[u8]) -> Option<Vec<u8>> {
    let resolution = payload.strip_prefix(b"Photoshop 3.0\0\x38BIM\x03\xed\0\0\0\0\0\x10")?;
    if resolution.len() != 16
        || resolution[4..8] != [0, 1, 0, 1]
        || resolution[12..] != [0, 1, 0, 1]
    {
        return None;
    }
    let mut tiff = b"MM\0*\0\0\0\x08\0\x03".to_vec();
    tiff.extend_from_slice(b"\x01\x1a\0\x05\0\0\0\x01\0\0\0\x32");
    tiff.extend_from_slice(b"\x01\x1b\0\x05\0\0\0\x01\0\0\0\x3a");
    tiff.extend_from_slice(b"\x01\x28\0\x03\0\0\0\x01\0\x02\0\0\0\0\0\0");
    for value in [&resolution[..4], &resolution[8..12]] {
        tiff.extend_from_slice(value);
        tiff.extend_from_slice(&65536u32.to_be_bytes());
    }
    Some(tiff)
}
