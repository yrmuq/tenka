use crate::{Error, Result};
use image::metadata::Orientation;
use roxmltree::{Document, ParsingOptions};

const TIFF: &str = "http://ns.adobe.com/tiff/1.0/";
const NOTE: &str = "http://ns.adobe.com/xmp/note/";

fn parse(raw: &[u8]) -> Result<Document<'_>> {
    let xml = std::str::from_utf8(raw)
        .map_err(|_| Error::Metadata)?
        .trim_end_matches('\0');
    Document::parse_with_options(
        xml,
        ParsingOptions {
            nodes_limit: 100_000,
            ..Default::default()
        },
    )
    .map_err(|_| Error::Metadata)
}

/// Every part of the one referenced packet must be present, including out-of-order parts.
pub(super) fn verify_extensions(packet: Option<&[u8]>, parts: Vec<&[u8]>) -> Result<()> {
    let Some(packet) = packet else {
        return if parts.is_empty() {
            Ok(())
        } else {
            Err(Error::Metadata)
        };
    };
    const MARKER: &[u8] = b"HasExtendedXMP";
    if parts.is_empty() && !packet.windows(MARKER.len()).any(|s| s == MARKER) {
        return Ok(());
    }
    let doc = parse(packet)?;
    let mut refs = doc.descendants().filter_map(|node| {
        if node.has_tag_name((NOTE, "HasExtendedXMP")) {
            node.text()
        } else {
            node.attribute((NOTE, "HasExtendedXMP"))
        }
    });
    let Some(guid) = refs.next() else {
        return if parts.is_empty() {
            Ok(())
        } else {
            Err(Error::Metadata)
        };
    };
    if refs.next().is_some() || guid.len() != 32 || !guid.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::Metadata);
    }
    let mut total = None;
    let mut ranges = Vec::with_capacity(parts.len());
    for part in parts {
        // 32 hexadecimal identifier bytes, then big-endian packet length and part offset.
        if part.len() <= 40 || !part.starts_with(guid.as_bytes()) {
            return Err(Error::Metadata);
        }
        let length = u32::from_be_bytes(part[32..36].try_into().unwrap());
        let offset = u32::from_be_bytes(part[36..40].try_into().unwrap());
        if total.replace(length).is_some_and(|n| length != n) {
            return Err(Error::Metadata);
        }
        ranges.push((offset, (part.len() - 40) as u32));
    }
    ranges.sort_unstable();
    let mut end = 0;
    for (offset, len) in ranges {
        if offset != end {
            return Err(Error::Metadata);
        }
        end = offset.checked_add(len).ok_or(Error::Metadata)?;
    }
    if total != Some(end) {
        return Err(Error::Metadata);
    }
    Ok(())
}

/// Change just the TIFF orientation values, preserving packet length, namespaces and padding.
pub(super) fn normalize(raw: &mut [u8]) -> Result<Option<Orientation>> {
    let document = parse(raw)?;
    let xml = document.input_text();
    let mut orientation = None;
    let mut offsets = Vec::new();
    let mut record = |range: std::ops::Range<usize>| -> Result<()> {
        let value = xml.get(range.clone()).ok_or(Error::Metadata)?;
        let [digit @ b'1'..=b'8'] = value.trim().as_bytes() else {
            return Err(Error::Metadata);
        };
        let direction = Orientation::from_exif(digit - b'0').ok_or(Error::Metadata)?;
        if orientation
            .replace(direction)
            .is_some_and(|o| o != direction)
        {
            return Err(Error::Metadata);
        }
        offsets.push(range.start + value.len() - value.trim_start().len());
        Ok(())
    };
    for node in document.descendants().filter(|n| n.is_element()) {
        // Extended packets need their original JPEG segment map, including the reference.
        if node.has_tag_name((NOTE, "HasExtendedXMP"))
            || node.has_attribute((NOTE, "HasExtendedXMP"))
        {
            return Err(Error::Metadata);
        }
        if let Some(attribute) = node.attribute_node((TIFF, "Orientation")) {
            record(attribute.range_value())?;
        }
        if node.has_tag_name((TIFF, "Orientation")) {
            let text = node
                .first_child()
                .filter(|t| t.is_text() && t.next_sibling().is_none())
                .ok_or(Error::Metadata)?;
            record(text.range())?;
        }
    }
    for offset in offsets {
        raw[offset] = b'1';
    }
    Ok(orientation)
}
