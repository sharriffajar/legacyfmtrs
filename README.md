# legacyfmtrs

Clean-room, zero-dependency pure-Rust FLV, AVI, ASF/WMV, and NUT container engine (`fmt-legacy` target on the FFmpeg Rust rewrite map).

Dual-licensed under `MIT OR Apache-2.0`.

## Workspace Layout

| Crate / Directory | Role | Notes |
| --- | --- | --- |
| `crates/legacyfmtrs-core` | Core parsers, muxers, scanners, limits, and JSON summary | `#![forbid(unsafe_code)]`, zero external crates |
| `crates/legacyfmtrs` | High-level safe Rust API | `#![forbid(unsafe_code)]` |
| `crates/legacyfmtrs-capi` | C ABI shared library (`liblegacyfmtrs.so.0`) | `cdylib` only, 11 `legacyfmtrs_*` symbols, `catch_unwind` + null guards |
| `crates/legacyfmtrs-diff-test` | Real-corpus FFmpeg 6.1.1 / `ffprobe` parity test and benchmarks | Cleans up `/tmp` automatically |
| `crates/legacyfmtrs-web` | `wasm32-unknown-unknown` container inspector | Built to `web/legacyfmtrs_web.wasm` (107 KiB) |
| `web/index.html` | Obsidian `#070709` drag-and-drop browser inspector | Local-only, zero CDN dependencies |

## Supported Containers and Honest Scope

| Format | Demux / Parse | Mux | Notes |
| --- | --- | --- | --- |
| FLV (Flash Video) | Yes | Yes | 9-byte header, `PreviousTagSize` validation, Audio/Video/Script (`onMetaData` AMF0), H.264/HEVC/AV1/AAC/MP3 packet headers, extended 32-bit timestamps (`TimestampExtended`), Enhanced FLV FourCC headers |
| AVI (RIFF) | Yes | Yes | `RIFF`/`AVI `, `hdrl`/`avih`, `strl`/`strh`/`strf` (`BITMAPINFOHEADER` & `WAVEFORMATEX`), `INFO` metadata, `movi` chunks (`00dc`/`01wb`/... and `rec ` lists), `idx1` parser/writer, even-byte RIFF padding, LIST depth guards |
| ASF / WMV | Header parser | No | GUID-based Header Object, File Properties, Stream Properties (`BITMAPINFOHEADER` & `WAVEFORMATEX`), Content Description (UTF-16LE), Codec List, Data Object packet count peek |
| NUT | Startcode scanner + header parser | No | `nut/multimedia container\0` file ID, `MAIN`/`STREAM`/`SYNCPOINT`/`INDEX`/`INFO` startcode scan, `v`/`vb` varint reader, main & stream header extraction |

Out of scope in `0.1.0`:
- Full ASF Data Packet payload demuxing/muxing and ASF muxing
- NUT frame-code decoding, checksum verification, and NUT muxing
- OpenDML (`AVIX` / `indx`) extended AVI > 2 GiB support
- Codec bitstream decoding/encoding

## Verification

Tested against local `ffmpeg 6.1.1-3ubuntu5` / `ffprobe`:
- FLV (`H.264` 320x240 + `AAC` 44100 Hz stereo): exact match on format, codecs, dimensions, sample rate, channels, 209 packets, 5 keyframes
- FLV remux through `legacyfmtrs::FlvMuxer`: `ffprobe -v warning` returns 0 warnings and 0 errors (102,078 bytes, 209 packets)
- AVI (`mpeg4` 320x240 + `mp3` 44100 Hz stereo): exact match, 192 chunks, 7 keyframes
- AVI (`mpeg4` 160x120 + `pcm_s16le` 44100 Hz stereo): exact match, 137 chunks
- ASF (`wmv2` 320x240 + `wmav2` 44100 Hz stereo): exact match, 58 data packets
- NUT (`mpeg4` + `pcm_s16le`): `version=3`, 2 streams, 24 startcodes, 17 syncpoints
- Hardening fuzz suite: 26,000 malformed/mutated/truncated iterations, 0 panics, 0 hangs

## Benchmarks (Release Build, In-Memory)

Measured by `legacyfmtrs-diff-test` on the generated FFmpeg 6.1.1 corpus (single thread, `opt-level = 3`, `lto = true`):

| Operation | Throughput | Corpus Size | Iterations |
| --- | --- | --- | --- |
| FLV demux + inspect | 7,681.4 MB/s | 102,082 B | 500 |
| AVI demux + inspect (mp3) | 20,700.2 MB/s | 133,894 B | 500 |
| ASF header parse | 237,242.0 MB/s | 186,513 B | 1,000 |
| NUT startcode scan | 673.0 MB/s | 410,399 B | 200 |
| FLV mux (remux) | 4,409.2 MB/s | 102,082 B | 500 |

Note: ASF header parse only reads the header object and peeks at the Data Object packet count, so throughput reflects header-parse speed rather than full payload traversal.

## C ABI

Build the shared library with `cargo build --release -p legacyfmtrs-capi`:
- Output: `target/release/liblegacyfmtrs.so` (352 KiB)
- `SONAME`: `liblegacyfmtrs.so.0`
- `DT_NEEDED`: `libgcc_s.so.1`, `libc.so.6`, `ld-linux-x86-64.so.2`
- Header: `crates/legacyfmtrs-capi/include/legacyfmtrs.h`
- Exported symbols (11):
  `legacyfmtrs_abi_version`, `legacyfmtrs_detect_format`, `legacyfmtrs_handle_duration_ms`,
  `legacyfmtrs_handle_format`, `legacyfmtrs_handle_free`, `legacyfmtrs_handle_packet_count`,
  `legacyfmtrs_handle_stream_count`, `legacyfmtrs_handle_summary_json`, `legacyfmtrs_inspect`,
  `legacyfmtrs_status_message`, `legacyfmtrs_version_string`

## Building & Testing

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
cargo run --release -p legacyfmtrs-diff-test
cargo build --release -p legacyfmtrs-web --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/legacyfmtrs_web.wasm web/legacyfmtrs_web.wasm
```
