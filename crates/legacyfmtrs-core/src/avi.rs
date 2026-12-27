//! AVI (RIFF) demuxer and muxer with `hdrl`, `strl`, `movi`, `INFO`, and `idx1` support.

use crate::error::{Error, Result};
use crate::io::{fourcc_to_string, Reader, Writer};
use crate::types::{ContainerFormat, ContainerInfo, Limits, MetadataValue, StreamKind, TrackInfo};

pub const AVIIF_KEYFRAME: u32 = 0x0000_0010;

/// Parsed `avih` (AVIMAINHEADER).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AviMainHeader {
    pub micro_sec_per_frame: u32,
    pub max_bytes_per_sec: u32,
    pub padding_granularity: u32,
    pub flags: u32,
    pub total_frames: u32,
    pub initial_frames: u32,
    pub streams: u32,
    pub suggested_buffer_size: u32,
    pub width: u32,
    pub height: u32,
}

/// Parsed `strh` (AVISTREAMHEADER).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AviStreamHeader {
    pub fcc_type: [u8; 4],
    pub fcc_handler: [u8; 4],
    pub flags: u32,
    pub priority: u16,
    pub language: u16,
    pub initial_frames: u32,
    pub scale: u32,
    pub rate: u32,
    pub start: u32,
    pub length: u32,
    pub suggested_buffer_size: u32,
    pub quality: u32,
    pub sample_size: u32,
}

/// Parsed `BITMAPINFOHEADER` for video streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitmapInfoHeader {
    pub size: u32,
    pub width: i32,
    pub height: i32,
    pub planes: u16,
    pub bit_count: u16,
    pub compression: [u8; 4],
    pub size_image: u32,
}

/// Parsed `WAVEFORMATEX` for audio streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaveFormatEx {
    pub format_tag: u16,
    pub channels: u16,
    pub samples_per_sec: u32,
    pub avg_bytes_per_sec: u32,
    pub block_align: u16,
    pub bits_per_sample: u16,
    pub extra: Vec<u8>,
}

/// Stream format union.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AviStreamFormat {
    Video(BitmapInfoHeader),
    Audio(WaveFormatEx),
    Raw(Vec<u8>),
}

/// Combined AVI stream descriptor (`strl`).
#[derive(Debug, Clone)]
pub struct AviStream {
    pub index: u32,
    pub header: AviStreamHeader,
    pub format: Option<AviStreamFormat>,
    pub name: Option<String>,
}

/// Parsed `idx1` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AviIndexEntry {
    pub chunk_id: [u8; 4],
    pub flags: u32,
    pub offset: u32,
    pub size: u32,
}

/// Parsed `movi` media chunk referencing the input buffer.
#[derive(Debug, Clone)]
pub struct AviChunk<'a> {
    pub chunk_id: [u8; 4],
    pub stream_index: u32,
    pub offset: usize,
    pub data: &'a [u8],
}

/// Complete demuxed AVI file view.
#[derive(Debug, Clone)]
pub struct AviFile<'a> {
    pub main_header: Option<AviMainHeader>,
    pub streams: Vec<AviStream>,
    pub chunks: Vec<AviChunk<'a>>,
    pub index: Vec<AviIndexEntry>,
    pub metadata: Vec<(String, MetadataValue)>,
    pub warnings: Vec<String>,
}

/// Returns true if `data` starts with `RIFF....AVI `.
pub fn probe(data: &[u8]) -> bool {
    data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"AVI "
}

/// Parses a `BITMAPINFOHEADER` (minimum 40 bytes).
pub fn parse_bitmap_info_header(data: &[u8]) -> Result<BitmapInfoHeader> {
    let mut r = Reader::new(data);
    Ok(BitmapInfoHeader {
        size: r.read_u32_le("bih size")?,
        width: r.read_i32_le("bih width")?,
        height: r.read_i32_le("bih height")?,
        planes: r.read_u16_le("bih planes")?,
        bit_count: r.read_u16_le("bih bit_count")?,
        compression: r.read_fourcc("bih compression")?,
        size_image: r.read_u32_le("bih size_image")?,
    })
}

