//! FLV (Flash Video) demuxer and muxer with Enhanced FLV and AMF0 `onMetaData` support.

use crate::error::{Error, Result};
use crate::io::{fourcc_to_string, Reader, Writer};
use crate::types::{ContainerFormat, ContainerInfo, Limits, MetadataValue, StreamKind, TrackInfo};

pub const FLV_SIGNATURE: [u8; 3] = *b"FLV";
pub const FLV_FLAG_AUDIO: u8 = 0x04;
pub const FLV_FLAG_VIDEO: u8 = 0x01;

pub const TAG_AUDIO: u8 = 8;
pub const TAG_VIDEO: u8 = 9;
pub const TAG_SCRIPT: u8 = 18;

// Enhanced FLV video packet types.
pub const EX_PACKET_SEQUENCE_START: u8 = 0;
pub const EX_PACKET_CODED_FRAMES: u8 = 1;
pub const EX_PACKET_SEQUENCE_END: u8 = 2;
pub const EX_PACKET_CODED_FRAMES_X: u8 = 3;
pub const EX_PACKET_METADATA: u8 = 4;
pub const EX_PACKET_MPEG2TS_SEQUENCE_START: u8 = 5;

/// Parsed 9-byte FLV file header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlvHeader {
    pub version: u8,
    pub has_audio: bool,
    pub has_video: bool,
    pub data_offset: u32,
}

/// FLV video frame type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoFrameType {
    KeyFrame,
    InterFrame,
    DisposableInterFrame,
    GeneratedKeyFrame,
    VideoInfoOrCommand,
    Unknown(u8),
}

impl VideoFrameType {
    pub fn from_raw(v: u8) -> Self {
        match v {
            1 => Self::KeyFrame,
            2 => Self::InterFrame,
            3 => Self::DisposableInterFrame,
            4 => Self::GeneratedKeyFrame,
            5 => Self::VideoInfoOrCommand,
            other => Self::Unknown(other),
        }
    }

    pub fn to_raw(self) -> u8 {
        match self {
            Self::KeyFrame => 1,
            Self::InterFrame => 2,
            Self::DisposableInterFrame => 3,
            Self::GeneratedKeyFrame => 4,
            Self::VideoInfoOrCommand => 5,
            Self::Unknown(v) => v & 0x07,
        }
    }

    pub fn is_keyframe(self) -> bool {
        matches!(self, Self::KeyFrame | Self::GeneratedKeyFrame)
    }
}

/// FLV video codec identifier (legacy CodecID or Enhanced FLV FourCC).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlvVideoCodec {
    H263,
    ScreenVideo,
    Vp6,
    Vp6Alpha,
    ScreenVideo2,
    Avc,
    Enhanced(u8, [u8; 4]),
    Other(u8),
}

impl FlvVideoCodec {
    pub fn name(&self) -> String {
        match self {
            Self::H263 => "h263".to_string(),
            Self::ScreenVideo => "flashsv".to_string(),
            Self::Vp6 => "vp6f".to_string(),
            Self::Vp6Alpha => "vp6a".to_string(),
            Self::ScreenVideo2 => "flashsv2".to_string(),
            Self::Avc => "h264".to_string(),
            Self::Enhanced(_, fcc) => match fcc {
                b"hvc1" => "hevc".to_string(),
                b"av01" => "av1".to_string(),
                b"vp09" => "vp9".to_string(),
                b"avc1" => "h264".to_string(),
                b"vvc1" => "vvc".to_string(),
                _ => fourcc_to_string(*fcc),
            },
            Self::Other(id) => format!("flv_video_{id}"),
        }
    }

    pub fn fourcc(&self) -> Option<[u8; 4]> {
        match self {
            Self::Avc => Some(*b"avc1"),
            Self::Enhanced(_, fcc) => Some(*fcc),
            _ => None,
        }
    }
}

/// Parsed FLV video tag header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlvVideoHeader {
    pub is_enhanced: bool,
    pub frame_type: VideoFrameType,
    pub codec: FlvVideoCodec,
    /// For AVC: 0=sequence header, 1=NALU, 2=end of sequence.
    /// For Enhanced FLV: PacketType (0..=5).
    pub packet_type: Option<u8>,
    /// Signed 24-bit composition time offset (PTS - DTS) in milliseconds.
    pub composition_time_ms: i32,
    /// Byte offset inside the tag data where the elementary payload begins.
    pub payload_offset: usize,
}

/// FLV audio codec identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlvAudioCodec {
    PcmBe,
    Adpcm,
    Mp3,
    PcmLe,
    Nellymoser16k,
    Nellymoser8k,
    Nellymoser,
    G711Alaw,
    G711Mulaw,
    Aac,
    Speex,
    Mp3_8k,
    Other(u8),
}

impl FlvAudioCodec {
    pub fn from_raw(id: u8) -> Self {
        match id {
            0 => Self::PcmBe,
            1 => Self::Adpcm,
            2 => Self::Mp3,
            3 => Self::PcmLe,
            4 => Self::Nellymoser16k,
            5 => Self::Nellymoser8k,
            6 => Self::Nellymoser,
            7 => Self::G711Alaw,
            8 => Self::G711Mulaw,
            10 => Self::Aac,
            11 => Self::Speex,
            14 => Self::Mp3_8k,
            other => Self::Other(other),
        }
    }

