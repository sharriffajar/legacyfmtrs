//! ASF / WMV GUID-based header parser.

use crate::avi::{parse_bitmap_info_header, parse_wave_format_ex, BitmapInfoHeader, WaveFormatEx};
use crate::error::{Error, Result};
use crate::io::{fourcc_to_string, Reader};
use crate::types::{ContainerFormat, ContainerInfo, Limits, MetadataValue, StreamKind, TrackInfo};

/// Microsoft mixed-endian 128-bit GUID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    pub fn format_canonical(&self) -> String {
        let b = &self.0;
        let d1 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let d2 = u16::from_le_bytes([b[4], b[5]]);
        let d3 = u16::from_le_bytes([b[6], b[7]]);
        format!(
            "{d1:08X}-{d2:04X}-{d3:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
            b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
        )
    }
}

// ASF_Header_Object: 75B22630-668E-11CF-A6D9-00AA0062CE6C
pub const GUID_HEADER: Guid = Guid([
    0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
]);

// ASF_Data_Object: 75B22636-668E-11CF-A6D9-00AA0062CE6C
pub const GUID_DATA: Guid = Guid([
    0x36, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
]);

// ASF_File_Properties_Object: 8CABDCA1-A947-11CF-8EE4-00C00C205365
pub const GUID_FILE_PROPERTIES: Guid = Guid([
    0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65,
]);

// ASF_Stream_Properties_Object: B7DC0791-A9B7-11CF-8EE6-00C00C205365
pub const GUID_STREAM_PROPERTIES: Guid = Guid([
    0x91, 0x07, 0xDC, 0xB7, 0xB7, 0xA9, 0xCF, 0x11, 0x8E, 0xE6, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65,
]);

// ASF_Content_Description_Object: 75B22633-668E-11CF-A6D9-00AA0062CE6C
pub const GUID_CONTENT_DESCRIPTION: Guid = Guid([
    0x33, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
]);

// ASF_Codec_List_Object: 86D15240-311D-11D0-A3A4-00A0C90348F6
pub const GUID_CODEC_LIST: Guid = Guid([
    0x40, 0x52, 0xD1, 0x86, 0x1D, 0x31, 0xD0, 0x11, 0xA3, 0xA4, 0x00, 0xA0, 0xC9, 0x03, 0x48, 0xF6,
]);

// ASF_Audio_Media: F8699E40-5B4D-11CF-A8FD-00805F5C442B
pub const GUID_AUDIO_MEDIA: Guid = Guid([
    0x40, 0x9E, 0x69, 0xF8, 0x4D, 0x5B, 0xCF, 0x11, 0xA8, 0xFD, 0x00, 0x80, 0x5F, 0x5C, 0x44, 0x2B,
]);

// ASF_Video_Media: BC19EFC0-5B4D-11CF-A8FD-00805F5C442B
pub const GUID_VIDEO_MEDIA: Guid = Guid([
    0xC0, 0xEF, 0x19, 0xBC, 0x4D, 0x5B, 0xCF, 0x11, 0xA8, 0xFD, 0x00, 0x80, 0x5F, 0x5C, 0x44, 0x2B,
]);

/// Parsed ASF File Properties Object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsfFileProperties {
    pub file_id: Guid,
    pub file_size: u64,
    pub creation_date: u64,
    pub data_packets_count: u64,
    pub play_duration_100ns: u64,
    pub send_duration_100ns: u64,
    pub preroll_ms: u64,
    pub flags: u32,
    pub min_packet_size: u32,
    pub max_packet_size: u32,
    pub max_bitrate: u32,
}

/// Parsed ASF Stream Properties format details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AsfStreamFormat {
    Video(BitmapInfoHeader),
    Audio(WaveFormatEx),
    Other,
}

/// Parsed ASF Stream Properties Object.
#[derive(Debug, Clone)]
pub struct AsfStreamProperties {
    pub stream_number: u8,
    pub encrypted: bool,
    pub stream_type: Guid,
    pub time_offset_100ns: u64,
    pub format: AsfStreamFormat,
}

/// Parsed ASF Codec List entry.
#[derive(Debug, Clone)]
pub struct AsfCodecEntry {
    pub codec_type: u16,
    pub name: String,
    pub description: String,
}

