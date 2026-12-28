use super::*;
use crate::{OptimizationMode, Options, OutputFormat, Source, optimize_for_conversion};
use image::{
    ImageEncoder, RgbImage,
    codecs::{jpeg::JpegEncoder, webp::WebPEncoder},
};
use std::sync::atomic::AtomicBool;

const EXIF: &[u8] = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
const XMP: &[u8] = br#"<x xmlns:t="http://ns.adobe.com/tiff/1.0/" t:Orientation="6"><t:Orientation> 6 </t:Orientation><other>6</other></x>"#;

fn tagged_png(late: bool, iptc: bool) -> Vec<u8> {
    let mut bytes = vec![];
    let mut encoder = png::Encoder::new(&mut bytes, 48, 32);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    let tags = |writer: &mut png::Writer<&mut Vec<u8>>| {
        writer.write_chunk(png::chunk::eXIf, EXIF).unwrap();
        let mut packet = png::text_metadata::ITXtChunk::new(
            "XML:com.adobe.xmp",
            std::str::from_utf8(XMP).unwrap(),
        );
        packet.compressed = true;
        writer.write_text_chunk(&packet).unwrap();
        if iptc {
            writer
                .write_chunk(png::chunk::tEXt, b"Raw profile type iptc\0data")
                .unwrap();
        }
    };
    if !late {
        tags(&mut writer);
    }
    writer.write_image_data(&[112; 48 * 32 * 3]).unwrap();
    if late {
        tags(&mut writer);
    }
    writer.finish().unwrap();
    bytes
}

#[test]
fn png_reads_through_iend_and_normalizes_both_orientation_fields() {
    for late in [false, true] {
        let bytes = tagged_png(late, false);
        let tags = Tags::read(&bytes).unwrap();
        assert_eq!(tags.orientation(), Orientation::Rotate90);
        let tags = tags.for_pixels().unwrap();
        let packet = String::from_utf8(tags.xmp.unwrap()).unwrap();
        assert!(packet.contains("t:Orientation=\"1\""));
        assert!(packet.contains("<t:Orientation> 1 </t:Orientation>"));
        assert!(packet.contains("<other>6</other>"));
        assert_eq!(
            Orientation::from_exif_chunk(&tags.exif.unwrap()),
            Some(Orientation::NoTransforms)
        );
        let with_iptc = tagged_png(late, true);
        for format in OutputFormat::ALL {
            assert!(matches!(
                optimize_for_conversion(
                    &with_iptc,
                    Options {
                        format,
                        auto_resize: false
                    },
                    OptimizationMode::Best,
                    &AtomicBool::new(false)
                ),
                Err(Error::Metadata)
            ));
        }
        assert!(Tags::read(&bytes[..bytes.len() - 12]).is_err());
    }
}

#[test]
fn pixel_api_and_file_api_have_distinct_metadata_contracts() {
    let bytes = tagged_png(true, false);
    let stop = AtomicBool::new(false);
    let source = Source::decode(&bytes).unwrap();
    let options = Options::default();
    let mode = OptimizationMode::Best;
    let pixels = source
        .optimize_for_conversion(options, bytes.len(), mode, &stop)
        .unwrap()
        .unwrap();
    let (_, output) = optimize_for_conversion(&bytes, options, mode, &stop).unwrap();
    let output = output.unwrap();
    assert_eq!(output.dimensions, (32, 48));
    assert_eq!(pixels.dimensions, output.dimensions);
    assert!(crate::jxl_header::exif(&pixels.bytes).is_none());
    assert!(crate::jxl_header::exif(&output.bytes).is_some());
    let normalized = b"t:Orientation=\"1\"";
    assert!(
        output
            .bytes
            .windows(normalized.len())
            .any(|s| s == normalized)
    );
}

#[test]
fn webp_applies_all_orientations_with_or_without_exif_header() {
    let pixels = RgbImage::from_fn(4, 3, |x, y| image::Rgb([x as u8, y as u8, 99]));
    for value in 1..=8 {
        let mut expected = image::DynamicImage::ImageRgb8(pixels.clone());
        expected.apply_orientation(Orientation::from_exif(value).unwrap());
        for prefix in [b"".as_slice(), b"Exif\0\0"] {
            let mut raw = EXIF.to_vec();
            raw[18] = value;
            let mut bytes = Vec::new();
            let mut writer = WebPEncoder::new_lossless(&mut bytes);
            writer.set_exif_metadata([prefix, &raw].concat()).unwrap();
            writer
                .write_image(pixels.as_raw(), 4, 3, image::ExtendedColorType::Rgb8)
                .unwrap();
            let source = Source::decode(&bytes).unwrap();
            assert_eq!(source.0, expected.to_rgba8());
            let normalized = Tags::read(&bytes)
                .unwrap()
                .for_pixels()
                .unwrap()
                .exif
                .unwrap();
            assert_eq!(
                Orientation::from_exif_chunk(&normalized),
                Some(Orientation::NoTransforms)
            );
        }
    }
}

fn segment(marker: u8, bytes: &[u8]) -> Vec<u8> {
    let mut segment = vec![0xff, marker];
    segment.extend_from_slice(&(bytes.len() as u16 + 2).to_be_bytes());
    segment.extend_from_slice(bytes);
    segment
}

