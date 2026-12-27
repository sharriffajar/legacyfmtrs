//! NUT multimedia container startcode scanner and header parser.

use crate::error::{Error, Result};
use crate::io::{fourcc_to_string, Reader};
use crate::types::{ContainerFormat, ContainerInfo, Limits, StreamKind, TrackInfo};

pub const NUT_FILE_ID: &[u8] = b"nut/multimedia container\0";

pub const MAIN_STARTCODE: u64 = 0x4E4D_7A56_1F5F_04AD;
pub const STREAM_STARTCODE: u64 = 0x4E53_1140_5BF2_F9DB;
pub const SYNCPOINT_STARTCODE: u64 = 0x4E4B_E4AD_EECA_4569;
pub const INDEX_STARTCODE: u64 = 0x4E58_DD67_2F23_E64E;
pub const INFO_STARTCODE: u64 = 0x4E49_AB68_B596_BA78;

/// Kind of NUT packet startcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NutStartcodeKind {
    Main,
    Stream,
    Syncpoint,
    Index,
    Info,
}

impl NutStartcodeKind {
    pub fn from_u64(v: u64) -> Option<Self> {
        match v {
            MAIN_STARTCODE => Some(Self::Main),
            STREAM_STARTCODE => Some(Self::Stream),
            SYNCPOINT_STARTCODE => Some(Self::Syncpoint),
            INDEX_STARTCODE => Some(Self::Index),
            INFO_STARTCODE => Some(Self::Info),
            _ => None,
        }
    }
}

/// A scanned NUT startcode position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NutStartcodeHit {
    pub kind: NutStartcodeKind,
    pub offset: usize,
    pub forward_ptr: u64,
}

/// Parsed NUT main header fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NutMainHeader {
    pub version: u64,
    pub stream_count: u64,
    pub max_distance: u64,
    pub time_base_count: u64,
}

/// Parsed NUT stream header summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NutStreamHeader {
    pub stream_id: u64,
    pub stream_class: u64,
    pub fourcc: [u8; 4],
    pub time_base_id: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
}

/// Complete scanned NUT container view.
#[derive(Debug, Clone)]
pub struct NutFile {
    pub has_file_id: bool,
    pub main_header: Option<NutMainHeader>,
    pub streams: Vec<NutStreamHeader>,
    pub startcodes: Vec<NutStartcodeHit>,
    pub syncpoint_count: u64,
    pub warnings: Vec<String>,
}

/// Returns true if `data` starts with the NUT file ID string.
pub fn probe(data: &[u8]) -> bool {
    data.len() >= NUT_FILE_ID.len() && &data[..NUT_FILE_ID.len()] == NUT_FILE_ID
}

/// Compile-time Boyer-Moore-Horspool 8-byte skip table for all 5 NUT startcodes.
///
/// For any byte `b`, `NUT_BMH_SKIP[b]` is the minimum shift distance `7 - j`
/// across positions `j in 0..7` of all five 8-byte startcodes, or `8` if `b`
/// does not appear in the first 7 bytes of any startcode. This guarantees a
/// valid startcode can never be skipped.
const NUT_BMH_SKIP: [u8; 256] = {
    let patterns: [[u8; 8]; 5] = [
        MAIN_STARTCODE.to_be_bytes(),
        STREAM_STARTCODE.to_be_bytes(),
        SYNCPOINT_STARTCODE.to_be_bytes(),
        INDEX_STARTCODE.to_be_bytes(),
        INFO_STARTCODE.to_be_bytes(),
    ];
    let mut table = [8u8; 256];
    let mut p = 0;
    while p < patterns.len() {
        let mut j = 0;
        while j < 7 {
            let b = patterns[p][j] as usize;
            let shift = (7 - j) as u8;
            if shift < table[b] {
                table[b] = shift;
            }
            j += 1;
        }
        p += 1;
    }
    table
};