    pub fn to_raw(self) -> u8 {
        match self {
            Self::PcmBe => 0,
            Self::Adpcm => 1,
            Self::Mp3 => 2,
            Self::PcmLe => 3,
            Self::Nellymoser16k => 4,
            Self::Nellymoser8k => 5,
            Self::Nellymoser => 6,
            Self::G711Alaw => 7,
            Self::G711Mulaw => 8,
            Self::Aac => 10,
            Self::Speex => 11,
            Self::Mp3_8k => 14,
            Self::Other(id) => id & 0x0F,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::PcmBe => "pcm_s16be",
            Self::Adpcm => "adpcm_swf",
            Self::Mp3 | Self::Mp3_8k => "mp3",
            Self::PcmLe => "pcm_s16le",
            Self::Nellymoser16k | Self::Nellymoser8k | Self::Nellymoser => "nellymoser",
            Self::G711Alaw => "pcm_alaw",
            Self::G711Mulaw => "pcm_mulaw",
            Self::Aac => "aac",
            Self::Speex => "speex",
            Self::Other(_) => "unknown_audio",
        }
    }
}

/// Parsed FLV audio tag header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlvAudioHeader {
    pub codec: FlvAudioCodec,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    pub channels: u16,
    /// For AAC: 0=sequence header (AudioSpecificConfig), 1=raw AAC frame.
    pub aac_packet_type: Option<u8>,
    pub payload_offset: usize,
}

/// Parsed FLV tag referencing the input slice.
#[derive(Debug, Clone)]
pub struct FlvTag<'a> {
    pub tag_type: u8,
    pub data_size: u32,
    /// Full 32-bit timestamp combining lower 24 bits and `TimestampExtended`.
    pub timestamp: u32,
    pub stream_id: u32,
    /// Offset of the tag header in the file.
    pub offset: usize,
    pub data: &'a [u8],
}

/// Complete demuxed FLV file view.
#[derive(Debug, Clone)]
pub struct FlvFile<'a> {
    pub header: FlvHeader,
    pub tags: Vec<FlvTag<'a>>,
    pub metadata: Vec<(String, MetadataValue)>,
    pub video_header_sample: Option<FlvVideoHeader>,
    pub audio_header_sample: Option<FlvAudioHeader>,
    pub aac_config: Option<(u32, u16)>,
    pub warnings: Vec<String>,
}

/// Returns true if `data` begins with a plausible FLV header.
pub fn probe(data: &[u8]) -> bool {
    if data.len() < 9 {
        return false;
    }
    data[0..3] == FLV_SIGNATURE
        && data[3] == 1
        && (data[4] & !0x05) == 0
        && u32::from_be_bytes([data[5], data[6], data[7], data[8]]) >= 9
}

/// Parses an FLV video tag header from raw tag payload bytes.
pub fn parse_video_header(data: &[u8]) -> Result<FlvVideoHeader> {
    if data.is_empty() {
        return Err(Error::Truncated {
            context: "flv video header",
            needed: 1,
            available: 0,
        });
    }
    let first = data[0];
    let is_enhanced = (first & 0x80) != 0;
    if is_enhanced {
        if data.len() < 5 {
            return Err(Error::Truncated {
                context: "enhanced flv video header",
                needed: 5,
                available: data.len(),
            });
        }
        let frame_type = VideoFrameType::from_raw((first >> 4) & 0x07);
        let packet_type = first & 0x0F;
        let fourcc = [data[1], data[2], data[3], data[4]];
        let mut payload_offset = 5;
        let mut cts = 0i32;

        if packet_type == EX_PACKET_CODED_FRAMES
            && (&fourcc == b"hvc1" || &fourcc == b"avc1" || &fourcc == b"vvc1")
        {
            if data.len() < 8 {
                return Err(Error::Truncated {
                    context: "enhanced flv composition time",
                    needed: 8,
                    available: data.len(),
                });
            }
            let mut r = Reader::new(&data[5..8]);
            cts = r.read_i24_be("enhanced flv cts")?;
            payload_offset = 8;
        }

        Ok(FlvVideoHeader {
            is_enhanced: true,
            frame_type,
            codec: FlvVideoCodec::Enhanced(packet_type, fourcc),
            packet_type: Some(packet_type),
            composition_time_ms: cts,
            payload_offset,
        })
    } else {
        let frame_type = VideoFrameType::from_raw((first >> 4) & 0x0F);
        let codec_id = first & 0x0F;
        let codec = match codec_id {
            2 => FlvVideoCodec::H263,
            3 => FlvVideoCodec::ScreenVideo,
            4 => FlvVideoCodec::Vp6,
            5 => FlvVideoCodec::Vp6Alpha,
            6 => FlvVideoCodec::ScreenVideo2,
            7 => FlvVideoCodec::Avc,
            other => FlvVideoCodec::Other(other),
        };
        if matches!(codec, FlvVideoCodec::Avc) {
            if data.len() < 5 {
                return Err(Error::Truncated {
                    context: "flv avc header",
                    needed: 5,
                    available: data.len(),
                });
            }
            let packet_type = data[1];
            let mut r = Reader::new(&data[2..5]);
            let cts = r.read_i24_be("flv avc cts")?;
            Ok(FlvVideoHeader {
                is_enhanced: false,
                frame_type,
                codec,
                packet_type: Some(packet_type),
                composition_time_ms: cts,
                payload_offset: 5,
            })
        } else {
            Ok(FlvVideoHeader {
                is_enhanced: false,
                frame_type,
                codec,
                packet_type: None,
                composition_time_ms: 0,
                payload_offset: 1,
            })
        }
    }
}