/// Parses a `WAVEFORMATEX` (minimum 16 bytes, `cbSize` optional at bytes 16..18).
pub fn parse_wave_format_ex(data: &[u8], max_extra: usize) -> Result<WaveFormatEx> {
    let mut r = Reader::new(data);
    let format_tag = r.read_u16_le("wf format_tag")?;
    let channels = r.read_u16_le("wf channels")?;
    let samples_per_sec = r.read_u32_le("wf samples_per_sec")?;
    let avg_bytes_per_sec = r.read_u32_le("wf avg_bytes_per_sec")?;
    let block_align = r.read_u16_le("wf block_align")?;
    let bits_per_sample = if r.remaining() >= 2 {
        r.read_u16_le("wf bits_per_sample")?
    } else {
        0
    };
    let extra = if r.remaining() >= 2 {
        let cb_size = r.read_u16_le("wf cb_size")? as usize;
        let clamped = cb_size.min(r.remaining()).min(max_extra);
        r.read_bytes(clamped, "wf extra")?.to_vec()
    } else {
        Vec::new()
    };
    Ok(WaveFormatEx {
        format_tag,
        channels,
        samples_per_sec,
        avg_bytes_per_sec,
        block_align,
        bits_per_sample,
        extra,
    })
}

/// Parses an AVI file from memory with recursion and anti-loop guards.
pub fn parse_avi<'a>(data: &'a [u8], limits: &Limits) -> Result<AviFile<'a>> {
    if !probe(data) {
        return Err(Error::InvalidSignature("expected RIFF AVI "));
    }
    let mut r = Reader::new(data);
    let _riff = r.read_fourcc("riff")?;
    let riff_size = r.read_u32_le("riff size")? as usize;
    let _form = r.read_fourcc("avi form")?;

    let container_end = riff_size
        .checked_add(8)
        .unwrap_or(data.len())
        .min(data.len());
    let mut avi = AviFile {
        main_header: None,
        streams: Vec::new(),
        chunks: Vec::new(),
        index: Vec::new(),
        metadata: Vec::new(),
        warnings: Vec::new(),
    };
    if container_end < 12 {
        avi.warnings.push("RIFF size < 4".to_string());
        return Ok(avi);
    }
    if riff_size.saturating_add(8) > data.len() {
        avi.warnings
            .push("RIFF size exceeds file length".to_string());
    }
    let mut body = Reader::new(&data[12..container_end]);
    let mut movi_span: Option<(usize, usize)> = None;
    parse_avi_chunks(&mut body, 12, limits, 0, &mut movi_span, &mut avi)?;
    verify_idx1(&mut avi, movi_span, data.len());
    Ok(avi)
}

fn parse_avi_chunks<'a>(
    r: &mut Reader<'a>,
    base_offset: usize,
    limits: &Limits,
    depth: usize,
    movi_span: &mut Option<(usize, usize)>,
    avi: &mut AviFile<'a>,
) -> Result<()> {
    if depth > limits.max_depth {
        return Err(Error::LimitExceeded("AVI LIST max depth exceeded"));
    }
    while r.remaining() >= 8 {
        let chunk_pos = base_offset + r.pos();
        let ckid = r.read_fourcc("avi ckid")?;
        let raw_size = r.read_u32_le("avi chunk size")? as usize;
        let payload_len = raw_size.min(r.remaining());
        if payload_len < raw_size {
            avi.warnings.push(format!(
                "truncated AVI chunk {} at offset {chunk_pos}",
                fourcc_to_string(ckid)
            ));
        }
        let payload = r.read_bytes(payload_len, "avi chunk payload")?;
        // RIFF chunks are padded to an even byte boundary.
        if (raw_size & 1) != 0 && r.remaining() > 0 {
            r.skip(1, "avi pad byte")?;
        }

        if &ckid == b"LIST" {
            if payload.len() < 4 {
                continue;
            }
            let list_type = [payload[0], payload[1], payload[2], payload[3]];
            let mut list_r = Reader::new(&payload[4..]);
            let list_base = chunk_pos + 12;
            match &list_type {
                b"hdrl" => parse_hdrl(&mut list_r, limits, depth + 1, avi)?,
                b"movi" => {
                    if movi_span.is_none() {
                        *movi_span = Some((chunk_pos + 8, payload.len()));
                    }
                    parse_movi(&mut list_r, list_base, limits, depth + 1, avi)?;
                }
                b"INFO" => parse_info(&mut list_r, limits, avi)?,
                _ => parse_avi_chunks(&mut list_r, list_base, limits, depth + 1, movi_span, avi)?,
            }
        } else if &ckid == b"idx1" {
            parse_idx1(payload, limits, avi)?;
        }
    }
    Ok(())
}

