use std::fmt;

use crate::io::{fourcc_to_string, json_escape};

/// Supported legacy container formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContainerFormat {
    Flv,
    Avi,
    Asf,
    Nut,
}

impl ContainerFormat {
    pub fn as_str(&self) -> &'static str {
        match self {
            ContainerFormat::Flv => "flv",
            ContainerFormat::Avi => "avi",
            ContainerFormat::Asf => "asf",
            ContainerFormat::Nut => "nut",
        }
    }

    pub fn code(&self) -> u32 {
        match self {
            ContainerFormat::Flv => 1,
            ContainerFormat::Avi => 2,
            ContainerFormat::Asf => 3,
            ContainerFormat::Nut => 4,
        }
    }
}

impl fmt::Display for ContainerFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Safety limits applied during parsing and scanning to prevent OOM and infinite loops.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Maximum number of tags/packets/chunks collected.
    pub max_packets: usize,
    /// Maximum number of streams accepted.
    pub max_streams: usize,
    /// Maximum recursion depth for RIFF LIST or AMF0 containers.
    pub max_depth: usize,
    /// Maximum number of entries in an AMF0 array/object or AVI idx1 table.
    pub max_entries: usize,
    /// Maximum number of ASF header objects or NUT startcodes scanned.
    pub max_objects: usize,
    /// Maximum size in bytes accepted for a single metadata string or extradata blob.
    pub max_blob_bytes: usize,
    /// Whether FLV `PreviousTagSize` mismatches are treated as hard errors.
    pub strict_prev_tag_size: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_packets: 1_000_000,
            max_streams: 256,
            max_depth: 16,
            max_entries: 200_000,
            max_objects: 65_536,
            max_blob_bytes: 16 * 1024 * 1024,
            strict_prev_tag_size: true,
        }
    }
}

/// Media stream kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
    Data,
    Unknown,
}

impl StreamKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            StreamKind::Video => "video",
            StreamKind::Audio => "audio",
            StreamKind::Subtitle => "subtitle",
            StreamKind::Data => "data",
            StreamKind::Unknown => "unknown",
        }
    }
}

/// Unified metadata value (used across AMF0, AVI INFO, ASF Content Description).
#[derive(Debug, Clone, PartialEq)]
pub enum MetadataValue {
    Number(f64),
    Bool(bool),
    String(String),
    Null,
    Undefined,
    Object(Vec<(String, MetadataValue)>),
    Array(Vec<MetadataValue>),
    Date { millis: f64, tz_offset: i16 },
    Reference(u16),
}

impl MetadataValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            MetadataValue::Number(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            MetadataValue::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            MetadataValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

/// Normalized track/stream summary across all four containers.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackInfo {
    pub index: u32,
    pub kind: StreamKind,
    pub codec: String,
    pub fourcc: Option<[u8; 4]>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub bits_per_sample: Option<u16>,
    pub frame_rate: Option<f64>,
    pub bitrate: Option<u32>,
}

/// Unified container inspection summary.
#[derive(Debug, Clone)]
pub struct ContainerInfo {
    pub format: ContainerFormat,
    pub file_size: usize,
    pub duration_ms: Option<f64>,
    pub tracks: Vec<TrackInfo>,
    pub packet_count: u64,
    pub keyframe_count: u64,
    pub metadata: Vec<(String, MetadataValue)>,
    pub warnings: Vec<String>,
}

impl ContainerInfo {
    /// Emits a compact, valid JSON representation with no external crates.
    pub fn to_json(&self) -> String {
        let mut s = String::with_capacity(512);
        s.push('{');
        s.push_str(&format!(
            "\"format\":\"{}\",\"file_size\":{},\"packet_count\":{},\"keyframe_count\":{},",
            self.format.as_str(),
            self.file_size,
            self.packet_count,
            self.keyframe_count,
        ));
        match self.duration_ms {
            Some(d) if d.is_finite() => s.push_str(&format!("\"duration_ms\":{d:.3},")),
            _ => s.push_str("\"duration_ms\":null,"),
        }

        s.push_str("\"tracks\":[");
        for (i, t) in self.tracks.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            s.push('{');
            s.push_str(&format!(
                "\"index\":{},\"kind\":\"{}\",\"codec\":\"{}\"",
                t.index,
                t.kind.as_str(),
                json_escape(&t.codec),
            ));
            if let Some(fcc) = t.fourcc {
                s.push_str(&format!(
                    ",\"fourcc\":\"{}\"",
                    json_escape(&fourcc_to_string(fcc))
                ));
            }
            if let Some(w) = t.width {
                s.push_str(&format!(",\"width\":{w}"));
            }
            if let Some(h) = t.height {
                s.push_str(&format!(",\"height\":{h}"));
            }
            if let Some(sr) = t.sample_rate {
                s.push_str(&format!(",\"sample_rate\":{sr}"));
            }
            if let Some(ch) = t.channels {
                s.push_str(&format!(",\"channels\":{ch}"));
            }
            if let Some(bps) = t.bits_per_sample {
                s.push_str(&format!(",\"bits_per_sample\":{bps}"));
            }
            if let Some(fps) = t.frame_rate {
                if fps.is_finite() {
                    s.push_str(&format!(",\"frame_rate\":{fps:.4}"));
                }
            }
            if let Some(br) = t.bitrate {
                s.push_str(&format!(",\"bitrate\":{br}"));
            }
            s.push('}');
        }
        s.push_str("],\"metadata\":{");
        let mut first = true;
        for (k, v) in &self.metadata {
            if !first {
                s.push(',');
            }
            first = false;
            s.push('"');
            s.push_str(&json_escape(k));
            s.push_str("\":");
            write_metadata_json(&mut s, v);
        }
        s.push_str("},\"warnings\":[");
        for (i, w) in self.warnings.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            s.push('"');
            s.push_str(&json_escape(w));
            s.push('"');
        }
        s.push_str("]}");
        s
    }
}

fn write_metadata_json(s: &mut String, v: &MetadataValue) {
    match v {
        MetadataValue::Number(n) if n.is_finite() => s.push_str(&format!("{n:.6}")),
        MetadataValue::Number(_) => s.push_str("null"),
        MetadataValue::Bool(b) => s.push_str(if *b { "true" } else { "false" }),
        MetadataValue::String(text) => {
            s.push('"');
            s.push_str(&json_escape(text));
            s.push('"');
        }
        MetadataValue::Null | MetadataValue::Undefined => s.push_str("null"),
        MetadataValue::Object(entries) => {
            s.push('{');
            for (i, (k, val)) in entries.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push('"');
                s.push_str(&json_escape(k));
                s.push_str("\":");
                write_metadata_json(s, val);
            }
            s.push('}');
        }
        MetadataValue::Array(items) => {
            s.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                write_metadata_json(s, item);
            }
            s.push(']');
        }
        MetadataValue::Date { millis, .. } if millis.is_finite() => {
            s.push_str(&format!("{millis:.3}"));
        }
        MetadataValue::Date { .. } => s.push_str("null"),
        MetadataValue::Reference(r) => s.push_str(&format!("{r}")),
    }
}