/// Parses an FLV audio tag header from raw tag payload bytes.
pub fn parse_audio_header(data: &[u8]) -> Result<FlvAudioHeader> {
    if data.is_empty() {
        return Err(Error::Truncated {
            context: "flv audio header",
            needed: 1,
            available: 0,
        });
    }
    let first = data[0];
    let codec = FlvAudioCodec::from_raw((first >> 4) & 0x0F);
    let sample_rate = match (first >> 2) & 0x03 {
        0 => 5512,
        1 => 11025,
        2 => 22050,
        _ => 44100,
    };
    let bits_per_sample = if (first & 0x02) != 0 { 16 } else { 8 };
    let channels = if (first & 0x01) != 0 { 2 } else { 1 };

    if matches!(codec, FlvAudioCodec::Aac) {
        if data.len() < 2 {
            return Err(Error::Truncated {
                context: "flv aac header",
                needed: 2,
                available: data.len(),
            });
        }
        Ok(FlvAudioHeader {
            codec,
            sample_rate,
            bits_per_sample,
            channels,
            aac_packet_type: Some(data[1]),
            payload_offset: 2,
        })
    } else {
        Ok(FlvAudioHeader {
            codec,
            sample_rate,
            bits_per_sample,
            channels,
            aac_packet_type: None,
            payload_offset: 1,
        })
    }
}

/// Minimal AudioSpecificConfig parser for AAC sample rate and channel count.
pub fn parse_aac_audio_specific_config(data: &[u8]) -> Option<(u32, u16)> {
    const FREQ_TABLE: [u32; 13] = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    if data.len() < 2 {
        return None;
    }
    let b0 = data[0];
    let b1 = data[1];
    let mut freq_idx = ((b0 & 0x07) << 1) | ((b1 & 0x80) >> 7);
    let mut obj_type = (b0 >> 3) & 0x1F;
    let mut bit_pos = 9usize;
    if obj_type == 31 {
        if data.len() < 3 {
            return None;
        }
        obj_type = 32 + (((b0 & 0x07) << 3) | ((b1 & 0xE0) >> 5));
        let _ = obj_type;
        let b2 = data[2];
        freq_idx = ((b1 & 0x1E) >> 1) & 0x0F;
        bit_pos = 15;
        let _ = b2;
    }
    let sample_rate = if freq_idx == 15 {
        if data.len() * 8 < bit_pos + 24 + 4 {
            return None;
        }
        let mut sr = 0u32;
        for i in 0..24 {
            let bp = bit_pos + i;
            let bit = (data[bp / 8] >> (7 - (bp % 8))) & 1;
            sr = (sr << 1) | u32::from(bit);
        }
        bit_pos += 24;
        sr
    } else {
        *FREQ_TABLE.get(freq_idx as usize)?
    };
    if data.len() * 8 < bit_pos + 4 {
        return None;
    }
    let mut ch_cfg = 0u16;
    for i in 0..4 {
        let bp = bit_pos + i;
        let bit = (data[bp / 8] >> (7 - (bp % 8))) & 1;
        ch_cfg = (ch_cfg << 1) | u16::from(bit);
    }
    let channels = match ch_cfg {
        7 => 8,
        other => other,
    };
    Some((sample_rate, channels))
}

/// Zero-allocation iterator over FLV tags following the header and `PreviousTagSize0`.
pub struct FlvTagIter<'a> {
    r: Reader<'a>,
    strict_prev_tag_size: bool,
    done: bool,
    warnings: Vec<String>,
}

impl<'a> FlvTagIter<'a> {
    /// Creates a tag iterator positioned at the first FLV tag after the header and `PreviousTagSize0`.
    pub fn new(data: &'a [u8], limits: &Limits) -> Result<(FlvHeader, Self)> {
        let mut r = Reader::new(data);
        let sig = r.read_bytes(3, "flv signature")?;
        if sig != FLV_SIGNATURE {
            return Err(Error::InvalidSignature("expected FLV"));
        }
        let version = r.read_u8("flv version")?;
        let flags = r.read_u8("flv flags")?;
        let data_offset = r.read_u32_be("flv data_offset")?;
        if data_offset < 9 {
            return Err(Error::Malformed("FLV data offset < 9"));
        }
        let data_offset_usize = data_offset as usize;
        if data_offset_usize > data.len() {
            return Err(Error::Truncated {
                context: "flv header extension",
                needed: data_offset_usize,
                available: data.len(),
            });
        }
        r.seek(data_offset_usize)?;

        let header = FlvHeader {
            version,
            has_audio: (flags & FLV_FLAG_AUDIO) != 0,
            has_video: (flags & FLV_FLAG_VIDEO) != 0,
            data_offset,
        };

        let mut warnings = Vec::new();
        let prev0 = r.read_u32_be("flv PreviousTagSize0")?;
        if prev0 != 0 {
            if limits.strict_prev_tag_size {
                return Err(Error::PrevTagSizeMismatch {
                    expected: 0,
                    actual: prev0,
                });
            }
            warnings.push(format!("PreviousTagSize0 expected 0, got {prev0}"));
        }

        Ok((
            header,
            Self {
                r,
                strict_prev_tag_size: limits.strict_prev_tag_size,
                done: false,
                warnings,
            },
        ))
    }