fn parse_hdrl(
    r: &mut Reader<'_>,
    limits: &Limits,
    depth: usize,
    avi: &mut AviFile<'_>,
) -> Result<()> {
    if depth > limits.max_depth {
        return Err(Error::LimitExceeded("AVI hdrl max depth exceeded"));
    }
    while r.remaining() >= 8 {
        let ckid = r.read_fourcc("hdrl ckid")?;
        let raw_size = r.read_u32_le("hdrl size")? as usize;
        let payload_len = raw_size.min(r.remaining());
        let payload = r.read_bytes(payload_len, "hdrl payload")?;
        if (raw_size & 1) != 0 && r.remaining() > 0 {
            r.skip(1, "hdrl pad")?;
        }
        if &ckid == b"avih" {
            if payload.len() < 40 {
                avi.warnings.push(format!(
                    "malformed AVI avih chunk size: {} bytes (expected >= 40)",
                    payload.len()
                ));
                continue;
            }
            let mut hr = Reader::new(payload);
            avi.main_header = Some(AviMainHeader {
                micro_sec_per_frame: hr.read_u32_le("avih us_per_frame")?,
                max_bytes_per_sec: hr.read_u32_le("avih max_bps")?,
                padding_granularity: hr.read_u32_le("avih pad")?,
                flags: hr.read_u32_le("avih flags")?,
                total_frames: hr.read_u32_le("avih total_frames")?,
                initial_frames: hr.read_u32_le("avih initial_frames")?,
                streams: hr.read_u32_le("avih streams")?,
                suggested_buffer_size: hr.read_u32_le("avih buf_size")?,
                width: hr.read_u32_le("avih width")?,
                height: hr.read_u32_le("avih height")?,
            });
        } else if &ckid == b"LIST" && payload.len() >= 4 && &payload[0..4] == b"strl" {
            if avi.streams.len() >= limits.max_streams {
                return Err(Error::LimitExceeded("AVI max_streams exceeded"));
            }
            let mut sr = Reader::new(&payload[4..]);
            if let Some(stream) = parse_strl(&mut sr, avi.streams.len() as u32, limits, avi)? {
                avi.streams.push(stream);
            }
        }
    }
    Ok(())
}