/// Complete parsed ASF header summary.
#[derive(Debug, Clone)]
pub struct AsfFile {
    pub header_size: u64,
    pub header_object_count: u32,
    pub file_properties: Option<AsfFileProperties>,
    pub streams: Vec<AsfStreamProperties>,
    pub codecs: Vec<AsfCodecEntry>,
    pub metadata: Vec<(String, MetadataValue)>,
    pub data_packets_count: u64,
    pub warnings: Vec<String>,
}

/// Returns true if `data` starts with the ASF Header Object GUID.
pub fn probe(data: &[u8]) -> bool {
    data.len() >= 16 && data[0..16] == GUID_HEADER.0
}

fn decode_utf16le(bytes: &[u8]) -> String {
    let mut u16s = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let code = u16::from_le_bytes([pair[0], pair[1]]);
        if code == 0 {
            break;
        }
        u16s.push(code);
    }
    String::from_utf16_lossy(&u16s)
}

/// Parses an ASF/WMV header object and reports top-level Data Object info.
pub fn parse_asf(data: &[u8], limits: &Limits) -> Result<AsfFile> {
    if !probe(data) {
        return Err(Error::InvalidSignature("expected ASF Header Object GUID"));
    }
    let mut r = Reader::new(data);
    let _hdr_guid = r.read_guid("asf header guid")?;
    let header_size = r.read_u64_le("asf header size")?;
    if header_size < 30 {
        return Err(Error::Malformed("ASF header size < 30"));
    }
    let header_object_count = r.read_u32_le("asf header object count")?;
    let _reserved1 = r.read_u8("asf reserved1")?;
    let _reserved2 = r.read_u8("asf reserved2")?;

    let mut asf = AsfFile {
        header_size,
        header_object_count,
        file_properties: None,
        streams: Vec::new(),
        codecs: Vec::new(),
        metadata: Vec::new(),
        data_packets_count: 0,
        warnings: Vec::new(),
    };

    let header_end = header_size.min(data.len() as u64) as usize;
    if header_size > data.len() as u64 {
        asf.warnings
            .push("ASF header size exceeds file length".to_string());
    }

    let mut child_r = Reader::new(&data[30..header_end]);
    let max_objs = header_object_count.min(limits.max_objects as u32);
    for _ in 0..max_objs {
        if child_r.remaining() == 0 {
            break;
        }
        if child_r.remaining() < 24 {
            asf.warnings.push(format!(
                "truncated ASF object header: {} bytes remaining",
                child_r.remaining()
            ));
            break;
        }
        let guid = Guid(child_r.read_guid("asf object guid")?);
        let obj_size = child_r.read_u64_le("asf object size")?;
        if obj_size < 24 {
            asf.warnings
                .push("ASF child object size < 24; stopping header scan".to_string());
            break;
        }
        let payload_size = obj_size - 24;
        let clamped = payload_size.min(child_r.remaining() as u64) as usize;
        let payload = child_r.read_bytes(clamped, "asf object payload")?;

        if guid == GUID_FILE_PROPERTIES {
            parse_file_properties(payload, &mut asf)?;
        } else if guid == GUID_STREAM_PROPERTIES {
            if asf.streams.len() >= limits.max_streams {
                return Err(Error::LimitExceeded("ASF max_streams exceeded"));
            }
            if let Ok(sp) = parse_stream_properties(payload, limits) {
                asf.streams.push(sp);
            }
        } else if guid == GUID_CONTENT_DESCRIPTION {
            parse_content_description(payload, &mut asf);
        } else if guid == GUID_CODEC_LIST {
            parse_codec_list(payload, limits, &mut asf);
        }

        if (clamped as u64) < payload_size {
            asf.warnings
                .push(format!("truncated ASF object {}", guid.format_canonical()));
            break;
        }
    }

    // Peek at Data Object immediately following header if present.
    if let Some(data_peek_end) = header_end.checked_add(50) {
        if data_peek_end <= data.len() && data[header_end..header_end + 16] == GUID_DATA.0 {
            let mut dr = Reader::new(&data[header_end + 40..header_end + 48]);
            if let Ok(pkts) = dr.read_u64_le("asf data packets count") {
                if pkts > 0 {
                    asf.data_packets_count = pkts;
                }
            }
        }
    }

    Ok(asf)
}

