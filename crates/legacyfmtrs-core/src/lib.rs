#![forbid(unsafe_code)]
//! Zero-dependency pure-Rust FLV, AVI, ASF, and NUT container core engine.

pub mod asf;
pub mod avi;
pub mod error;
pub mod flv;
pub mod io;
pub mod nut;
pub mod types;

pub use error::{Error, Result};
pub use types::{ContainerFormat, ContainerInfo, Limits, MetadataValue, StreamKind, TrackInfo};

/// Auto-detects the container format from the leading bytes of `data`.
pub fn detect_format(data: &[u8]) -> Option<ContainerFormat> {
    if flv::probe(data) {
        Some(ContainerFormat::Flv)
    } else if avi::probe(data) {
        Some(ContainerFormat::Avi)
    } else if asf::probe(data) {
        Some(ContainerFormat::Asf)
    } else if nut::probe(data) {
        Some(ContainerFormat::Nut)
    } else {
        None
    }
}

/// Auto-detects and inspects a container using default safety limits.
pub fn inspect(data: &[u8]) -> Result<ContainerInfo> {
    inspect_with_limits(data, &Limits::default())
}

/// Auto-detects and inspects a container using explicit safety limits.
pub fn inspect_with_limits(data: &[u8], limits: &Limits) -> Result<ContainerInfo> {
    match detect_format(data) {
        Some(ContainerFormat::Flv) => {
            let flv = flv::parse_flv(data, limits)?;
            Ok(flv::to_container_info(&flv, data.len()))
        }
        Some(ContainerFormat::Avi) => {
            let avi = avi::parse_avi(data, limits)?;
            Ok(avi::to_container_info(&avi, data.len()))
        }
        Some(ContainerFormat::Asf) => {
            let asf = asf::parse_asf(data, limits)?;
            Ok(asf::to_container_info(&asf, data.len()))
        }
        Some(ContainerFormat::Nut) => {
            let nut = nut::parse_nut(data, limits)?;
            Ok(nut::to_container_info(&nut, data.len()))
        }
        None => Err(Error::UnknownFormat),
    }
}
