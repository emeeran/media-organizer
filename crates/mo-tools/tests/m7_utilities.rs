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
    let report = exif_remover_non_destructive(
        &params(dir.join("in.jpg").parent().unwrap()),
        &out,
        &stop(),
        None,
    )
    .unwrap();
    assert_eq!(report.written.len(), 1);
    assert!(report.skipped.is_empty());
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

fn sample_jpeg(dir: &std::path::Path, name: &str) {
    std::fs::create_dir_all(dir).unwrap();
    let img = image::RgbImage::from_fn(64, 64, |x, _| image::Rgb([(x * 4) as u8, 90, 120]));
    image::DynamicImage::ImageRgb8(img)
        .save_with_format(dir.join(name), image::ImageFormat::Jpeg)
        .unwrap();
}

#[test]
fn exif_remover_mirrors_the_tree_so_same_named_files_survive() {
    // The output used to be flat, so a/travel.jpg and b/travel.jpg both wrote
    // to cleaned/travel.jpg and the second silently replaced the first.
    let dir = scratch("exif-tree");
    sample_jpeg(&dir.join("a"), "travel.jpg");
    sample_jpeg(&dir.join("b"), "travel.jpg");

    let out = dir.join("cleaned");
    let report = exif_remover_non_destructive(&params(&dir), &out, &stop(), None).unwrap();

    assert_eq!(
        report.written.len(),
        2,
        "both copies must survive: {:?}",
        report.written
    );
    assert!(out.join("a/travel.jpg").is_file());
    assert!(out.join("b/travel.jpg").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn exif_remover_skips_unreadable_instead_of_aborting_the_strip() {
    // One corrupt JPEG used to fail the whole command with UnreadableMedia.
    let dir = scratch("exif-skip");
    sample_jpeg(&dir, "good.jpg");
    std::fs::write(dir.join("corrupt.jpg"), b"not a jpeg at all").unwrap();

    let out = dir.join("cleaned");
    let report = exif_remover_non_destructive(&params(&dir), &out, &stop(), None).unwrap();

    assert_eq!(report.written.len(), 1, "good file still stripped");
    assert_eq!(report.skipped.len(), 1, "bad file reported, not fatal");
    assert!(report.skipped[0].ends_with("corrupt.jpg"));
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

#[test]
fn exif_remover_never_clobbers_a_previous_run_copy() {
    // `unique_in_dir` used to consult only the in-memory claim set, which
    // starts empty per run — a second run into the same output dir silently
    // replaced the first run's copies, and the strip has no inverse to
    // restore them from.
    let dir = scratch("exif-rerun");
    sample_jpeg(&dir, "a.jpg");
    let out = dir.join("cleaned");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("a.jpg"), b"previous run's copy").unwrap();

    let report = exif_remover_non_destructive(&params(&dir), &out, &stop(), None).unwrap();

    assert_eq!(report.written.len(), 1);
    assert_eq!(
        std::fs::read(out.join("a.jpg")).unwrap(),
        b"previous run's copy",
        "pre-existing copy must not be replaced"
    );
    assert!(
        out.join("a (2).jpg").is_file(),
        "new copy goes to the next free name: {:?}",
        report.written
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn exif_remover_never_re_strips_its_own_output() {
    // The walk used to descend into output_dir when it lived inside a scanned
    // root, so every run re-encoded the previous run's JPEGs — generational
    // loss piling up under output/<rel>. Re-stripping the SOURCES into fresh
    // names is fine; the run-1 copies must stay byte-identical.
    let dir = scratch("exif-nested-out");
    sample_jpeg(&dir.join("a"), "travel.jpg");
    sample_jpeg(&dir.join("b"), "travel.jpg");

    let out = dir.join("cleaned");
    let first = exif_remover_non_destructive(&params(&dir), &out, &stop(), None).unwrap();
    assert_eq!(first.written.len(), 2);
    let run1_copy = std::fs::read(out.join("a/travel.jpg")).unwrap();

    let second = exif_remover_non_destructive(&params(&dir), &out, &stop(), None).unwrap();
    // Sources are re-stripped, but under the next free names.
    assert_eq!(second.written.len(), 2, "{:?}", second.written);
    assert!(second.written.iter().all(|p| p.contains(" (2).")));
    assert_eq!(
        std::fs::read(out.join("a/travel.jpg")).unwrap(),
        run1_copy,
        "run-1 output must be untouched by run 2"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn excluded_subtree_is_ignored_by_clean_tools() {
    // scan_empty_folders / scan_big_files dropped excluded_directories on the
    // floor — user exclusions (e.g. a mounted backup) were scanned anyway.
    use mo_tools::files_scans::{scan_big_files, scan_empty_folders};

    let dir = scratch("exclusions");
    std::fs::create_dir_all(dir.join("keep/empty-inside-keep")).unwrap();
    std::fs::create_dir_all(dir.join("excluded/empty-inside-excluded")).unwrap();
    std::fs::write(dir.join("keep/big-kept.bin"), vec![0u8; 4096]).unwrap();
    std::fs::write(dir.join("excluded/big-excluded.bin"), vec![0u8; 8192]).unwrap();

    let mut p = params(&dir);
    p.excluded_directories = vec![dir.join("excluded").to_string_lossy().to_string()];
    let flag = stop();

    let empties = scan_empty_folders(&p, &flag, None).unwrap();
    let empty_paths: Vec<&str> = empties.iter().map(|e| e.path.as_str()).collect();
    assert!(
        empty_paths.iter().any(|p| p.contains("empty-inside-keep")),
        "kept empty folder reported: {empty_paths:?}"
    );
    assert!(
        !empty_paths
            .iter()
            .any(|p| p.contains("empty-inside-excluded")),
        "excluded empty folder must not be reported: {empty_paths:?}"
    );

    let bigs = scan_big_files(&p, &flag, None).unwrap();
    let big_paths: Vec<&str> = bigs.iter().map(|e| e.path.as_str()).collect();
    assert!(
        big_paths.iter().any(|p| p.contains("big-kept.bin")),
        "kept big file reported: {big_paths:?}"
    );
    assert!(
        !big_paths.iter().any(|p| p.contains("big-excluded.bin")),
        "excluded big file must not be reported: {big_paths:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