    /// Consumes any warnings accumulated during iteration.
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }
}

impl<'a> Iterator for FlvTagIter<'a> {
    type Item = Result<FlvTag<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done || self.r.remaining() == 0 {
            return None;
        }
        if self.r.remaining() < 11 {
            self.warnings.push(format!(
                "trailing {} bytes after last FLV tag",
                self.r.remaining()
            ));
            self.done = true;
            return None;
        }
        let offset = self.r.pos();
        let tag_type = match self.r.read_u8("flv tag type") {
            Ok(v) => v & 0x1F,
            Err(e) => {
                self.done = true;
                return Some(Err(e));
            }
        };
        let data_size = match self.r.read_u24_be("flv tag data_size") {
            Ok(v) => v,
            Err(e) => {
                self.done = true;
                return Some(Err(e));
            }
        };
        let ts_low = match self.r.read_u24_be("flv tag timestamp") {
            Ok(v) => v,
            Err(e) => {
                self.done = true;
                return Some(Err(e));
            }
        };
        let ts_ext = match self.r.read_u8("flv tag timestamp_ext") {
            Ok(v) => v,
            Err(e) => {
                self.done = true;
                return Some(Err(e));
            }
        };
        let timestamp = (u32::from(ts_ext) << 24) | ts_low;
        let stream_id = match self.r.read_u24_be("flv tag stream_id") {
            Ok(v) => v,
            Err(e) => {
                self.done = true;
                return Some(Err(e));
            }
        };

        let ds_usize = data_size as usize;
        if self.r.remaining() < ds_usize {
            self.warnings.push(format!(
                "truncated FLV tag at offset {offset}: needed {ds_usize} bytes, {} available",
                self.r.remaining()
            ));
            self.done = true;
            return None;
        }
        let payload = match self.r.read_bytes(ds_usize, "flv tag payload") {
            Ok(p) => p,
            Err(e) => {
                self.done = true;
                return Some(Err(e));
            }
        };

        if self.r.remaining() < 4 {
            self.warnings.push(format!(
                "missing PreviousTagSize for tag at offset {offset}"
            ));
            self.done = true;
            return Some(Ok(FlvTag {
                tag_type,
                data_size,
                timestamp,
                stream_id,
                offset,
                data: payload,
            }));
        }
        let prev_tag_size = match self.r.read_u32_be("flv PreviousTagSize") {
            Ok(v) => v,
            Err(e) => {
                self.done = true;
                return Some(Err(e));
            }
        };
        let expected_prev = match data_size.checked_add(11) {
            Some(v) => v,
            None => {
                self.done = true;
                return Some(Err(Error::Overflow("flv PreviousTagSize")));
            }
        };
        if prev_tag_size != expected_prev {
            if self.strict_prev_tag_size {
                self.done = true;
                return Some(Err(Error::PrevTagSizeMismatch {
                    expected: expected_prev,
                    actual: prev_tag_size,
                }));
            }
            self.warnings.push(format!(
                "PreviousTagSize mismatch at offset {offset}: expected {expected_prev}, got {prev_tag_size}"
            ));
        }

        Some(Ok(FlvTag {
            tag_type,
            data_size,
            timestamp,
            stream_id,
            offset,
            data: payload,
        }))
    }
}

/// Inspects an FLV file in a single zero-alloc pass over tags (no `Vec<FlvTag>` allocation).
pub fn inspect_flv(data: &[u8], limits: &Limits) -> Result<ContainerInfo> {
    let (_header, mut iter) = FlvTagIter::new(data, limits)?;
    let mut metadata = Vec::new();
    let mut video_header_sample: Option<FlvVideoHeader> = None;
    let mut audio_header_sample: Option<FlvAudioHeader> = None;
    let mut aac_config: Option<(u32, u16)> = None;
    let mut warnings = Vec::new();
    let mut packet_count = 0u64;
    let mut keyframe_count = 0u64;
    let mut max_ts = 0u32;

    for (tag_count, tag_res) in (&mut iter).enumerate() {
        if tag_count >= limits.max_packets {
            return Err(Error::LimitExceeded("max_packets exceeded in FLV"));
        }
        let tag = tag_res?;

        match tag.tag_type {
            TAG_VIDEO => {
                packet_count += 1;
                if tag.timestamp > max_ts {
                    max_ts = tag.timestamp;
                }
                if !tag.data.is_empty() {
                    let ft = (tag.data[0] >> 4) & 0x07;
                    if ft == 1 || ft == 4 {
                        keyframe_count += 1;
                    }
                }
                if video_header_sample.is_none() {
                    if let Ok(vh) = parse_video_header(tag.data) {
                        video_header_sample = Some(vh);
                    }
                }
            }
            TAG_AUDIO => {
                packet_count += 1;
                if tag.timestamp > max_ts {
                    max_ts = tag.timestamp;
                }
                if audio_header_sample.is_none() || aac_config.is_none() {
                    if let Ok(ah) = parse_audio_header(tag.data) {
                        if ah.aac_packet_type == Some(0)
                            && aac_config.is_none()
                            && tag.data.len() > ah.payload_offset
                        {
                            aac_config =
                                parse_aac_audio_specific_config(&tag.data[ah.payload_offset..]);
                        }
                        if audio_header_sample.is_none() {
                            audio_header_sample = Some(ah);
                        }
                    }
                }
            }
            TAG_SCRIPT if metadata.is_empty() => match parse_script_metadata(tag.data, limits) {
                Ok(entries) => metadata = entries,
                Err(e) => warnings.push(format!("AMF0 metadata warning: {e}")),
            },
            _ => {}
        }
    }

    let mut all_warnings = iter.take_warnings();
    all_warnings.append(&mut warnings);

    Ok(build_container_info(
        data.len(),
        metadata,
        video_header_sample.as_ref(),
        audio_header_sample.as_ref(),
        aac_config,
        packet_count,
        keyframe_count,
        max_ts,
        all_warnings,
    ))
}

