use legacyfmtrs_core::asf::{self, GUID_HEADER};
use legacyfmtrs_core::avi::{self, AviMuxStream, AviMuxer};
use legacyfmtrs_core::flv::{self, FlvMuxer, EX_PACKET_CODED_FRAMES, EX_PACKET_SEQUENCE_START};
use legacyfmtrs_core::nut::{self, MAIN_STARTCODE, NUT_FILE_ID, STREAM_STARTCODE};
use legacyfmtrs_core::{
    detect_format, inspect, inspect_with_limits, ContainerFormat, Limits, MetadataValue,
};

struct XorShift64(u64);

impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, max: usize) -> usize {
        if max == 0 {
            return 0;
        }
        (self.next() as usize) % max
    }
}

#[test]
fn flv_roundtrip_standard_and_extended_timestamps() {
    let mut mux = FlvMuxer::new(true, true);
    mux.write_on_metadata(&[
        ("duration".to_string(), MetadataValue::Number(12.5)),
        ("width".to_string(), MetadataValue::Number(320.0)),
        ("height".to_string(), MetadataValue::Number(240.0)),
        (
            "encoder".to_string(),
            MetadataValue::String("legacyfmtrs".to_string()),
        ),
    ])
    .unwrap();
    mux.write_avc_tag(0, 0, true, 0, &[0x01, 0x64, 0x00, 0x1E])
        .unwrap();
    mux.write_aac_tag(0, 0, true, &[0x12, 0x10]).unwrap();
    // Extended timestamp > 24-bit max (0x0102_0304 = 16909060 ms)
    mux.write_avc_tag(
        0x0102_0304,
        40,
        false,
        1,
        &[0x00, 0x00, 0x00, 0x02, 0x65, 0x88],
    )
    .unwrap();
    mux.write_aac_tag(0x0102_0310, 1, true, &[0x21, 0x10, 0x05])
        .unwrap();

    let bytes = mux.finish();
    assert_eq!(detect_format(&bytes), Some(ContainerFormat::Flv));

    let flv = flv::parse_flv(&bytes, &Limits::default()).unwrap();
    assert!(flv.header.has_audio);
    assert!(flv.header.has_video);
    assert_eq!(flv.tags.len(), 5);
    assert_eq!(flv.tags[3].timestamp, 0x0102_0304);
    assert_eq!(flv.aac_config, Some((44100, 2)));

    let info = inspect(&bytes).unwrap();
    assert_eq!(info.format, ContainerFormat::Flv);
    assert_eq!(info.tracks.len(), 2);
    assert_eq!(info.tracks[0].codec, "h264");
    assert_eq!(info.tracks[0].width, Some(320));
    assert_eq!(info.tracks[0].height, Some(240));
    assert_eq!(info.tracks[1].codec, "aac");
    assert_eq!(info.tracks[1].sample_rate, Some(44100));
    assert_eq!(info.tracks[1].channels, Some(2));
}