fn parse_strl(
    r: &mut Reader<'_>,
    index: u32,
    limits: &Limits,
    avi: &mut AviFile<'_>,
) -> Result<Option<AviStream>> {
    let mut header: Option<AviStreamHeader> = None;
    let mut format: Option<AviStreamFormat> = None;
    let mut name: Option<String> = None;

    while r.remaining() >= 8 {
        let ckid = r.read_fourcc("strl ckid")?;
        let raw_size = r.read_u32_le("strl size")? as usize;
        let payload_len = raw_size.min(r.remaining());
        let payload = r.read_bytes(payload_len, "strl payload")?;
        if (raw_size & 1) != 0 && r.remaining() > 0 {
            r.skip(1, "strl pad")?;
        }
        if &ckid == b"strh" {
            if payload.len() < 48 {
                avi.warnings.push(format!(
                    "malformed AVI strh chunk size: {} bytes (expected >= 48)",
                    payload.len()
                ));
                continue;
            }
            let mut hr = Reader::new(payload);
            header = Some(AviStreamHeader {
                fcc_type: hr.read_fourcc("strh fcc_type")?,
                fcc_handler: hr.read_fourcc("strh fcc_handler")?,
                flags: hr.read_u32_le("strh flags")?,
                priority: hr.read_u16_le("strh priority")?,
                language: hr.read_u16_le("strh language")?,
                initial_frames: hr.read_u32_le("strh initial_frames")?,
                scale: hr.read_u32_le("strh scale")?,
                rate: hr.read_u32_le("strh rate")?,
                start: hr.read_u32_le("strh start")?,
                length: hr.read_u32_le("strh length")?,
                suggested_buffer_size: hr.read_u32_le("strh buf_size")?,
                quality: hr.read_u32_le("strh quality")?,
                sample_size: hr.read_u32_le("strh sample_size")?,
            });
        } else if &ckid == b"strf" {
            let fcc_type = header.as_ref().map(|h| &h.fcc_type);
            if fcc_type == Some(b"vids") {
                if payload.len() < 40 {
                    avi.warnings.push(format!(
                        "malformed AVI video strf size: {} bytes (expected >= 40)",
                        payload.len()
                    ));
                } else if let Ok(bih) = parse_bitmap_info_header(payload) {
                    format = Some(AviStreamFormat::Video(bih));
                }
            } else if fcc_type == Some(b"auds") {
                if payload.len() < 16 {
                    avi.warnings.push(format!(
                        "malformed AVI audio strf size: {} bytes (expected >= 16)",
                        payload.len()
                    ));
                } else if let Ok(wf) = parse_wave_format_ex(payload, limits.max_blob_bytes) {
                    format = Some(AviStreamFormat::Audio(wf));
                }
            } else {
                let cap = payload.len().min(limits.max_blob_bytes);
                format = Some(AviStreamFormat::Raw(payload[..cap].to_vec()));
            }
        } else if &ckid == b"strn" {
            let trimmed = payload.split(|b| *b == 0).next().unwrap_or(payload);
            name = Some(String::from_utf8_lossy(trimmed).into_owned());
        }
    }

    Ok(header.map(|h| AviStream {
        index,
        header: h,
        format,
        name,
    }))
}

fn parse_movi<'a>(
    r: &mut Reader<'a>,
    base_offset: usize,
    limits: &Limits,
    depth: usize,
    avi: &mut AviFile<'a>,
) -> Result<()> {
    if depth > limits.max_depth {
        return Err(Error::LimitExceeded("AVI movi max depth exceeded"));
    }
    while r.remaining() >= 8 {
        let pos = base_offset + r.pos();
        let ckid = r.read_fourcc("movi ckid")?;
        let raw_size = r.read_u32_le("movi size")? as usize;
        let payload_len = raw_size.min(r.remaining());
        let payload = r.read_bytes(payload_len, "movi payload")?;
        if (raw_size & 1) != 0 && r.remaining() > 0 {
            r.skip(1, "movi pad")?;
        }

        if &ckid == b"LIST" {
            if payload.len() >= 4 && &payload[0..4] == b"rec " {
                let mut rec_r = Reader::new(&payload[4..]);
                parse_movi(&mut rec_r, pos + 12, limits, depth + 1, avi)?;
            }
            continue;
        }
        if let Some(stream_index) = parse_movi_stream_index(ckid) {
            if avi.chunks.len() >= limits.max_packets {
                return Err(Error::LimitExceeded("AVI max_packets exceeded"));
            }
            avi.chunks.push(AviChunk {
                chunk_id: ckid,
                stream_index,
                offset: pos,
                data: payload,
            });
        }
    }
    Ok(())
}

fn parse_movi_stream_index(ckid: [u8; 4]) -> Option<u32> {
    if !ckid[0].is_ascii_digit() || !ckid[1].is_ascii_digit() {
        return None;
    }
    let idx = u32::from(ckid[0] - b'0') * 10 + u32::from(ckid[1] - b'0');
    match &ckid[2..4] {
        b"dc" | b"db" | b"wb" | b"tx" | b"pc" => Some(idx),
        _ => None,
    }
}