/// Parses an FLV file from memory using the provided safety limits.
pub fn parse_flv<'a>(data: &'a [u8], limits: &Limits) -> Result<FlvFile<'a>> {
    let (header, mut iter) = FlvTagIter::new(data, limits)?;
    let mut tags = Vec::new();
    let mut metadata = Vec::new();
    let mut video_header_sample: Option<FlvVideoHeader> = None;
    let mut audio_header_sample: Option<FlvAudioHeader> = None;
    let mut aac_config: Option<(u32, u16)> = None;
    let mut extra_warnings = Vec::new();

    for tag_res in &mut iter {
        if tags.len() >= limits.max_packets {
            return Err(Error::LimitExceeded("max_packets exceeded in FLV"));
        }
        let tag = tag_res?;
        if tag.tag_type == TAG_SCRIPT && metadata.is_empty() {
            match parse_script_metadata(tag.data, limits) {
                Ok(entries) => metadata = entries,
                Err(e) => extra_warnings.push(format!("AMF0 metadata warning: {e}")),
            }
        } else if tag.tag_type == TAG_VIDEO && video_header_sample.is_none() {
            if let Ok(vh) = parse_video_header(tag.data) {
                video_header_sample = Some(vh);
            }
        } else if tag.tag_type == TAG_AUDIO
            && (audio_header_sample.is_none() || aac_config.is_none())
        {
            if let Ok(ah) = parse_audio_header(tag.data) {
                if ah.aac_packet_type == Some(0)
                    && aac_config.is_none()
                    && tag.data.len() > ah.payload_offset
                {
                    aac_config = parse_aac_audio_specific_config(&tag.data[ah.payload_offset..]);
                }
                if audio_header_sample.is_none() {
                    audio_header_sample = Some(ah);
                }
            }
        }
        tags.push(tag);
    }

    let mut warnings = iter.take_warnings();
    warnings.append(&mut extra_warnings);

    Ok(FlvFile {
        header,
        tags,
        metadata,
        video_header_sample,
        audio_header_sample,
        aac_config,
        warnings,
    })
}

/// Converts a parsed `FlvFile` into the unified `ContainerInfo` summary.
pub fn to_container_info(flv: &FlvFile<'_>, file_size: usize) -> ContainerInfo {
    let mut packet_count = 0u64;
    let mut keyframe_count = 0u64;
    let mut max_ts = 0u32;
    for tag in &flv.tags {
        if tag.tag_type == TAG_VIDEO || tag.tag_type == TAG_AUDIO {
            packet_count += 1;
            if tag.timestamp > max_ts {
                max_ts = tag.timestamp;
            }
            if tag.tag_type == TAG_VIDEO && !tag.data.is_empty() {
                let ft = (tag.data[0] >> 4) & 0x07;
                if ft == 1 || ft == 4 {
                    keyframe_count += 1;
                }
            }
        }
    }

    build_container_info(
        file_size,
        flv.metadata.clone(),
        flv.video_header_sample.as_ref(),
        flv.audio_header_sample.as_ref(),
        flv.aac_config,
        packet_count,
        keyframe_count,
        max_ts,
        flv.warnings.clone(),
    )
}