/// Reads a NUT unsigned variable-length integer (`v`).
pub fn read_v(r: &mut Reader<'_>) -> Result<u64> {
    let mut val = 0u64;
    for _ in 0..10 {
        let b = r.read_u8("nut varint")?;
        if val > (u64::MAX >> 7) {
            return Err(Error::Overflow("nut varint overflow"));
        }
        val = (val << 7) | u64::from(b & 0x7F);
        if (b & 0x80) == 0 {
            return Ok(val);
        }
    }
    Err(Error::Malformed("NUT varint exceeds 10 bytes"))
}

/// Reads a NUT length-prefixed byte string (`vb`).
fn read_vb<'a>(r: &mut Reader<'a>, limits: &Limits) -> Result<&'a [u8]> {
    let len_u64 = read_v(r)?;
    if len_u64 > limits.max_blob_bytes as u64 {
        return Err(Error::LimitExceeded("NUT vb field too large"));
    }
    r.read_bytes(len_u64 as usize, "nut vb payload")
}

/// Scans `data` for NUT startcodes using a safe BMH 8-byte skip loop and parses headers.
pub fn parse_nut(data: &[u8], limits: &Limits) -> Result<NutFile> {
    let has_file_id = probe(data);
    if !has_file_id {
        return Err(Error::InvalidSignature("expected nut/multimedia container"));
    }

    let mut nut = NutFile {
        has_file_id,
        main_header: None,
        streams: Vec::new(),
        startcodes: Vec::new(),
        syncpoint_count: 0,
        warnings: Vec::new(),
    };

    let len = data.len();
    let mut pos = NUT_FILE_ID.len();
    while pos + 8 <= len {
        // Fast Boyer-Moore-Horspool skip on the 8th byte of the candidate window.
        let last = data[pos + 7];
        let kind = match last {
            0xAD | 0xDB | 0x69 | 0x4E | 0x78 => {
                let sc = u64::from_be_bytes([
                    data[pos],
                    data[pos + 1],
                    data[pos + 2],
                    data[pos + 3],
                    data[pos + 4],
                    data[pos + 5],
                    data[pos + 6],
                    last,
                ]);
                NutStartcodeKind::from_u64(sc)
            }
            _ => None,
        };
        let Some(kind) = kind else {
            pos += NUT_BMH_SKIP[last as usize] as usize;
            continue;
        };

        if nut.startcodes.len() >= limits.max_objects {
            nut.warnings
                .push("NUT startcode scan hit max_objects limit".to_string());
            break;
        }

        let mut r = Reader::new(&data[pos + 8..]);
        let forward_ptr = match read_v(&mut r) {
            Ok(v) => v,
            Err(_) => {
                nut.warnings.push("truncated NUT forward_ptr".to_string());
                break;
            }
        };
        let header_consumed = r.pos();
        // Spec: if forward_ptr > 4096, a 4-byte header checksum follows forward_ptr.
        let body_start_rel = if forward_ptr > 4096 {
            header_consumed + 4
        } else {
            header_consumed
        };
        let body_abs = match (pos + 8).checked_add(body_start_rel) {
            Some(v) => v,
            None => {
                nut.warnings.push("NUT body offset overflow".to_string());
                break;
            }
        };
        let payload_len = forward_ptr.saturating_sub(4).min(len as u64) as usize;

        nut.startcodes.push(NutStartcodeHit {
            kind,
            offset: pos,
            forward_ptr,
        });
        if kind == NutStartcodeKind::Syncpoint {
            nut.syncpoint_count += 1;
        }

        if body_abs <= len {
            let avail = len - body_abs;
            let clamped = payload_len.min(avail);
            let body = &data[body_abs..body_abs + clamped];
            match kind {
                NutStartcodeKind::Main if nut.main_header.is_none() => {
                    if let Ok(mh) = parse_main_header(body) {
                        nut.main_header = Some(mh);
                    }
                }
                NutStartcodeKind::Stream if nut.streams.len() < limits.max_streams => {
                    if let Ok(sh) = parse_stream_header(body, limits) {
                        nut.streams.push(sh);
                    }
                }
                _ => {}
            }
        }

        // Advance safely (guarantee forward progress >= 1 byte, immune to 32-bit truncation).
        let step = 8u64
            .saturating_add(body_start_rel as u64)
            .saturating_add(forward_ptr);
        if step == 0 || (pos as u64).saturating_add(step) >= len as u64 {
            break;
        }
        pos += step as usize;
    }

    Ok(nut)
}