#[test]
fn flv_enhanced_hevc_and_av1_headers() {
    let mut mux = FlvMuxer::new(false, true);
    mux.write_enhanced_video_tag(
        0,
        true,
        EX_PACKET_SEQUENCE_START,
        *b"hvc1",
        None,
        &[1, 2, 3],
    )
    .unwrap();
    mux.write_enhanced_video_tag(
        33,
        false,
        EX_PACKET_CODED_FRAMES,
        *b"hvc1",
        Some(-17),
        &[4, 5],
    )
    .unwrap();
    let bytes = mux.finish();

    let flv = flv::parse_flv(&bytes, &Limits::default()).unwrap();
    let vh0 = flv::parse_video_header(flv.tags[0].data).unwrap();
    assert!(vh0.is_enhanced);
    assert_eq!(vh0.codec.name(), "hevc");
    assert_eq!(vh0.packet_type, Some(EX_PACKET_SEQUENCE_START));

    let vh1 = flv::parse_video_header(flv.tags[1].data).unwrap();
    assert!(vh1.is_enhanced);
    assert_eq!(vh1.composition_time_ms, -17);
    assert_eq!(vh1.payload_offset, 8);

    // Enhanced FLV AV1 (av01) has no CTS even for coded frames.
    let mut av1_mux = FlvMuxer::new(false, true);
    av1_mux
        .write_enhanced_video_tag(
            0,
            true,
            EX_PACKET_SEQUENCE_START,
            *b"av01",
            None,
            &[0x81, 0x04],
        )
        .unwrap();
    av1_mux
        .write_enhanced_video_tag(
            42,
            false,
            flv::EX_PACKET_CODED_FRAMES_X,
            *b"av01",
            None,
            &[0x12, 0x00],
        )
        .unwrap();
    let av1_bytes = av1_mux.finish();
    let av1_flv = flv::parse_flv(&av1_bytes, &Limits::default()).unwrap();
    let av1_vh0 = flv::parse_video_header(av1_flv.tags[0].data).unwrap();
    assert_eq!(av1_vh0.codec.name(), "av1");
    assert_eq!(av1_vh0.codec.fourcc(), Some(*b"av01"));
    assert_eq!(av1_vh0.payload_offset, 5);
    let av1_vh1 = flv::parse_video_header(av1_flv.tags[1].data).unwrap();
    assert_eq!(av1_vh1.packet_type, Some(flv::EX_PACKET_CODED_FRAMES_X));
    assert_eq!(av1_vh1.composition_time_ms, 0);
    assert_eq!(av1_vh1.payload_offset, 5);
}

#[test]
fn flv_amf0_roundtrip_and_prev_tag_size_and_truncation() {
    let entries = vec![
        ("duration".to_string(), MetadataValue::Number(12.5)),
        ("stereo".to_string(), MetadataValue::Bool(true)),
        (
            "encoder".to_string(),
            MetadataValue::String("legacyfmtrs".to_string()),
        ),
        ("empty".to_string(), MetadataValue::Null),
        ("missing".to_string(), MetadataValue::Undefined),
        (
            "tags".to_string(),
            MetadataValue::Array(vec![
                MetadataValue::Number(1.0),
                MetadataValue::String("ok".to_string()),
            ]),
        ),
        (
            "nested".to_string(),
            MetadataValue::Object(vec![("k".to_string(), MetadataValue::Number(42.0))]),
        ),
        (
            "created".to_string(),
            MetadataValue::Date {
                millis: 1_700_000_000_000.0,
                tz_offset: 0,
            },
        ),
    ];

    let mut mux = FlvMuxer::new(true, true);
    mux.write_on_metadata(&entries).unwrap();
    mux.write_avc_tag(0x0200_0001, 0, true, 0, &[1, 2, 3, 4])
        .unwrap();
    let mut bytes = mux.finish();

    let parsed = flv::parse_flv(&bytes, &Limits::default()).unwrap();
    assert_eq!(parsed.metadata, entries);
    assert_eq!(parsed.tags[1].timestamp, 0x0200_0001);

    // Verify FlvTagIter matches parse_flv tag count and timestamps.
    let (_hdr, mut iter) = flv::FlvTagIter::new(&bytes, &Limits::default()).unwrap();
    let iter_tags: Vec<_> = iter.by_ref().map(|r| r.unwrap()).collect();
    assert_eq!(iter_tags.len(), parsed.tags.len());
    assert_eq!(iter_tags[1].timestamp, parsed.tags[1].timestamp);

    // Corrupt final PreviousTagSize.
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    let strict_err = flv::parse_flv(&bytes, &Limits::default());
    assert!(matches!(
        strict_err,
        Err(legacyfmtrs_core::Error::PrevTagSizeMismatch { .. })
    ));
    let lenient = Limits {
        strict_prev_tag_size: false,
        ..Limits::default()
    };
    let lenient_parsed = flv::parse_flv(&bytes, &lenient).unwrap();
    assert!(lenient_parsed
        .warnings
        .iter()
        .any(|w| w.contains("PreviousTagSize mismatch")));

    // Truncate inside the second tag payload.
    let truncated = &bytes[..bytes.len() - 6];
    let trunc_parsed = flv::parse_flv(truncated, &lenient).unwrap();
    assert_eq!(trunc_parsed.tags.len(), 1);
    assert!(trunc_parsed
        .warnings
        .iter()
        .any(|w| w.contains("truncated FLV tag")));
}