fn parse_info(r: &mut Reader<'_>, limits: &Limits, avi: &mut AviFile<'_>) -> Result<()> {
    while r.remaining() >= 8 {
        if avi.metadata.len() >= limits.max_entries {
            break;
        }
        let ckid = r.read_fourcc("info ckid")?;
        let raw_size = r.read_u32_le("info size")? as usize;
        let payload_len = raw_size.min(r.remaining());
        let payload = r.read_bytes(payload_len, "info payload")?;
        if (raw_size & 1) != 0 && r.remaining() > 0 {
            r.skip(1, "info pad")?;
        }
        let trimmed = payload.split(|b| *b == 0).next().unwrap_or(payload);
        let val = String::from_utf8_lossy(trimmed).into_owned();
        if !val.is_empty() {
            avi.metadata
                .push((fourcc_to_string(ckid), MetadataValue::String(val)));
        }
    }
    Ok(())
}

fn parse_idx1(payload: &[u8], limits: &Limits, avi: &mut AviFile<'_>) -> Result<()> {
    let mut r = Reader::new(payload);
    while r.remaining() >= 16 {
        if avi.index.len() >= limits.max_entries {
            return Err(Error::LimitExceeded("AVI idx1 max_entries exceeded"));
        }
        avi.index.push(AviIndexEntry {
            chunk_id: r.read_fourcc("idx1 ckid")?,
            flags: r.read_u32_le("idx1 flags")?,
            offset: r.read_u32_le("idx1 offset")?,
            size: r.read_u32_le("idx1 size")?,
        });
    }
    if r.remaining() > 0 {
        avi.warnings.push(format!(
            "trailing {} bytes in AVI idx1 chunk",
            r.remaining()
        ));
    }
    Ok(())
}

fn verify_idx1(avi: &mut AviFile<'_>, movi_span: Option<(usize, usize)>, file_len: usize) {
    if avi.index.is_empty() {
        return;
    }
    let Some((movi_start, movi_len)) = movi_span else {
        avi.warnings
            .push("AVI idx1 present without movi LIST".to_string());
        return;
    };
    let mut out_of_bounds = 0usize;
    let file_len_u64 = file_len as u64;
    let movi_start_u64 = movi_start as u64;
    let movi_end_u64 = movi_start_u64.saturating_add(movi_len as u64);

    for entry in &avi.index {
        let off = u64::from(entry.offset);
        let sz = u64::from(entry.size);
        let rel_end = movi_start_u64.saturating_add(off).saturating_add(sz);
        let abs_end = off.saturating_add(sz);
        let valid_rel = rel_end <= movi_end_u64 && rel_end <= file_len_u64;
        let valid_abs = abs_end <= file_len_u64;
        if !valid_rel && !valid_abs {
            out_of_bounds += 1;
        }
    }
    if out_of_bounds > 0 {
        avi.warnings.push(format!(
            "AVI idx1 has {out_of_bounds} out-of-bounds entr{}",
            if out_of_bounds == 1 { "y" } else { "ies" }
        ));
    }
}

fn audio_codec_from_tag(tag: u16) -> String {
    match tag {
        0x0001 => "pcm_s16le".to_string(),
        0x0003 => "pcm_f32le".to_string(),
        0x0006 => "pcm_alaw".to_string(),
        0x0007 => "pcm_mulaw".to_string(),
        0x0050 => "mp2".to_string(),
        0x0055 => "mp3".to_string(),
        0x00FF => "aac".to_string(),
        0x0160..=0x0163 => "wmav2".to_string(),
        0x2000 => "ac3".to_string(),
        other => format!("wav_0x{other:04x}"),
    }
}

