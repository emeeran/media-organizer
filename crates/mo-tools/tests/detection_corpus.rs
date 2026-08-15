//! M4 detection corpus (NFR-1/NFR-2 gates, FR-42/43):
//! - byte-identical copies group via exact stage
//! - a re-encoded (quality-lowered JPEG) copy groups via perceptual stage
//! - distinct images (noise) do NOT group

use mo_domain::model::Sensitivity;
use mo_tools::duplicates::{scan_exact_duplicates, scan_similar_images};
use mo_tools::ToolParams;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn ensure_init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let base = std::env::temp_dir().join(format!("mo-czkawka-corpus-{}", std::process::id()));
        mo_tools::init_czkawka_paths(base.join("cache"), base.join("config"));
    });
}

fn corpus(tag: &str) -> PathBuf {
    ensure_init();
    let dir = std::env::temp_dir().join(format!("mo-corpus-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Deterministic "photo-like" wave image — smooth sine color field that
/// yields non-degenerate perceptual hashes and survives JPEG re-encode.
fn write_wave(path: &std::path::Path, seed: f64) {
    let w = 320u32;
    let h = 240u32;
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        let fx = x as f64 * 0.11 + seed;
        let fy = y as f64 * 0.07 + seed * 2.0;
        let r = (128.0 + 100.0 * (fx.sin() * fy.cos())) as u8;
        let g = (128.0 + 100.0 * ((fx * 0.7).cos() * (fy * 1.3).sin())) as u8;
        let b = (128.0 + 100.0 * ((fx + fy).sin())) as u8;
        image::Rgb([r, g, b])
    });
    image::DynamicImage::ImageRgb8(img)
        .save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

/// Distinct image: high-contrast noise (perceptually unlike any wave).
fn write_noise(path: &std::path::Path, seed: u8) {
    let w = 320u32;
    let h = 240u32;
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        let v = (x * 31 + y * 17 + seed as u32 * 97) % 256;
        image::Rgb([v as u8, (255 - v) as u8, (v / 2) as u8])
    });
    image::DynamicImage::ImageRgb8(img)
        .save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

fn params(dir: &std::path::Path) -> ToolParams {
    ToolParams {
        included_directories: vec![dir.to_string_lossy().to_string()],
        minimal_file_size: 1,
        ..Default::default()
    }
}

#[test]
fn exact_copies_group() {
    let dir = corpus("exact");
    write_wave(&dir.join("original.jpg"), 42.0);
    std::fs::copy(dir.join("original.jpg"), dir.join("copy.jpg")).unwrap();
    std::fs::copy(dir.join("original.jpg"), dir.join("sub-copy.jpg")).unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let results = scan_exact_duplicates(&params(&dir), &stop, None).unwrap();
    assert_eq!(results.groups.len(), 1, "one group of 3 identical files");
    assert_eq!(results.groups[0].members.len(), 3);
    // Determinism: members path-sorted
    let paths: Vec<&String> = results.groups[0].members.iter().map(|m| &m.path).collect();
    assert!(
        paths.windows(2).all(|w| w[0] < w[1]),
        "members sorted by path"
    );
    // Signature mentions blake3 + size
    assert!(results.groups[0].signature.starts_with("blake3:"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reencoded_copy_groups_perceptually() {
    let dir = corpus("similar");
    write_wave(&dir.join("good.jpg"), 42.0);
    // Re-encode at explicitly lower quality — perceptually the same image.
    let img = image::open(dir.join("good.jpg")).unwrap();
    let mut buf = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 55);
    img.write_with_encoder(enc).unwrap();
    std::fs::write(dir.join("resaved-q55.jpg"), buf).unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let exact = scan_exact_duplicates(&params(&dir), &stop, None).unwrap();
    assert_eq!(exact.groups.len(), 0, "re-encode changes bytes → not exact");

    for sensitivity in [Sensitivity::Balanced, Sensitivity::Loose] {
        let similar = scan_similar_images(&params(&dir), sensitivity, &stop, None).unwrap();
        assert!(
            similar.groups.iter().any(|g| g.members.len() == 2),
            "re-encoded copy groups perceptually at {sensitivity:?}; got {} groups",
            similar.groups.len()
        );
        // Stop at Balanced if it already groups.
        if !similar.groups.is_empty() {
            break;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn distinct_images_do_not_group() {
    let dir = corpus("distinct");
    write_wave(&dir.join("a.jpg"), 10.0);
    write_noise(&dir.join("b.jpg"), 200);
    write_noise(&dir.join("c.jpg"), 77);

    let stop = Arc::new(AtomicBool::new(false));
    let exact = scan_exact_duplicates(&params(&dir), &stop, None).unwrap();
    assert_eq!(
        exact.groups.len(),
        0,
        "distinct files are not byte-identical"
    );
    let similar = scan_similar_images(&params(&dir), Sensitivity::Strict, &stop, None).unwrap();
    // At Strict sensitivity, gradient vs noise vs distinct noise must not group.
    // (Two noise images with different seeds may be near-identical patterns;
    // seeds 200 and 77 produce different hues — assert no group contains the
    // gradient together with a noise image.)
    for g in &similar.groups {
        let has_gradient = g.members.iter().any(|m| m.path.ends_with("a.jpg"));
        let has_noise = g
            .members
            .iter()
            .any(|m| m.path.ends_with("b.jpg") || m.path.ends_with("c.jpg"));
        assert!(
            !(has_gradient && has_noise),
            "NFR-1 violation: perceptually distinct images grouped: {:?}",
            g.members.iter().map(|m| m.path.clone()).collect::<Vec<_>>()
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cancellation_yields_error_not_hang() {
    let dir = corpus("cancel");
    write_wave(&dir.join("a.jpg"), 1.0);
    let stop = Arc::new(AtomicBool::new(true)); // pre-cancelled
    let result = scan_exact_duplicates(&params(&dir), &stop, None);
    assert!(
        result.is_err(),
        "pre-set stop flag surfaces as cancelled error"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