#[test]
fn jpeg_checks_metadata_between_scans_and_after_the_last_scan() {
    let scan = b"\xff\xda\0\x08\x01\x01\0\0\x3f\0\x01\xff\0";
    let exif = segment(0xe1, &[b"Exif\0\0".as_slice(), EXIF].concat());
    let xmp = segment(
        0xe1,
        &[b"http://ns.adobe.com/xap/1.0/\0".as_slice(), XMP].concat(),
    );
    let header = [b"\xff\xd8".as_slice(), scan, &exif, &xmp, scan].concat();
    let tags = Tags::read(&[header.as_slice(), b"\xff\xd9"].concat()).unwrap();
    assert_eq!(tags.exif.as_deref(), Some(EXIF));
    assert_eq!(tags.xmp_orientation, Some(Orientation::Rotate90));
    for payload in [
        segment(0xed, b"Photoshop 3.0\0\x38BIM\x04\x04"),
        segment(0xe1, b"Exif\0\0duplicate"),
    ] {
        let bytes = [header.as_slice(), &payload, b"\xff\xd9"].concat();
        assert!(Tags::read(&bytes).unwrap().original_only);
    }
    assert!(matches!(Tags::read(&header), Err(Error::InvalidJpeg)));
    assert!(matches!(
        Tags::read(b"\xff\xd8\xff\xfe\0\x03a\xff\xd9"),
        Err(Error::InvalidJpeg)
    ));
}

#[test]
fn jpeg_comments_are_accepted_at_either_end_and_resolution_survives() {
    let mut jpeg = vec![];
    JpegEncoder::new(&mut jpeg)
        .encode_image(&RgbImage::new(32, 16))
        .unwrap();
    let comment = segment(0xfe, b"Camera test");
    for offset in [2, jpeg.len() - 2] {
        let mut input = jpeg.clone();
        input.splice(offset..offset, comment.clone());
        assert_eq!(Source::decode(&input).unwrap().dimensions(), (32, 16));
        for format in OutputFormat::ALL {
            let (_, result) = optimize_for_conversion(
                &input,
                Options {
                    format,
                    auto_resize: false,
                },
                OptimizationMode::Best,
                &AtomicBool::new(false),
            )
            .unwrap();
            assert!(result.is_some());
        }
    }
    let app = segment(
        0xed,
        b"Photoshop 3.0\0\x38BIM\x03\xed\0\0\0\0\0\x10\0H\0\0\0\x01\0\x01\0H\0\0\0\x01\0\x01",
    );
    jpeg.splice(2..2, app);
    let options = Options {
        format: OutputFormat::Webp,
        auto_resize: false,
    };
    let (_, result) = optimize_for_conversion(
        &jpeg,
        options,
        OptimizationMode::Best,
        &AtomicBool::new(false),
    )
    .unwrap();
    let tags = Tags::read(&result.unwrap().bytes).unwrap();
    let exif = exif::Reader::new().read_raw(tags.exif.unwrap()).unwrap();
    for field in [exif::Tag::XResolution, exif::Tag::YResolution] {
        let value = &exif.get_field(field, exif::In::PRIMARY).unwrap().value;
        assert!(matches!(value, exif::Value::Rational(r) if r[0].to_f64() == 72.0));
    }
}

#[test]
fn extended_xmp_requires_byte_exact_jpeg_reconstruction() {
    let mut jpeg = vec![];
    JpegEncoder::new(&mut jpeg)
        .encode_image(&RgbImage::new(32, 16))
        .unwrap();
    let xmp = b"http://ns.adobe.com/xap/1.0/\0<doc xmlns:n='http://ns.adobe.com/xmp/note/' n:HasExtendedXMP='12345678123456781234567812345678'/>";
    let ext = b"http://ns.adobe.com/xmp/extension/\x0012345678123456781234567812345678\0\0\0\x06\0\0\0\0<xmp/>";
    for parts in [
        vec![],
        segment(0xe1, &ext[..ext.len() - 1]),
        segment(0xe1, ext).repeat(2),
    ] {
        let mut incomplete = jpeg.clone();
        incomplete.splice(2..2, [segment(0xe1, xmp), parts].concat());
        assert!(matches!(Tags::read(&incomplete), Err(Error::Metadata)));
    }
    jpeg.splice(2..2, [segment(0xe1, xmp), segment(0xe1, ext)].concat());
    let mode = OptimizationMode::Best;
    let stop = AtomicBool::new(false);
    let webp = Options {
        format: OutputFormat::Webp,
        auto_resize: false,
    };
    assert!(matches!(
        optimize_for_conversion(&jpeg, webp, mode, &stop),
        Err(Error::Metadata)
    ));
    let (_, output) = optimize_for_conversion(&jpeg, Options::default(), mode, &stop).unwrap();
    let output = output.unwrap();
    let (_, restored) = jpegxl_rs::decoder_builder()
        .build()
        .unwrap()
        .reconstruct(&output.bytes)
        .unwrap();
    assert!(matches!(restored, jpegxl_rs::decode::Data::Jpeg(data) if data == jpeg));
}