#[allow(clippy::too_many_arguments)]
fn build_container_info(
    file_size: usize,
    metadata: Vec<(String, MetadataValue)>,
    video_header_sample: Option<&FlvVideoHeader>,
    audio_header_sample: Option<&FlvAudioHeader>,
    aac_config: Option<(u32, u16)>,
    packet_count: u64,
    keyframe_count: u64,
    max_ts: u32,
    warnings: Vec<String>,
) -> ContainerInfo {
    let mut tracks = Vec::new();
    let mut meta_duration: Option<f64> = None;
    let mut meta_width: Option<u32> = None;
    let mut meta_height: Option<u32> = None;
    let mut meta_fps: Option<f64> = None;
    let mut meta_vbr: Option<u32> = None;
    let mut meta_abr: Option<u32> = None;
    let mut meta_sr: Option<u32> = None;
    let mut meta_ch: Option<u16> = None;

    for (k, v) in &metadata {
        match k.as_str() {
            "duration" => meta_duration = v.as_f64().filter(|d| *d >= 0.0 && d.is_finite()),
            "width" => meta_width = v.as_f64().filter(|x| *x >= 0.0).map(|x| x as u32),
            "height" => meta_height = v.as_f64().filter(|x| *x >= 0.0).map(|x| x as u32),
            "framerate" => meta_fps = v.as_f64().filter(|x| *x > 0.0 && x.is_finite()),
            "videodatarate" => {
                meta_vbr = v
                    .as_f64()
                    .filter(|x| *x >= 0.0)
                    .map(|x| (x * 1000.0) as u32)
            }
            "audiodatarate" => {
                meta_abr = v
                    .as_f64()
                    .filter(|x| *x >= 0.0)
                    .map(|x| (x * 1000.0) as u32)
            }
            "audiosamplerate" => meta_sr = v.as_f64().filter(|x| *x >= 0.0).map(|x| x as u32),
            "stereo" => meta_ch = v.as_bool().map(|s| if s { 2 } else { 1 }),
            _ => {}
        }
    }

    let mut next_idx = 0u32;
    if let Some(vh) = video_header_sample {
        tracks.push(TrackInfo {
            index: next_idx,
            kind: StreamKind::Video,
            codec: vh.codec.name(),
            fourcc: vh.codec.fourcc(),
            width: meta_width,
            height: meta_height,
            sample_rate: None,
            channels: None,
            bits_per_sample: None,
            frame_rate: meta_fps,
            bitrate: meta_vbr,
        });
        next_idx += 1;
    }
    if let Some(ah) = audio_header_sample {
        let (sr, ch) = aac_config.map(|(s, c)| (Some(s), Some(c))).unwrap_or((
            meta_sr.or(Some(ah.sample_rate)),
            meta_ch.or(Some(ah.channels)),
        ));
        tracks.push(TrackInfo {
            index: next_idx,
            kind: StreamKind::Audio,
            codec: ah.codec.name().to_string(),
            fourcc: None,
            width: None,
            height: None,
            sample_rate: sr,
            channels: ch,
            bits_per_sample: Some(ah.bits_per_sample),
            frame_rate: None,
            bitrate: meta_abr,
        });
    }

    let duration_ms = meta_duration.map(|d| d * 1000.0).or_else(|| {
        if max_ts > 0 {
            Some(f64::from(max_ts))
        } else {
            None
        }
    });

    ContainerInfo {
        format: ContainerFormat::Flv,
        file_size,
        duration_ms,
        tracks,
        packet_count,
        keyframe_count,
        metadata,
        warnings,
    }
}

/// Parses an FLV script tag payload (`onMetaData` AMF0).
pub fn parse_script_metadata(data: &[u8], limits: &Limits) -> Result<Vec<(String, MetadataValue)>> {
    let mut r = Reader::new(data);
    let name = read_amf0_value(&mut r, limits, 0)?;
    if name.as_str() != Some("onMetaData") {
        return Ok(Vec::new());
    }
    if r.remaining() == 0 {
        return Ok(Vec::new());
    }
    let body = read_amf0_value(&mut r, limits, 0)?;
    match body {
        MetadataValue::Object(entries) => Ok(entries),
        _ => Ok(Vec::new()),
    }
}