#[test]
fn avi_edge_cases_depth_overflow_idx1_and_malformed_headers() {
    // 1. Odd-sized chunk padding alignment & valid idx1
    let mut mux = AviMuxer::new(vec![AviMuxStream::Video {
        fourcc: *b"FMP4",
        width: 32,
        height: 24,
        rate: 25,
        scale: 1,
        bit_count: 24,
    }])
    .unwrap();
    mux.write_chunk(0, &[1, 2, 3], true).unwrap(); // odd length 3 -> pad byte 0
    mux.write_chunk(0, &[4, 5, 6, 7, 8], false).unwrap(); // odd length 5 -> pad byte 0
    let valid = mux.finish().unwrap();
    let parsed_valid = avi::parse_avi(&valid, &Limits::default()).unwrap();
    assert!(parsed_valid.warnings.is_empty());
    assert_eq!(parsed_valid.chunks[1].data, &[4, 5, 6, 7, 8]);

    // 2. RIFF size overflow (u32::MAX) should warn and not panic.
    let mut overflow_riff = valid.clone();
    overflow_riff[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    let parsed_overflow = avi::parse_avi(&overflow_riff, &Limits::default()).unwrap();
    assert!(parsed_overflow
        .warnings
        .iter()
        .any(|w| w.contains("RIFF size exceeds")));

    // 3. Nested LIST recursion depth limit.
    let mut nested = Vec::new();
    nested.extend_from_slice(b"RIFF");
    nested.extend_from_slice(&0u32.to_le_bytes());
    nested.extend_from_slice(b"AVI ");
    let depth_levels = 20usize;
    let mut inner = Vec::new();
    for _ in 0..depth_levels {
        let mut outer = Vec::with_capacity(inner.len() + 12);
        outer.extend_from_slice(b"LIST");
        outer.extend_from_slice(&((inner.len() + 4) as u32).to_le_bytes());
        outer.extend_from_slice(b"junk");
        outer.extend_from_slice(&inner);
        inner = outer;
    }
    nested.extend_from_slice(&inner);
    let riff_sz = (nested.len() - 8) as u32;
    nested[4..8].copy_from_slice(&riff_sz.to_le_bytes());
    let err = avi::parse_avi(&nested, &Limits::default());
    assert!(matches!(
        err,
        Err(legacyfmtrs_core::Error::LimitExceeded(_))
    ));

    // 4. Malformed avih size (< 40) and out-of-bounds idx1 entry.
    let mut bad = Vec::new();
    bad.extend_from_slice(b"RIFF");
    bad.extend_from_slice(&0u32.to_le_bytes());
    bad.extend_from_slice(b"AVI ");
    // LIST hdrl with truncated avih (8 bytes)
    bad.extend_from_slice(b"LIST");
    bad.extend_from_slice(&20u32.to_le_bytes());
    bad.extend_from_slice(b"hdrl");
    bad.extend_from_slice(b"avih");
    bad.extend_from_slice(&8u32.to_le_bytes());
    bad.extend_from_slice(&[0u8; 8]);
    // LIST movi (empty)
    bad.extend_from_slice(b"LIST");
    bad.extend_from_slice(&4u32.to_le_bytes());
    bad.extend_from_slice(b"movi");
    // idx1 with 1 out-of-bounds entry + 3 trailing bytes
    bad.extend_from_slice(b"idx1");
    bad.extend_from_slice(&19u32.to_le_bytes());
    bad.extend_from_slice(b"00dc");
    bad.extend_from_slice(&0x10u32.to_le_bytes());
    bad.extend_from_slice(&0x1000u32.to_le_bytes());
    bad.extend_from_slice(&0x2000u32.to_le_bytes());
    bad.extend_from_slice(&[0xAA, 0xBB, 0xCC]);
    let bad_sz = (bad.len() - 8) as u32;
    bad[4..8].copy_from_slice(&bad_sz.to_le_bytes());
    let parsed_bad = avi::parse_avi(&bad, &Limits::default()).unwrap();
    assert!(parsed_bad
        .warnings
        .iter()
        .any(|w| w.contains("malformed AVI avih")));
    assert!(parsed_bad
        .warnings
        .iter()
        .any(|w| w.contains("trailing 3 bytes in AVI idx1")));
    assert!(parsed_bad
        .warnings
        .iter()
        .any(|w| w.contains("out-of-bounds")));
}

#[test]
fn asf_edge_cases_zero_size_truncated_and_huge_sizes() {
    // 1. 0-size child object must not infinite-loop.
    let mut zero = Vec::new();
    zero.extend_from_slice(&GUID_HEADER.0);
    zero.extend_from_slice(&54u64.to_le_bytes());
    zero.extend_from_slice(&5u32.to_le_bytes());
    zero.extend_from_slice(&[1, 2]);
    zero.extend_from_slice(&asf::GUID_FILE_PROPERTIES.0);
    zero.extend_from_slice(&0u64.to_le_bytes());
    let parsed_zero = asf::parse_asf(&zero, &Limits::default()).unwrap();
    assert!(parsed_zero
        .warnings
        .iter()
        .any(|w| w.contains("object size < 24")));

    // 2. Truncated object header (< 24 bytes remaining).
    let mut trunc = Vec::new();
    trunc.extend_from_slice(&GUID_HEADER.0);
    trunc.extend_from_slice(&40u64.to_le_bytes());
    trunc.extend_from_slice(&1u32.to_le_bytes());
    trunc.extend_from_slice(&[1, 2]);
    trunc.extend_from_slice(&[0xAA; 10]);
    let parsed_trunc = asf::parse_asf(&trunc, &Limits::default()).unwrap();
    assert!(parsed_trunc
        .warnings
        .iter()
        .any(|w| w.contains("truncated ASF object header")));

    // 3. > 4 GiB obj_size must be flagged as truncated (no 32-bit wrap).
    let mut huge = Vec::new();
    huge.extend_from_slice(&GUID_HEADER.0);
    huge.extend_from_slice(&((1u64 << 32) + 60).to_le_bytes());
    huge.extend_from_slice(&2u32.to_le_bytes());
    huge.extend_from_slice(&[1, 2]);
    huge.extend_from_slice(&asf::GUID_FILE_PROPERTIES.0);
    huge.extend_from_slice(&((1u64 << 32) + 24).to_le_bytes());
    let parsed_huge = asf::parse_asf(&huge, &Limits::default()).unwrap();
    assert!(parsed_huge
        .warnings
        .iter()
        .any(|w| w.contains("header size exceeds")));
    assert!(parsed_huge
        .warnings
        .iter()
        .any(|w| w.contains("truncated ASF object")));
}

#[test]
fn nut_edge_cases_malformed_varint_and_bmh_scan() {
    // 1. Varint exceeding 10 bytes.
    let too_long = [0x81u8; 11];
    let mut r = legacyfmtrs_core::io::Reader::new(&too_long);
    assert!(nut::read_v(&mut r).is_err());

    // 2. Varint overflowing u64 (10 bytes all with high payload bits).
    let overflow = [0xFFu8, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F];
    let mut r2 = legacyfmtrs_core::io::Reader::new(&overflow);
    assert!(matches!(
        nut::read_v(&mut r2),
        Err(legacyfmtrs_core::Error::Overflow(_))
    ));

    // 3. Startcode right after noise containing false 'N' bytes and partial startcode bytes.
    let mut buf = Vec::new();
    buf.extend_from_slice(NUT_FILE_ID);
    buf.extend_from_slice(b"NNNNN\xAD\xDB\x69\x4E\x78XYZ");
    buf.extend_from_slice(&MAIN_STARTCODE.to_be_bytes());
    buf.push(8);
    buf.extend_from_slice(&[3, 2, 32, 1, 0, 0, 0, 0]);
    buf.extend_from_slice(b"\x4E\x4D\x7A");
    buf.extend_from_slice(&nut::SYNCPOINT_STARTCODE.to_be_bytes());
    buf.push(0x80); // truncated multi-byte forward_ptr

    let parsed = nut::parse_nut(&buf, &Limits::default()).unwrap();
    assert_eq!(parsed.startcodes.len(), 1);
    assert_eq!(parsed.main_header.as_ref().unwrap().stream_count, 2);
    assert_eq!(parsed.syncpoint_count, 0);
    assert!(parsed
        .warnings
        .iter()
        .any(|w| w.contains("truncated NUT forward_ptr")));
}

#[test]
fn avi_roundtrip_mux_and_demux() {
    let mut mux = AviMuxer::new(vec![
        AviMuxStream::Video {
            fourcc: *b"FMP4",
            width: 320,
            height: 240,
            rate: 25,
            scale: 1,
            bit_count: 24,
        },
        AviMuxStream::Audio {
            format_tag: 0x0001,
            channels: 2,
            sample_rate: 44100,
            avg_bytes_per_sec: 176400,
            block_align: 4,
            bits_per_sample: 16,
        },
    ])
    .unwrap();

    mux.write_chunk(0, &[0xAA, 0xBB, 0xCC], true).unwrap(); // odd length tests RIFF padding
    mux.write_chunk(1, &[0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08], true)
        .unwrap();
    mux.write_chunk(0, &[0xDD, 0xEE], false).unwrap();

    let bytes = mux.finish().unwrap();
    assert_eq!(detect_format(&bytes), Some(ContainerFormat::Avi));

    let avi = avi::parse_avi(&bytes, &Limits::default()).unwrap();
    assert_eq!(avi.streams.len(), 2);
    assert_eq!(avi.chunks.len(), 3);
    assert_eq!(avi.index.len(), 3);
    assert_eq!(avi.chunks[0].data, &[0xAA, 0xBB, 0xCC]);

    let info = inspect(&bytes).unwrap();
    assert_eq!(info.format, ContainerFormat::Avi);
    assert_eq!(info.tracks.len(), 2);
    assert_eq!(info.tracks[0].width, Some(320));
    assert_eq!(info.tracks[0].height, Some(240));
    assert_eq!(info.tracks[1].sample_rate, Some(44100));
    assert_eq!(info.tracks[1].channels, Some(2));
    assert_eq!(info.keyframe_count, 1);
}

#[test]
fn asf_minimal_header_parse() {
    let mut buf = Vec::new();
    buf.extend_from_slice(&GUID_HEADER.0);
    buf.extend_from_slice(&30u64.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.push(1);
    buf.push(2);
    assert_eq!(detect_format(&buf), Some(ContainerFormat::Asf));
    let parsed = asf::parse_asf(&buf, &Limits::default()).unwrap();
    assert_eq!(parsed.header_size, 30);
    assert_eq!(parsed.header_object_count, 0);
}

#[test]
fn nut_header_scan() {
    let mut buf = Vec::new();
    buf.extend_from_slice(NUT_FILE_ID);
    // Main header startcode + forward_ptr + minimal body
    buf.extend_from_slice(&MAIN_STARTCODE.to_be_bytes());
    buf.push(8); // forward_ptr = 8
    buf.push(3); // version
    buf.push(1); // stream_count
    buf.push(32); // max_distance
    buf.push(1); // time_base_count
    buf.extend_from_slice(&[0u8; 4]); // checksum
                                      // Stream startcode + forward_ptr
    buf.extend_from_slice(&STREAM_STARTCODE.to_be_bytes());
    buf.push(4);
    buf.extend_from_slice(&[0u8; 4]);

    assert_eq!(detect_format(&buf), Some(ContainerFormat::Nut));
    let parsed = nut::parse_nut(&buf, &Limits::default()).unwrap();
    assert!(parsed.has_file_id);
    assert_eq!(parsed.main_header.as_ref().unwrap().version, 3);
    assert_eq!(parsed.main_header.as_ref().unwrap().stream_count, 1);
    assert_eq!(parsed.startcodes.len(), 2);
}

#[test]
fn fuzz_hardening_25000_plus_iterations() {
    let mut rng = XorShift64(0x9E37_79B9_7F4A_7C15);

    // Seed valid headers for mutation fuzzing.
    let mut flv_mux = FlvMuxer::new(true, true);
    let _ = flv_mux.write_on_metadata(&[("duration".to_string(), MetadataValue::Number(1.0))]);
    let _ = flv_mux.write_avc_tag(0, 0, true, 0, &[1, 2, 3, 4]);
    let _ = flv_mux.write_aac_tag(0, 0, true, &[0x12, 0x10]);
    let flv_seed = flv_mux.finish();

    let mut avi_mux = AviMuxer::new(vec![AviMuxStream::Video {
        fourcc: *b"FMP4",
        width: 16,
        height: 16,
        rate: 25,
        scale: 1,
        bit_count: 24,
    }])
    .unwrap();
    let _ = avi_mux.write_chunk(0, &[1, 2, 3], true);
    let avi_seed = avi_mux.finish().unwrap();

    let mut asf_seed = Vec::new();
    asf_seed.extend_from_slice(&GUID_HEADER.0);
    asf_seed.extend_from_slice(&60u64.to_le_bytes());
    asf_seed.extend_from_slice(&1u32.to_le_bytes());
    asf_seed.extend_from_slice(&[1, 2]);
    asf_seed.extend_from_slice(&asf::GUID_FILE_PROPERTIES.0);
    asf_seed.extend_from_slice(&24u64.to_le_bytes());

    let mut nut_seed = Vec::new();
    nut_seed.extend_from_slice(NUT_FILE_ID);
    nut_seed.extend_from_slice(&MAIN_STARTCODE.to_be_bytes());
    nut_seed.push(8);
    nut_seed.extend_from_slice(&[3, 1, 32, 1, 0, 0, 0, 0]);

    let seeds = [flv_seed, avi_seed, asf_seed, nut_seed];
    let strict_limits = Limits {
        max_packets: 128,
        max_streams: 16,
        max_depth: 8,
        max_entries: 128,
        max_objects: 128,
        max_blob_bytes: 1024,
        strict_prev_tag_size: false,
    };

    let iterations = 40_000usize;
    for i in 0..iterations {
        let mode = i % 5;
        let mut buf = if mode < 4 {
            seeds[mode].clone()
        } else {
            let len = rng.next_usize(160);
            let mut b = vec![0u8; len];
            for byte in &mut b {
                *byte = (rng.next() & 0xFF) as u8;
            }
            b
        };

        // Apply truncations and bit-flips.
        let ops = 1 + rng.next_usize(6);
        for _ in 0..ops {
            if buf.is_empty() {
                break;
            }
            match rng.next_usize(4) {
                0 => {
                    let idx = rng.next_usize(buf.len());
                    buf[idx] ^= (rng.next() & 0xFF) as u8;
                }
                1 => {
                    let idx = rng.next_usize(buf.len());
                    buf[idx] = 0xFF;
                }
                2 => {
                    let idx = rng.next_usize(buf.len());
                    buf[idx] = 0x00;
                }
                _ => {
                    let new_len = rng.next_usize(buf.len());
                    buf.truncate(new_len);
                }
            }
        }

        // Must never panic or hang across any parser or auto-detect entry point.
        let _ = inspect_with_limits(&buf, &strict_limits);
        let _ = flv::parse_flv(&buf, &strict_limits);
        let _ = avi::parse_avi(&buf, &strict_limits);
        let _ = asf::parse_asf(&buf, &strict_limits);
        let _ = nut::parse_nut(&buf, &strict_limits);
    }
}