/// Converts a parsed `AviFile` into the unified `ContainerInfo` summary.
pub fn to_container_info(avi: &AviFile<'_>, file_size: usize) -> ContainerInfo {
    let mut tracks = Vec::with_capacity(avi.streams.len());
    let mut duration_ms: Option<f64> = None;

    for s in &avi.streams {
        let kind = match &s.header.fcc_type {
            b"vids" => StreamKind::Video,
            b"auds" => StreamKind::Audio,
            b"txts" => StreamKind::Subtitle,
            _ => StreamKind::Unknown,
        };
        let fps = if kind == StreamKind::Video && s.header.scale > 0 && s.header.rate > 0 {
            Some(f64::from(s.header.rate) / f64::from(s.header.scale))
        } else {
            None
        };
        if duration_ms.is_none() && s.header.rate > 0 && s.header.scale > 0 && s.header.length > 0 {
            let secs =
                (f64::from(s.header.length) * f64::from(s.header.scale)) / f64::from(s.header.rate);
            if secs.is_finite() {
                duration_ms = Some(secs * 1000.0);
            }
        }

        let (codec, fourcc, width, height, sample_rate, channels, bits_per_sample, bitrate) =
            match &s.format {
                Some(AviStreamFormat::Video(bih)) => {
                    let fcc = if bih.compression != [0, 0, 0, 0] {
                        bih.compression
                    } else {
                        s.header.fcc_handler
                    };
                    (
                        fourcc_to_string(fcc).to_ascii_lowercase(),
                        Some(fcc),
                        Some(bih.width.unsigned_abs()),
                        Some(bih.height.unsigned_abs()),
                        None,
                        None,
                        Some(bih.bit_count),
                        None,
                    )
                }
                Some(AviStreamFormat::Audio(wf)) => (
                    audio_codec_from_tag(wf.format_tag),
                    None,
                    None,
                    None,
                    Some(wf.samples_per_sec),
                    Some(wf.channels),
                    Some(wf.bits_per_sample),
                    Some(wf.avg_bytes_per_sec.saturating_mul(8)),
                ),
                _ => (
                    fourcc_to_string(s.header.fcc_handler),
                    Some(s.header.fcc_handler),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                ),
            };

        tracks.push(TrackInfo {
            index: s.index,
            kind,
            codec,
            fourcc,
            width,
            height,
            sample_rate,
            channels,
            bits_per_sample,
            frame_rate: fps,
            bitrate,
        });
    }

    if duration_ms.is_none() {
        if let Some(mh) = &avi.main_header {
            if mh.micro_sec_per_frame > 0 && mh.total_frames > 0 {
                duration_ms =
                    Some((f64::from(mh.micro_sec_per_frame) * f64::from(mh.total_frames)) / 1000.0);
            }
        }
    }

    let keyframe_count = avi
        .index
        .iter()
        .filter(|e| (e.flags & AVIIF_KEYFRAME) != 0 && &e.chunk_id[2..4] == b"dc")
        .count() as u64;

    ContainerInfo {
        format: ContainerFormat::Avi,
        file_size,
        duration_ms,
        tracks,
        packet_count: avi.chunks.len() as u64,
        keyframe_count,
        metadata: avi.metadata.clone(),
        warnings: avi.warnings.clone(),
    }
}

/// Stream definition for `AviMuxer`.
#[derive(Debug, Clone)]
pub enum AviMuxStream {
    Video {
        fourcc: [u8; 4],
        width: u32,
        height: u32,
        rate: u32,
        scale: u32,
        bit_count: u16,
    },
    Audio {
        format_tag: u16,
        channels: u16,
        sample_rate: u32,
        avg_bytes_per_sec: u32,
        block_align: u16,
        bits_per_sample: u16,
    },
}

/// Clean-room AVI (RIFF) muxer generating `hdrl`, `movi`, and `idx1`.
#[derive(Debug, Clone)]
pub struct AviMuxer {
    streams: Vec<AviMuxStream>,
    movi_buf: Writer,
    index: Vec<AviIndexEntry>,
    stream_lengths: Vec<u32>,
    video_frames: u32,
}