fn parse_main_header(body: &[u8]) -> Result<NutMainHeader> {
    let mut r = Reader::new(body);
    let version = read_v(&mut r)?;
    let _minor = if version > 3 { read_v(&mut r)? } else { 0 };
    let stream_count = read_v(&mut r)?;
    let max_distance = read_v(&mut r)?;
    let time_base_count = read_v(&mut r)?;
    Ok(NutMainHeader {
        version,
        stream_count,
        max_distance,
        time_base_count,
    })
}

fn parse_stream_header(body: &[u8], limits: &Limits) -> Result<NutStreamHeader> {
    let mut r = Reader::new(body);
    let stream_id = read_v(&mut r)?;
    let stream_class = read_v(&mut r)?;
    let fcc_bytes = read_vb(&mut r, limits)?;
    let mut fourcc = [0u8; 4];
    for (dst, src) in fourcc.iter_mut().zip(fcc_bytes.iter()) {
        *dst = *src;
    }
    let time_base_id = read_v(&mut r)?;
    let _msb_pts_shift = read_v(&mut r)?;
    let _max_pts_distance = read_v(&mut r)?;
    let _decode_delay = read_v(&mut r)?;
    let _stream_flags = read_v(&mut r)?;
    let _codec_specific = read_vb(&mut r, limits)?;

    let (mut width, mut height, mut sample_rate, mut channels) = (None, None, None, None);
    if stream_class == 0 {
        // Video stream
        if let (Ok(w), Ok(h)) = (read_v(&mut r), read_v(&mut r)) {
            width = Some(w as u32);
            height = Some(h as u32);
        }
    } else if stream_class == 1 {
        // Audio stream
        let num = read_v(&mut r);
        let den = read_v(&mut r);
        let ch = read_v(&mut r);
        if let (Ok(n), Ok(d), Ok(c)) = (num, den, ch) {
            sample_rate = n.checked_div(d).map(|v| v as u32);
            channels = Some(c as u16);
        }
    }

    Ok(NutStreamHeader {
        stream_id,
        stream_class,
        fourcc,
        time_base_id,
        width,
        height,
        sample_rate,
        channels,
    })
}

/// Converts a parsed `NutFile` into the unified `ContainerInfo` summary.
pub fn to_container_info(nut: &NutFile, file_size: usize) -> ContainerInfo {
    let tracks = nut
        .streams
        .iter()
        .map(|s| {
            let kind = match s.stream_class {
                0 => StreamKind::Video,
                1 => StreamKind::Audio,
                2 => StreamKind::Subtitle,
                3 => StreamKind::Data,
                _ => StreamKind::Unknown,
            };
            TrackInfo {
                index: s.stream_id as u32,
                kind,
                codec: fourcc_to_string(s.fourcc).to_ascii_lowercase(),
                fourcc: Some(s.fourcc),
                width: s.width,
                height: s.height,
                sample_rate: s.sample_rate,
                channels: s.channels,
                bits_per_sample: None,
                frame_rate: None,
                bitrate: None,
            }
        })
        .collect();

    ContainerInfo {
        format: ContainerFormat::Nut,
        file_size,
        duration_ms: None,
        tracks,
        packet_count: nut.startcodes.len() as u64,
        keyframe_count: nut.syncpoint_count,
        metadata: Vec::new(),
        warnings: nut.warnings.clone(),
    }
}
