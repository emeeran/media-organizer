//! M7 gate: bad-names + exif-remover + same-music wrappers smoke tests.

use mo_tools::files_scans::{exif_remover_non_destructive, scan_bad_names};
use mo_tools::ToolParams;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn ensure_init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let base = std::env::temp_dir().join(format!("mo-czkawka-m7-{}", std::process::id()));
        mo_tools::init_czkawka_paths(base.join("cache"), base.join("config"));
    });
}

fn scratch(tag: &str) -> PathBuf {
    ensure_init();
    let dir = std::env::temp_dir().join(format!("mo-m7-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn params(dir: &std::path::Path) -> ToolParams {
    ToolParams {
        included_directories: vec![dir.to_string_lossy().to_string()],
        minimal_file_size: 0,
        ..Default::default()
    }
}

fn stop() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

#[test]
fn bad_names_flagged() {
    let dir = scratch("names");
    std::fs::write(dir.join(" leading space.jpg"), b"x").unwrap();
    std::fs::write(dir.join("emoji_😀.jpg"), b"x").unwrap();
    std::fs::write(dir.join("UPPER.JPG"), b"x").unwrap();
    std::fs::write(dir.join("clean-name.jpg"), b"x").unwrap();

    let bad = scan_bad_names(&params(&dir), &stop(), None).unwrap();
    let flagged: Vec<&str> = bad.iter().map(|e| e.path.as_str()).collect();
    assert!(
        flagged.iter().any(|p| p.contains(" leading space.jpg")),
        "leading space flagged: {flagged:?}"
    );
    assert!(
        flagged.iter().any(|p| p.contains("UPPER.JPG")),
        "uppercase extension flagged: {flagged:?}"
    );
    assert!(
        !flagged.iter().any(|p| p.contains("clean-name.jpg")),
        "clean name not flagged: {flagged:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn exif_remover_writes_copies_and_keeps_originals() {
    let dir = scratch("exif");
    let src = dir.join("in.jpg");
    let img = image::RgbImage::from_fn(64, 64, |x, _| image::Rgb([(x * 4) as u8, 90, 120]));
    image::DynamicImage::ImageRgb8(img)
        .save_with_format(&src, image::ImageFormat::Jpeg)
        .unwrap();
    let original = std::fs::read(&src).unwrap();

    let out = dir.join("cleaned");
    let written = exif_remover_non_destructive(
        &params(dir.join("in.jpg").parent().unwrap()),
        &out,
        &stop(),
        None,
    )
    .unwrap();
    assert_eq!(written.len(), 1);
    let copy = std::fs::read(out.join("in.jpg")).unwrap();
    assert!(!copy.is_empty());
    // FR-52: original untouched
    assert_eq!(
        std::fs::read(&src).unwrap(),
        original,
        "original must not change"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sanitize_pairs_with_bad_names() {
    // The three rename styles from the domain port round-trip a flagged name.
    use mo_domain::utilities::sanitize_filename;
    assert_eq!(
        sanitize_filename(" leading space.jpg", "spaces_to_underscores").unwrap(),
        "_leading_space.jpg"
    );
    assert_eq!(
        sanitize_filename("UPPER.JPG", "lowercase").unwrap(),
        "upper.jpg"
    );
    let _ = std::fs::remove_dir_all(scratch("pair"));
}