impl AviMuxer {
    pub fn new(streams: Vec<AviMuxStream>) -> Result<Self> {
        if streams.is_empty() || streams.len() > 99 {
            return Err(Error::InvalidInput("AVI stream count must be 1..=99"));
        }
        let n = streams.len();
        Ok(Self {
            streams,
            movi_buf: Writer::with_capacity(4096),
            index: Vec::new(),
            stream_lengths: vec![0; n],
            video_frames: 0,
        })
    }

    /// Appends a media chunk to `movi` and records its `idx1` entry.
    pub fn write_chunk(
        &mut self,
        stream_index: usize,
        data: &[u8],
        is_keyframe: bool,
    ) -> Result<()> {
        let stream = self
            .streams
            .get(stream_index)
            .ok_or(Error::InvalidInput("AVI stream index out of range"))?;
        let suffix = match stream {
            AviMuxStream::Video { .. } => b"dc",
            AviMuxStream::Audio { .. } => b"wb",
        };
        let d0 = b'0' + ((stream_index / 10) as u8);
        let d1 = b'0' + ((stream_index % 10) as u8);
        let ckid = [d0, d1, suffix[0], suffix[1]];

        // idx1 offset is relative to the start of the "movi" FourCC (4 bytes before first chunk).
        let offset = (self.movi_buf.len() + 4) as u32;
        let size = data.len() as u32;
        self.movi_buf.write_fourcc(&ckid);
        self.movi_buf.write_u32_le(size);
        self.movi_buf.write_bytes(data);
        if (size & 1) != 0 {
            self.movi_buf.write_u8(0);
        }

        let flags = if is_keyframe { AVIIF_KEYFRAME } else { 0 };
        self.index.push(AviIndexEntry {
            chunk_id: ckid,
            flags,
            offset,
            size,
        });

        match stream {
            AviMuxStream::Video { .. } => {
                self.stream_lengths[stream_index] += 1;
                self.video_frames += 1;
            }
            AviMuxStream::Audio { block_align, .. } => {
                let unit = (*block_align).max(1) as u32;
                self.stream_lengths[stream_index] += size / unit;
            }
        }
        Ok(())
    }