fn read_amf0_string<'a>(r: &mut Reader<'a>, limits: &Limits) -> Result<String> {
    let len = r.read_u16_be("amf0 string len")? as usize;
    if len > limits.max_blob_bytes {
        return Err(Error::LimitExceeded("amf0 string too large"));
    }
    let bytes = r.read_bytes(len, "amf0 string")?;
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

fn read_amf0_long_string<'a>(r: &mut Reader<'a>, limits: &Limits) -> Result<String> {
    let len = r.read_u32_be("amf0 long string len")? as usize;
    if len > limits.max_blob_bytes {
        return Err(Error::LimitExceeded("amf0 long string too large"));
    }
    let bytes = r.read_bytes(len, "amf0 long string")?;
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

fn read_amf0_value(r: &mut Reader<'_>, limits: &Limits, depth: usize) -> Result<MetadataValue> {
    if depth > limits.max_depth {
        return Err(Error::LimitExceeded("amf0 max recursion depth exceeded"));
    }
    let marker = r.read_u8("amf0 marker")?;
    match marker {
        0x00 => Ok(MetadataValue::Number(r.read_f64_be("amf0 number")?)),
        0x01 => Ok(MetadataValue::Bool(r.read_u8("amf0 bool")? != 0)),
        0x02 => Ok(MetadataValue::String(read_amf0_string(r, limits)?)),
        0x03 => {
            let mut entries = Vec::new();
            while r.remaining() > 0 {
                if entries.len() >= limits.max_entries {
                    return Err(Error::LimitExceeded("amf0 object entries exceeded"));
                }
                let key = read_amf0_string(r, limits)?;
                if key.is_empty() && r.remaining() > 0 && r.remaining_slice()[0] == 0x09 {
                    let _ = r.read_u8("amf0 object end")?;
                    break;
                }
                let val = read_amf0_value(r, limits, depth + 1)?;
                entries.push((key, val));
            }
            Ok(MetadataValue::Object(entries))
        }
        0x05 => Ok(MetadataValue::Null),
        0x06 => Ok(MetadataValue::Undefined),
        0x07 => Ok(MetadataValue::Reference(r.read_u16_be("amf0 ref")?)),
        0x08 => {
            let count = r.read_u32_be("amf0 ecma count")? as usize;
            let cap = count.min(limits.max_entries);
            let mut entries = Vec::with_capacity(cap.min(64));
            let mut read = 0usize;
            while r.remaining() > 0 {
                if read >= limits.max_entries {
                    return Err(Error::LimitExceeded("amf0 ecma array entries exceeded"));
                }
                let key = read_amf0_string(r, limits)?;
                if key.is_empty() && r.remaining() > 0 && r.remaining_slice()[0] == 0x09 {
                    let _ = r.read_u8("amf0 ecma end")?;
                    break;
                }
                let val = read_amf0_value(r, limits, depth + 1)?;
                entries.push((key, val));
                read += 1;
            }
            Ok(MetadataValue::Object(entries))
        }
        0x0A => {
            let count = r.read_u32_be("amf0 strict array count")? as usize;
            if count > limits.max_entries {
                return Err(Error::LimitExceeded("amf0 strict array too large"));
            }
            let mut items = Vec::with_capacity(count.min(64));
            for _ in 0..count {
                items.push(read_amf0_value(r, limits, depth + 1)?);
            }
            Ok(MetadataValue::Array(items))
        }
        0x0B => {
            let millis = r.read_f64_be("amf0 date millis")?;
            let tz_offset = r.read_u16_be("amf0 date tz")? as i16;
            Ok(MetadataValue::Date { millis, tz_offset })
        }
        0x0C => Ok(MetadataValue::String(read_amf0_long_string(r, limits)?)),
        _ => Err(Error::Malformed("unsupported AMF0 marker")),
    }
}

/// Encodes an AMF0 value into `w`.
pub fn write_amf0_value(w: &mut Writer, v: &MetadataValue) -> Result<()> {
    match v {
        MetadataValue::Number(n) => {
            w.write_u8(0x00);
            w.write_f64_be(*n);
        }
        MetadataValue::Bool(b) => {
            w.write_u8(0x01);
            w.write_u8(u8::from(*b));
        }
        MetadataValue::String(s) => {
            let bytes = s.as_bytes();
            if bytes.len() <= u16::MAX as usize {
                w.write_u8(0x02);
                w.write_u16_be(bytes.len() as u16);
                w.write_bytes(bytes);
            } else if bytes.len() <= u32::MAX as usize {
                w.write_u8(0x0C);
                w.write_u32_be(bytes.len() as u32);
                w.write_bytes(bytes);
            } else {
                return Err(Error::InvalidInput("AMF0 string exceeds u32::MAX"));
            }
        }
        MetadataValue::Null => w.write_u8(0x05),
        MetadataValue::Undefined => w.write_u8(0x06),
        MetadataValue::Reference(r) => {
            w.write_u8(0x07);
            w.write_u16_be(*r);
        }
        MetadataValue::Object(entries) => {
            w.write_u8(0x03);
            for (k, val) in entries {
                let kb = k.as_bytes();
                if kb.len() > u16::MAX as usize {
                    return Err(Error::InvalidInput("AMF0 object key exceeds u16::MAX"));
                }
                w.write_u16_be(kb.len() as u16);
                w.write_bytes(kb);
                write_amf0_value(w, val)?;
            }
            w.write_u16_be(0);
            w.write_u8(0x09);
        }
        MetadataValue::Array(items) => {
            w.write_u8(0x0A);
            w.write_u32_be(items.len() as u32);
            for item in items {
                write_amf0_value(w, item)?;
            }
        }
        MetadataValue::Date { millis, tz_offset } => {
            w.write_u8(0x0B);
            w.write_f64_be(*millis);
            w.write_u16_be(*tz_offset as u16);
        }
    }
    Ok(())
}

/// FLV muxer writing compliant headers, AMF0 `onMetaData`, audio/video tags, and `PreviousTagSize`.
#[derive(Debug, Clone)]
pub struct FlvMuxer {
    w: Writer,
}

impl FlvMuxer {
    pub fn new(has_audio: bool, has_video: bool) -> Self {
        let mut w = Writer::with_capacity(4096);
        w.write_bytes(&FLV_SIGNATURE);
        w.write_u8(1); // version
        let mut flags = 0u8;
        if has_audio {
            flags |= FLV_FLAG_AUDIO;
        }
        if has_video {
            flags |= FLV_FLAG_VIDEO;
        }
        w.write_u8(flags);
        w.write_u32_be(9); // data offset
        w.write_u32_be(0); // PreviousTagSize0
        Self { w }
    }

    /// Writes a raw FLV tag with full 32-bit extended timestamp and trailing `PreviousTagSize`.
    pub fn write_tag(&mut self, tag_type: u8, timestamp_ms: u32, payload: &[u8]) -> Result<()> {
        if payload.len() > 0x00FF_FFFF {
            return Err(Error::InvalidInput("FLV tag payload exceeds 24-bit max"));
        }
        let data_size = payload.len() as u32;
        self.w.write_u8(tag_type & 0x1F);
        self.w.write_u24_be(data_size);
        self.w.write_u24_be(timestamp_ms & 0x00FF_FFFF);
        self.w.write_u8(((timestamp_ms >> 24) & 0xFF) as u8);
        self.w.write_u24_be(0); // stream_id is always 0 in FLV
        self.w.write_bytes(payload);
        self.w.write_u32_be(data_size + 11);
        Ok(())
    }

    /// Writes an `onMetaData` AMF0 script tag.
    pub fn write_on_metadata(&mut self, entries: &[(String, MetadataValue)]) -> Result<()> {
        let mut payload = Writer::with_capacity(256);
        write_amf0_value(
            &mut payload,
            &MetadataValue::String("onMetaData".to_string()),
        )?;
        write_amf0_value(&mut payload, &MetadataValue::Object(entries.to_vec()))?;
        self.write_tag(TAG_SCRIPT, 0, payload.as_slice())
    }

    /// Writes a standard H.264/AVC video tag without intermediate buffer allocation.
    pub fn write_avc_tag(
        &mut self,
        timestamp_ms: u32,
        composition_time_ms: i32,
        is_keyframe: bool,
        avc_packet_type: u8,
        data: &[u8],
    ) -> Result<()> {
        let total_len = data
            .len()
            .checked_add(5)
            .ok_or(Error::InvalidInput("FLV tag payload exceeds 24-bit max"))?;
        if total_len > 0x00FF_FFFF {
            return Err(Error::InvalidInput("FLV tag payload exceeds 24-bit max"));
        }
        let data_size = total_len as u32;
        let ft = if is_keyframe {
            VideoFrameType::KeyFrame.to_raw()
        } else {
            VideoFrameType::InterFrame.to_raw()
        };
        self.w.write_u8(TAG_VIDEO);
        self.w.write_u24_be(data_size);
        self.w.write_u24_be(timestamp_ms & 0x00FF_FFFF);
        self.w.write_u8(((timestamp_ms >> 24) & 0xFF) as u8);
        self.w.write_u24_be(0);
        self.w.write_u8((ft << 4) | 7);
        self.w.write_u8(avc_packet_type);
        self.w.write_i24_be(composition_time_ms);
        self.w.write_bytes(data);
        self.w.write_u32_be(data_size + 11);
        Ok(())
    }

    /// Writes an Enhanced FLV video tag (e.g., `hvc1`, `av01`, `vp09`, `vvc1`) without intermediate allocation.
    pub fn write_enhanced_video_tag(
        &mut self,
        timestamp_ms: u32,
        is_keyframe: bool,
        packet_type: u8,
        fourcc: [u8; 4],
        composition_time_ms: Option<i32>,
        data: &[u8],
    ) -> Result<()> {
        let has_cts = packet_type == EX_PACKET_CODED_FRAMES
            && (&fourcc == b"hvc1" || &fourcc == b"avc1" || &fourcc == b"vvc1");
        let hdr_len = if has_cts { 8 } else { 5 };
        let total_len = data
            .len()
            .checked_add(hdr_len)
            .ok_or(Error::InvalidInput("FLV tag payload exceeds 24-bit max"))?;
        if total_len > 0x00FF_FFFF {
            return Err(Error::InvalidInput("FLV tag payload exceeds 24-bit max"));
        }
        let data_size = total_len as u32;
        let ft = if is_keyframe {
            VideoFrameType::KeyFrame.to_raw()
        } else {
            VideoFrameType::InterFrame.to_raw()
        };
        self.w.write_u8(TAG_VIDEO);
        self.w.write_u24_be(data_size);
        self.w.write_u24_be(timestamp_ms & 0x00FF_FFFF);
        self.w.write_u8(((timestamp_ms >> 24) & 0xFF) as u8);
        self.w.write_u24_be(0);
        self.w
            .write_u8(0x80 | ((ft & 0x07) << 4) | (packet_type & 0x0F));
        self.w.write_fourcc(&fourcc);
        if has_cts {
            self.w.write_i24_be(composition_time_ms.unwrap_or(0));
        }
        self.w.write_bytes(data);
        self.w.write_u32_be(data_size + 11);
        Ok(())
    }

    /// Writes an AAC audio tag without intermediate buffer allocation.
    pub fn write_aac_tag(
        &mut self,
        timestamp_ms: u32,
        aac_packet_type: u8,
        stereo: bool,
        data: &[u8],
    ) -> Result<()> {
        let total_len = data
            .len()
            .checked_add(2)
            .ok_or(Error::InvalidInput("FLV tag payload exceeds 24-bit max"))?;
        if total_len > 0x00FF_FFFF {
            return Err(Error::InvalidInput("FLV tag payload exceeds 24-bit max"));
        }
        let data_size = total_len as u32;
        let sound_type = u8::from(stereo);
        self.w.write_u8(TAG_AUDIO);
        self.w.write_u24_be(data_size);
        self.w.write_u24_be(timestamp_ms & 0x00FF_FFFF);
        self.w.write_u8(((timestamp_ms >> 24) & 0xFF) as u8);
        self.w.write_u24_be(0);
        // AAC is always flagged as 44kHz (3), 16-bit (1) in FLV tag header.
        self.w
            .write_u8((10 << 4) | (3 << 2) | (1 << 1) | sound_type);
        self.w.write_u8(aac_packet_type);
        self.w.write_bytes(data);
        self.w.write_u32_be(data_size + 11);
        Ok(())
    }

    /// Consumes the muxer and returns the finished FLV bytes.
    pub fn finish(self) -> Vec<u8> {
        self.w.into_vec()
    }
}
