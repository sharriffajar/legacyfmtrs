use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use legacyfmtrs::flv::{self, FlvMuxer};
use legacyfmtrs::{inspect, ContainerFormat, StreamKind};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new() -> Self {
        let dir = PathBuf::from(format!("/tmp/legacyfmtrs-diff-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_ffmpeg(args: &[&str]) {
    let status = Command::new("ffmpeg")
        .args(args)
        .status()
        .expect("failed to execute ffmpeg");
    assert!(status.success(), "ffmpeg failed with args: {args:?}");
}

fn ffprobe_query(path: &Path, entries: &str) -> String {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            entries,
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(path)
        .output()
        .expect("failed to execute ffprobe");
    assert!(
        out.status.success(),
        "ffprobe failed on {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn ffprobe_warning_check(path: &Path) {
    let out = Command::new("ffprobe")
        .args(["-v", "warning", "-show_format", "-show_streams"])
        .arg(path)
        .output()
        .expect("failed to execute ffprobe warning check");
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(
        out.status.success(),
        "ffprobe failed on {}: {stderr}",
        path.display()
    );
    assert!(
        stderr.is_empty(),
        "ffprobe -v warning emitted warnings/errors on {}: {stderr}",
        path.display()
    );
}

fn bench_throughput(label: &str, bytes: &[u8], iters: usize, f: impl Fn(&[u8])) {
    // Warmup
    f(bytes);
    let start = Instant::now();
    for _ in 0..iters {
        f(bytes);
    }
    let elapsed = start.elapsed().as_secs_f64();
    let total_mb = (bytes.len() as f64 * iters as f64) / (1024.0 * 1024.0);
    let mb_s = if elapsed > 0.0 {
        total_mb / elapsed
    } else {
        0.0
    };
    println!(
        "BENCH {label}: {mb_s:.1} MB/s ({} bytes x {iters} in {elapsed:.3}s)",
        bytes.len()
    );
}

fn main() {
    let tmp = TempDirGuard::new();
    let flv_path = tmp.path().join("sample.flv");
    let flv_remux_path = tmp.path().join("remux.flv");
    let avi_mp3_path = tmp.path().join("sample_mp3.avi");
    let avi_pcm_path = tmp.path().join("sample_pcm.avi");
    let asf_path = tmp.path().join("sample.asf");
    let nut_path = tmp.path().join("sample.nut");

    println!(
        "Generating real FFmpeg 6.1.1 test corpus in {} ...",
        tmp.path().display()
    );

    // 1. Real FLV (H.264 + AAC)
    run_ffmpeg(&[
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=3:size=320x240:rate=25",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=3:sample_rate=44100",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-preset",
        "ultrafast",
        "-g",
        "25",
        "-c:a",
        "aac",
        "-ac",
        "2",
        "-b:a",
        "96k",
        flv_path.to_str().unwrap(),
    ]);

    // 2. Real AVI (mpeg4 + mp3)
    run_ffmpeg(&[
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=3:size=320x240:rate=25",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=3:sample_rate=44100",
        "-c:v",
        "mpeg4",
        "-q:v",
        "5",
        "-c:a",
        "libmp3lame",
        "-ac",
        "2",
        "-b:a",
        "96k",
        avi_mp3_path.to_str().unwrap(),
    ]);

    // 3. Real AVI (mpeg4 + pcm_s16le)
    run_ffmpeg(&[
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=2:size=160x120:rate=25",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=2:sample_rate=44100",
        "-c:v",
        "mpeg4",
        "-q:v",
        "5",
        "-c:a",
        "pcm_s16le",
        "-ac",
        "2",
        avi_pcm_path.to_str().unwrap(),
    ]);

    // 4. Real ASF (wmv2 + wmav2)
    run_ffmpeg(&[
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=3:size=320x240:rate=25",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=3:sample_rate=44100",
        "-c:v",
        "wmv2",
        "-b:v",
        "400k",
        "-c:a",
        "wmav2",
        "-ac",
        "2",
        "-b:a",
        "96k",
        asf_path.to_str().unwrap(),
    ]);

    // 5. Real NUT (mpeg4 + pcm_s16le)
    run_ffmpeg(&[
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=2:size=320x240:rate=25",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=2:sample_rate=44100",
        "-c:v",
        "mpeg4",
        "-q:v",
        "5",
        "-c:a",
        "pcm_s16le",
        "-ac",
        "2",
        nut_path.to_str().unwrap(),
    ]);

    // Verify FLV parity
    let flv_bytes = fs::read(&flv_path).expect("read sample.flv");
    let flv_info = inspect(&flv_bytes).expect("inspect sample.flv");
    let ff_flv_w: u32 = ffprobe_query(&flv_path, "stream=width")
        .lines()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let ff_flv_h: u32 = ffprobe_query(&flv_path, "stream=height")
        .lines()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let ff_flv_sr: u32 = ffprobe_query(&flv_path, "stream=sample_rate")
        .lines()
        .find(|l| !l.is_empty())
        .unwrap()
        .parse()
        .unwrap();
    let ff_flv_ch: u16 = ffprobe_query(&flv_path, "stream=channels")
        .lines()
        .find(|l| !l.is_empty())
        .unwrap()
        .parse()
        .unwrap();

    assert_eq!(flv_info.format, ContainerFormat::Flv);
    let flv_v = flv_info
        .tracks
        .iter()
        .find(|t| t.kind == StreamKind::Video)
        .unwrap();
    let flv_a = flv_info
        .tracks
        .iter()
        .find(|t| t.kind == StreamKind::Audio)
        .unwrap();
    assert_eq!(flv_v.width, Some(ff_flv_w));
    assert_eq!(flv_v.height, Some(ff_flv_h));
    assert_eq!(flv_v.codec, "h264");
    assert_eq!(flv_a.codec, "aac");
    assert_eq!(flv_a.sample_rate, Some(ff_flv_sr));
    assert_eq!(flv_a.channels, Some(ff_flv_ch));
    println!(
        "PARITY FLV OK: h264 {}x{}, aac {}Hz {}ch, {} packets, {} keyframes",
        ff_flv_w, ff_flv_h, ff_flv_sr, ff_flv_ch, flv_info.packet_count, flv_info.keyframe_count
    );

    // Remux FLV through legacyfmtrs::FlvMuxer and validate with ffprobe -v warning
    let parsed_flv = legacyfmtrs::open_flv(&flv_bytes).expect("parse sample.flv");
    let mut mux = FlvMuxer::new(parsed_flv.header.has_audio, parsed_flv.header.has_video);
    if !parsed_flv.metadata.is_empty() {
        mux.write_on_metadata(&parsed_flv.metadata)
            .expect("write onMetaData");
    }
    for tag in &parsed_flv.tags {
        if tag.tag_type == flv::TAG_AUDIO || tag.tag_type == flv::TAG_VIDEO {
            mux.write_tag(tag.tag_type, tag.timestamp, tag.data)
                .expect("write remuxed tag");
        }
    }
    let remux_bytes = mux.finish();
    fs::write(&flv_remux_path, &remux_bytes).expect("write remux.flv");
    ffprobe_warning_check(&flv_remux_path);
    let remux_info = inspect(&remux_bytes).expect("inspect remux.flv");
    assert_eq!(remux_info.packet_count, flv_info.packet_count);
    println!(
        "REMUX FLV OK: ffprobe -v warning = 0 warnings/errors ({} bytes, {} packets)",
        remux_bytes.len(),
        remux_info.packet_count
    );

    // Verify AVI (mpeg4 + mp3) parity
    let avi_mp3_bytes = fs::read(&avi_mp3_path).expect("read sample_mp3.avi");
    let avi_mp3_info = inspect(&avi_mp3_bytes).expect("inspect sample_mp3.avi");
    assert_eq!(avi_mp3_info.format, ContainerFormat::Avi);
    let avi_v = avi_mp3_info
        .tracks
        .iter()
        .find(|t| t.kind == StreamKind::Video)
        .unwrap();
    let avi_a = avi_mp3_info
        .tracks
        .iter()
        .find(|t| t.kind == StreamKind::Audio)
        .unwrap();
    assert_eq!(avi_v.width, Some(320));
    assert_eq!(avi_v.height, Some(240));
    assert_eq!(avi_a.codec, "mp3");
    assert_eq!(avi_a.sample_rate, Some(44100));
    assert_eq!(avi_a.channels, Some(2));
    println!(
        "PARITY AVI (mpeg4+mp3) OK: {} {}x{}, mp3 44100Hz 2ch, {} chunks, {} keyframes",
        avi_v.codec, 320, 240, avi_mp3_info.packet_count, avi_mp3_info.keyframe_count
    );

    // Verify AVI (mpeg4 + pcm_s16le) parity
    let avi_pcm_bytes = fs::read(&avi_pcm_path).expect("read sample_pcm.avi");
    let avi_pcm_info = inspect(&avi_pcm_bytes).expect("inspect sample_pcm.avi");
    assert_eq!(avi_pcm_info.format, ContainerFormat::Avi);
    let avi_pv = avi_pcm_info
        .tracks
        .iter()
        .find(|t| t.kind == StreamKind::Video)
        .unwrap();
    let avi_pa = avi_pcm_info
        .tracks
        .iter()
        .find(|t| t.kind == StreamKind::Audio)
        .unwrap();
    assert_eq!(avi_pv.width, Some(160));
    assert_eq!(avi_pv.height, Some(120));
    assert_eq!(avi_pa.codec, "pcm_s16le");
    assert_eq!(avi_pa.sample_rate, Some(44100));
    assert_eq!(avi_pa.channels, Some(2));
    println!(
        "PARITY AVI (mpeg4+pcm) OK: {} {}x{}, pcm_s16le 44100Hz 2ch, {} chunks",
        avi_pv.codec, 160, 120, avi_pcm_info.packet_count
    );

    // Verify ASF parity
    let asf_bytes = fs::read(&asf_path).expect("read sample.asf");
    let asf_info = inspect(&asf_bytes).expect("inspect sample.asf");
    assert_eq!(asf_info.format, ContainerFormat::Asf);
    assert_eq!(asf_info.tracks.len(), 2);
    let asf_v = asf_info
        .tracks
        .iter()
        .find(|t| t.kind == StreamKind::Video)
        .unwrap();
    let asf_a = asf_info
        .tracks
        .iter()
        .find(|t| t.kind == StreamKind::Audio)
        .unwrap();
    assert_eq!(asf_v.width, Some(320));
    assert_eq!(asf_v.height, Some(240));
    assert_eq!(asf_a.codec, "wmav2");
    assert_eq!(asf_a.sample_rate, Some(44100));
    assert_eq!(asf_a.channels, Some(2));
    println!(
        "PARITY ASF OK: {} {}x{}, {} 44100Hz 2ch, {} data packets",
        asf_v.codec, 320, 240, asf_a.codec, asf_info.packet_count
    );

    // Verify NUT scan
    let nut_bytes = fs::read(&nut_path).expect("read sample.nut");
    let nut_parsed = legacyfmtrs::open_nut(&nut_bytes).expect("parse sample.nut");
    assert!(nut_parsed.has_file_id);
    assert!(nut_parsed.main_header.is_some());
    assert!(!nut_parsed.startcodes.is_empty());
    println!(
        "PARITY NUT OK: version={:?}, streams={}, startcodes={}, syncpoints={}",
        nut_parsed.main_header.as_ref().map(|m| m.version),
        nut_parsed.streams.len(),
        nut_parsed.startcodes.len(),
        nut_parsed.syncpoint_count
    );

    // Throughput benchmarks
    bench_throughput("FLV demux+inspect", &flv_bytes, 500, |b| {
        let _ = inspect(b).unwrap();
    });
    bench_throughput("AVI demux+inspect (mp3)", &avi_mp3_bytes, 500, |b| {
        let _ = inspect(b).unwrap();
    });
    bench_throughput("ASF header parse", &asf_bytes, 1000, |b| {
        let _ = inspect(b).unwrap();
    });
    bench_throughput("NUT startcode scan", &nut_bytes, 200, |b| {
        let _ = inspect(b).unwrap();
    });
    bench_throughput("FLV mux (remux)", &flv_bytes, 500, |b| {
        let p = legacyfmtrs::open_flv(b).unwrap();
        let mut m = FlvMuxer::new(p.header.has_audio, p.header.has_video);
        for t in &p.tags {
            if t.tag_type == flv::TAG_AUDIO || t.tag_type == flv::TAG_VIDEO {
                let _ = m.write_tag(t.tag_type, t.timestamp, t.data);
            }
        }
        let _ = m.finish();
    });

    println!("All parity checks and benchmarks passed. Cleaning up temp dir.");
}