    /// Finalizes and returns the complete RIFF AVI byte vector.
    pub fn finish(self) -> Result<Vec<u8>> {
        let mut hdrl = Writer::new();

        let (width, height, us_per_frame) = self
            .streams
            .iter()
            .find_map(|s| match s {
                AviMuxStream::Video {
                    width,
                    height,
                    rate,
                    scale,
                    ..
                } if *rate > 0 => {
                    let us = ((u64::from(*scale) * 1_000_000) / u64::from(*rate)) as u32;
                    Some((*width, *height, us))
                }
                _ => None,
            })
            .unwrap_or((0, 0, 40_000));

        // avih (56 bytes)
        hdrl.write_fourcc(b"avih");
        hdrl.write_u32_le(56);
        hdrl.write_u32_le(us_per_frame);
        hdrl.write_u32_le(0); // max_bytes_per_sec
        hdrl.write_u32_le(0); // padding_granularity
        hdrl.write_u32_le(0x10); // AVIF_HASINDEX
        hdrl.write_u32_le(self.video_frames);
        hdrl.write_u32_le(0); // initial_frames
        hdrl.write_u32_le(self.streams.len() as u32);
        hdrl.write_u32_le(0); // suggested_buffer_size
        hdrl.write_u32_le(width);
        hdrl.write_u32_le(height);
        hdrl.write_bytes(&[0u8; 16]); // reserved

        for (idx, stream) in self.streams.iter().enumerate() {
            let mut strl = Writer::new();
            match stream {
                AviMuxStream::Video {
                    fourcc,
                    width,
                    height,
                    rate,
                    scale,
                    bit_count,
                } => {
                    // strh (56 bytes)
                    strl.write_fourcc(b"strh");
                    strl.write_u32_le(56);
                    strl.write_fourcc(b"vids");
                    strl.write_fourcc(fourcc);
                    strl.write_u32_le(0);
                    strl.write_u16_le(0);
                    strl.write_u16_le(0);
                    strl.write_u32_le(0);
                    strl.write_u32_le(*scale);
                    strl.write_u32_le(*rate);
                    strl.write_u32_le(0);
                    strl.write_u32_le(self.stream_lengths[idx]);
                    strl.write_u32_le(0);
                    strl.write_u32_le(u32::MAX);
                    strl.write_u32_le(0);
                    strl.write_u16_le(0);
                    strl.write_u16_le(0);
                    strl.write_u16_le(*width as u16);
                    strl.write_u16_le(*height as u16);

                    // strf: BITMAPINFOHEADER (40 bytes)
                    strl.write_fourcc(b"strf");
                    strl.write_u32_le(40);
                    strl.write_u32_le(40);
                    strl.write_i32_le(*width as i32);
                    strl.write_i32_le(*height as i32);
                    strl.write_u16_le(1); // planes
                    strl.write_u16_le(*bit_count);
                    strl.write_fourcc(fourcc);
                    strl.write_u32_le(width * height * 3);
                    strl.write_i32_le(0);
                    strl.write_i32_le(0);
                    strl.write_u32_le(0);
                    strl.write_u32_le(0);
                }
                AviMuxStream::Audio {
                    format_tag,
                    channels,
                    sample_rate,
                    avg_bytes_per_sec,
                    block_align,
                    bits_per_sample,
                } => {
                    // strh (56 bytes)
                    strl.write_fourcc(b"strh");
                    strl.write_u32_le(56);
                    strl.write_fourcc(b"auds");
                    strl.write_fourcc(&[0, 0, 0, 0]);
                    strl.write_u32_le(0);
                    strl.write_u16_le(0);
                    strl.write_u16_le(0);
                    strl.write_u32_le(0);
                    strl.write_u32_le(u32::from((*block_align).max(1)));
                    strl.write_u32_le(*avg_bytes_per_sec);
                    strl.write_u32_le(0);
                    strl.write_u32_le(self.stream_lengths[idx]);
                    strl.write_u32_le(0);
                    strl.write_u32_le(u32::MAX);
                    strl.write_u32_le(u32::from(*block_align));
                    strl.write_bytes(&[0u8; 8]);

                    // strf: WAVEFORMATEX (18 bytes)
                    strl.write_fourcc(b"strf");
                    strl.write_u32_le(18);
                    strl.write_u16_le(*format_tag);
                    strl.write_u16_le(*channels);
                    strl.write_u32_le(*sample_rate);
                    strl.write_u32_le(*avg_bytes_per_sec);
                    strl.write_u16_le(*block_align);
                    strl.write_u16_le(*bits_per_sample);
                    strl.write_u16_le(0); // cbSize
                }
            }

            hdrl.write_fourcc(b"LIST");
            hdrl.write_u32_le((4 + strl.len()) as u32);
            hdrl.write_fourcc(b"strl");
            hdrl.write_bytes(strl.as_slice());
        }

        let mut out =
            Writer::with_capacity(64 + hdrl.len() + self.movi_buf.len() + self.index.len() * 16);
        out.write_fourcc(b"RIFF");
        let riff_size_pos = out.len();
        out.write_u32_le(0); // patched at end
        out.write_fourcc(b"AVI ");

        out.write_fourcc(b"LIST");
        out.write_u32_le((4 + hdrl.len()) as u32);
        out.write_fourcc(b"hdrl");
        out.write_bytes(hdrl.as_slice());

        out.write_fourcc(b"LIST");
        out.write_u32_le((4 + self.movi_buf.len()) as u32);
        out.write_fourcc(b"movi");
        out.write_bytes(self.movi_buf.as_slice());

        out.write_fourcc(b"idx1");
        out.write_u32_le((self.index.len() * 16) as u32);
        for entry in &self.index {
            out.write_fourcc(&entry.chunk_id);
            out.write_u32_le(entry.flags);
            out.write_u32_le(entry.offset);
            out.write_u32_le(entry.size);
        }

        let total_riff_size = (out.len() - 8) as u32;
        out.patch_u32_le(riff_size_pos, total_riff_size)?;
        Ok(out.into_vec())
    }
}
