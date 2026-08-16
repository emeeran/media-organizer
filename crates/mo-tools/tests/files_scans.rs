//! M5 gates: clean/health tool corpus + video similarity (FR-44/45).

use mo_domain::model::Sensitivity;
use mo_tools::files_scans::*;
use mo_tools::{duplicates, ToolParams};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn ensure_init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let base =
            std::env::temp_dir().join(format!("mo-czkawka-fs-{pid}", pid = std::process::id()));
        mo_tools::init_czkawka_paths(base.join("cache"), base.join("config"));
    });
}

fn scratch(tag: &str) -> PathBuf {
    ensure_init();
    let dir = std::env::temp_dir().join(format!("mo-fs-{tag}-{pid}", pid = std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn params(dir: &std::path::Path) -> ToolParams {
    ToolParams {
        included_directories: vec![dir.to_string_lossy().to_string()],
        minimal_file_size: 1,
        ..Default::default()
    }
}

fn stop() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

#[test]
fn empty_folders_and_files_detected() {
    let dir = scratch("empty");
    std::fs::create_dir_all(dir.join("hollow")).unwrap();
    std::fs::create_dir_all(dir.join("full")).unwrap();
    std::fs::write(dir.join("full/data.bin"), b"x").unwrap();
    std::fs::write(dir.join("zero.bin"), b"").unwrap();

    let folders = scan_empty_folders(&params(&dir), &stop(), None).unwrap();
    let files = scan_empty_files(&params(&dir), &stop(), None).unwrap();
    assert_eq!(folders.len(), 1, "only 'hollow' is empty");
    assert!(folders[0].path.ends_with("hollow"));
    assert_eq!(files.len(), 1, "zero.bin is an empty file");
    assert!(files[0].path.ends_with("zero.bin"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn temporary_files_detected() {
    let dir = scratch("temp");
    std::fs::write(dir.join("a.tmp"), b"x").unwrap();
    std::fs::write(dir.join("b.part"), b"x").unwrap();
    std::fs::write(dir.join("keep.txt"), b"x").unwrap();
    let temps = scan_temporary_files(&params(&dir), &stop(), None).unwrap();
    let names: Vec<&str> = temps.iter().map(|e| e.path.as_str()).collect();
    assert!(names.iter().any(|p| p.ends_with("a.tmp")));
    assert!(names.iter().any(|p| p.ends_with("b.part")));
    assert!(!names.iter().any(|p| p.ends_with("keep.txt")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn invalid_symlinks_detected() {
    let dir = scratch("links");
    std::fs::write(dir.join("real.txt"), b"x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("missing.txt"), dir.join("dangling")).unwrap();
    let links = scan_invalid_symlinks(&params(&dir), &stop(), None).unwrap();
    #[cfg(unix)]
    assert_eq!(links.len(), 1);
    #[cfg(unix)]
    assert!(links[0].path.ends_with("dangling"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bad_extensions_detected() {
    let dir = scratch("badext");
    // JPEG bytes with a .txt extension — content/extension mismatch.
    let jpeg: Vec<u8> = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F'];
    std::fs::write(dir.join("photo.txt"), &jpeg).unwrap();
    std::fs::write(dir.join("plain.txt"), b"just text").unwrap();
    let bad = scan_bad_extensions(&params(&dir), &stop(), None).unwrap();
    assert!(
        bad.iter().any(|e| e.path.ends_with("photo.txt")),
        "JPEG-in-.txt must be flagged; got {:?}",
        bad.iter().map(|e| e.path.clone()).collect::<Vec<_>>()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn big_files_ranked() {
    let dir = scratch("big");
    std::fs::write(dir.join("small.bin"), vec![0u8; 100]).unwrap();
    std::fs::write(dir.join("big.bin"), vec![0u8; 10_000]).unwrap();
    let p = ToolParams {
        included_directories: vec![dir.to_string_lossy().to_string()],
        minimal_file_size: 1,
        big_files_n: Some(1),
        ..Default::default()
    };
    let big = scan_big_files(&p, &stop(), None).unwrap();
    assert_eq!(big.len(), 1);
    assert!(big[0].path.ends_with("big.bin"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reencoded_video_groups() {
    let ffmpeg = which_ffmpeg();
    if ffmpeg.is_none() {
        eprintln!("SKIP: ffmpeg not on PATH (optional runtime dep, ADR-14)");
        return;
    }
    let dir = scratch("videos");
    // Generate a 6s test clip and a re-encoded (different codec params) copy.
    let ok = |args: &[&str]| {
        std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error"])
            .args(args)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    let src = dir.join("clip.mp4").to_string_lossy().to_string();
    let copy = dir.join("clip-reencoded.mp4").to_string_lossy().to_string();
    assert!(
        ok(&[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=6:size=320x240:rate=15",
            "-pix_fmt",
            "yuv420p",
            &src
        ]),
        "generate src"
    );
    assert!(
        ok(&["-i", &src, "-vcodec", "libx264", "-crf", "30", "-an", &copy]),
        "re-encode"
    );
    // distinct clip with different content
    let other = dir.join("other.mp4").to_string_lossy().to_string();
    assert!(ok(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=duration=6:size=320x240:rate=15",
        "-pix_fmt",
        "yuv420p",
        &other
    ]));

    let results = scan_similar_videos(&params(&dir), &stop(), None).unwrap();
    assert!(
        results.groups.iter().any(|g| g.members.len() == 2),
        "re-encoded copy groups; got {} groups: {:?}",
        results.groups.len(),
        results
            .groups
            .iter()
            .map(|g| g.members.iter().map(|m| m.path.clone()).collect::<Vec<_>>())
            .collect::<Vec<_>>()
    );
    for g in &results.groups {
        let has_other = g.members.iter().any(|m| m.path.ends_with("other.mp4"));
        let has_pair = g.members.iter().any(|m| m.path.ends_with("clip.mp4"));
        assert!(
            !(has_other && has_pair),
            "NFR-1: distinct video content grouped with the pair"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn which_ffmpeg() -> Option<()> {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|_| ())
}

// Sensitivity is referenced to keep the import honest for future tuning.
#[allow(dead_code)]
fn _sensitivity_alive(s: Sensitivity) -> Sensitivity {
    s
}

// duplicates module referenced for doc-cohesion in this test file.
#[allow(dead_code)]
fn _dup_alive() {
    let _ = duplicates::scan_exact_duplicates;
}
