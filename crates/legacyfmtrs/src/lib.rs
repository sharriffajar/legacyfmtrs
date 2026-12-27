#![forbid(unsafe_code)]
//! High-level safe Rust API for FLV, AVI, ASF, and NUT container demuxing, muxing, and inspection.

pub use legacyfmtrs_core::asf::{self, AsfFile};
pub use legacyfmtrs_core::avi::{self, AviFile, AviMuxStream, AviMuxer};
pub use legacyfmtrs_core::error::{Error, Result};
pub use legacyfmtrs_core::flv::{self, FlvFile, FlvMuxer};
pub use legacyfmtrs_core::nut::{self, NutFile};
pub use legacyfmtrs_core::types::{
    ContainerFormat, ContainerInfo, Limits, MetadataValue, StreamKind, TrackInfo,
};
pub use legacyfmtrs_core::{detect_format, inspect, inspect_with_limits};

/// Opens and parses an FLV container with default safety limits.
pub fn open_flv(data: &[u8]) -> Result<FlvFile<'_>> {
    flv::parse_flv(data, &Limits::default())
}

/// Opens and parses an AVI container with default safety limits.
pub fn open_avi(data: &[u8]) -> Result<AviFile<'_>> {
    avi::parse_avi(data, &Limits::default())
}

/// Opens and parses an ASF/WMV container header with default safety limits.
pub fn open_asf(data: &[u8]) -> Result<AsfFile> {
    asf::parse_asf(data, &Limits::default())
}

/// Scans and parses a NUT container with default safety limits.
pub fn open_nut(data: &[u8]) -> Result<NutFile> {
    nut::parse_nut(data, &Limits::default())
}