fn parse_file_properties(payload: &[u8], asf: &mut AsfFile) -> Result<()> {
    if payload.len() < 80 {
        return Ok(());
    }
    let mut r = Reader::new(payload);
    let fp = AsfFileProperties {
        file_id: Guid(r.read_guid("asf file_id")?),
        file_size: r.read_u64_le("asf file_size")?,
        creation_date: r.read_u64_le("asf creation_date")?,
        data_packets_count: r.read_u64_le("asf data_packets_count")?,
        play_duration_100ns: r.read_u64_le("asf play_duration")?,
        send_duration_100ns: r.read_u64_le("asf send_duration")?,
        preroll_ms: r.read_u64_le("asf preroll")?,
        flags: r.read_u32_le("asf file flags")?,
        min_packet_size: r.read_u32_le("asf min_packet_size")?,
        max_packet_size: r.read_u32_le("asf max_packet_size")?,
        max_bitrate: r.read_u32_le("asf max_bitrate")?,
    };
    asf.data_packets_count = fp.data_packets_count;
    asf.file_properties = Some(fp);
    Ok(())
}

fn parse_stream_properties(payload: &[u8], limits: &Limits) -> Result<AsfStreamProperties> {
    let mut r = Reader::new(payload);
    let stream_type = Guid(r.read_guid("asf stream_type")?);
    let _ec_type = r.read_guid("asf ec_type")?;
    let time_offset_100ns = r.read_u64_le("asf time_offset")?;
    let ts_len = r.read_u32_le("asf type_specific_len")? as usize;
    let _ec_len = r.read_u32_le("asf ec_len")? as usize;
    let flags = r.read_u16_le("asf stream flags")?;
    let _reserved = r.read_u32_le("asf stream reserved")?;

    let stream_number = (flags & 0x7F) as u8;
    let encrypted = (flags & 0x8000) != 0;

    let ts_clamped = ts_len.min(r.remaining()).min(limits.max_blob_bytes);
    let ts_data = r.read_bytes(ts_clamped, "asf type_specific_data")?;

    let format = if stream_type == GUID_VIDEO_MEDIA && ts_data.len() >= 11 + 40 {
        // ASF Video Media has 11 bytes (encoded width, height, flags, format data size) before BITMAPINFOHEADER.
        match parse_bitmap_info_header(&ts_data[11..]) {
            Ok(bih) => AsfStreamFormat::Video(bih),
            Err(_) => AsfStreamFormat::Other,
        }
    } else if stream_type == GUID_AUDIO_MEDIA && ts_data.len() >= 16 {
        match parse_wave_format_ex(ts_data, limits.max_blob_bytes) {
            Ok(wf) => AsfStreamFormat::Audio(wf),
            Err(_) => AsfStreamFormat::Other,
        }
    } else {
        AsfStreamFormat::Other
    };

    Ok(AsfStreamProperties {
        stream_number,
        encrypted,
        stream_type,
        time_offset_100ns,
        format,
    })
}

fn parse_content_description(payload: &[u8], asf: &mut AsfFile) {
    if payload.len() < 10 {
        return;
    }
    let mut r = Reader::new(payload);
    let lens = [
        (
            "title",
            r.read_u16_le("asf title len").unwrap_or(0) as usize,
        ),
        (
            "author",
            r.read_u16_le("asf author len").unwrap_or(0) as usize,
        ),
        (
            "copyright",
            r.read_u16_le("asf copyright len").unwrap_or(0) as usize,
        ),
        (
            "description",
            r.read_u16_le("asf description len").unwrap_or(0) as usize,
        ),
        (
            "rating",
            r.read_u16_le("asf rating len").unwrap_or(0) as usize,
        ),
    ];
    for (key, len) in lens {
        if len == 0 || r.remaining() < len {
            break;
        }
        if let Ok(raw) = r.read_bytes(len, "asf content string") {
            let text = decode_utf16le(raw);
            if !text.is_empty() {
                asf.metadata
                    .push((key.to_string(), MetadataValue::String(text)));
            }
        }
    }
}

fn parse_codec_list(payload: &[u8], limits: &Limits, asf: &mut AsfFile) {
    if payload.len() < 20 {
        return;
    }
    let mut r = Reader::new(payload);
    let _reserved = r.read_guid("asf codec list reserved");
    let count = match r.read_u32_le("asf codec count") {
        Ok(c) => (c as usize).min(limits.max_entries),
        Err(_) => return,
    };
    for _ in 0..count {
        let Ok(codec_type) = r.read_u16_le("asf codec type") else {
            break;
        };
        let Ok(name_chars) = r.read_u16_le("asf codec name len") else {
            break;
        };
        let name_bytes = (name_chars as usize).saturating_mul(2);
        let Ok(name_raw) = r.read_bytes(name_bytes, "asf codec name") else {
            break;
        };
        let Ok(desc_chars) = r.read_u16_le("asf codec desc len") else {
            break;
        };
        let desc_bytes = (desc_chars as usize).saturating_mul(2);
        let Ok(desc_raw) = r.read_bytes(desc_bytes, "asf codec desc") else {
            break;
        };
        let Ok(info_len) = r.read_u16_le("asf codec info len") else {
            break;
        };
        if r.skip(info_len as usize, "asf codec info").is_err() {
            break;
        }
        asf.codecs.push(AsfCodecEntry {
            codec_type,
            name: decode_utf16le(name_raw),
            description: decode_utf16le(desc_raw),
        });
    }
}

fn audio_codec_from_tag(tag: u16) -> String {
    match tag {
        0x0001 => "pcm_s16le".to_string(),
        0x0050 => "mp2".to_string(),
        0x0055 => "mp3".to_string(),
        0x0160 => "wmav1".to_string(),
        0x0161 => "wmav2".to_string(),
        0x0162 => "wmapro".to_string(),
        0x0163 => "wmalossless".to_string(),
        other => format!("wav_0x{other:04x}"),
    }
}

/// Converts a parsed `AsfFile` into the unified `ContainerInfo` summary.
pub fn to_container_info(asf: &AsfFile, file_size: usize) -> ContainerInfo {
    let mut tracks = Vec::with_capacity(asf.streams.len());
    for s in &asf.streams {
        let kind = if s.stream_type == GUID_VIDEO_MEDIA {
            StreamKind::Video
        } else if s.stream_type == GUID_AUDIO_MEDIA {
            StreamKind::Audio
        } else {
            StreamKind::Unknown
        };
        let (codec, fourcc, width, height, sample_rate, channels, bits_per_sample, bitrate) =
            match &s.format {
                AsfStreamFormat::Video(bih) => (
                    fourcc_to_string(bih.compression).to_ascii_lowercase(),
                    Some(bih.compression),
                    Some(bih.width.unsigned_abs()),
                    Some(bih.height.unsigned_abs()),
                    None,
                    None,
                    Some(bih.bit_count),
                    None,
                ),
                AsfStreamFormat::Audio(wf) => (
                    audio_codec_from_tag(wf.format_tag),
                    None,
                    None,
                    None,
                    Some(wf.samples_per_sec),
                    Some(wf.channels),
                    Some(wf.bits_per_sample),
                    Some(wf.avg_bytes_per_sec.saturating_mul(8)),
                ),
                AsfStreamFormat::Other => (
                    "unknown".to_string(),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                ),
            };
        tracks.push(TrackInfo {
            index: u32::from(s.stream_number),
            kind,
            codec,
            fourcc,
            width,
            height,
            sample_rate,
            channels,
            bits_per_sample,
            frame_rate: None,
            bitrate,
        });
    }

    let duration_ms = asf.file_properties.as_ref().and_then(|fp| {
        if fp.play_duration_100ns == 0 {
            return None;
        }
        let raw_ms = fp.play_duration_100ns as f64 / 10_000.0;
        let adjusted = (raw_ms - fp.preroll_ms as f64).max(0.0);
        Some(adjusted)
    });

    ContainerInfo {
        format: ContainerFormat::Asf,
        file_size,
        duration_ms,
        tracks,
        packet_count: asf.data_packets_count,
        keyframe_count: 0,
        metadata: asf.metadata.clone(),
        warnings: asf.warnings.clone(),
    }
}
