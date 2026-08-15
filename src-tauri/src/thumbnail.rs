//! Thumbnail service — port of `backend/api/media.py` (FR-40). M3 scope:
//! image decode + disk cache. Video frames (ffmpeg-sidecar) arrive in M5.

use image::GenericImageView;
use std::path::{Path, PathBuf};

pub struct ThumbnailService {
    cache_dir: PathBuf,
    size: u32,
}

impl ThumbnailService {
    pub fn new(cache_dir: PathBuf, size: u32) -> Self {
        Self { cache_dir, size }
    }

    fn cache_key(path: &str, mtime_secs: u64, size_bytes: u64) -> String {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut h = DefaultHasher::new();
        path.hash(&mut h);
        mtime_secs.hash(&mut h);
        size_bytes.hash(&mut h);
        format!("{:016x}.jpg", h.finish())
    }

    /// JPEG bytes for the requested path (disk-cached by path|mtime|size).
    /// FR-40 AC4/AC5 semantics: unsupported → MediaUnsupported, decode failure
    /// → UnreadableMedia.
    pub fn thumbnail(&self, path: &str) -> Result<Vec<u8>, mo_domain::model::OrganizerError> {
        let p = Path::new(path);
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let is_video = matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "avi" | "m4v" | "webm");
        if is_video {
            return video_thumbnail(p, self.size);
        }
        if !matches!(
            ext.as_str(),
            "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif" | "tiff"
        ) {
            return Err(mo_domain::model::OrganizerError::MediaUnsupported {
                message: format!("unsupported thumbnail format: .{ext}"),
            });
        }
        let md = std::fs::metadata(p).map_err(|_| {
            mo_domain::model::OrganizerError::UnreadableMedia {
                message: format!("cannot stat {path}"),
            }
        })?;
        let mtime = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let key = Self::cache_key(path, mtime, md.len());
        let cached = self.cache_dir.join(&key);
        if let Ok(bytes) = std::fs::read(&cached) {
            return Ok(bytes);
        }
        let img =
            image::open(p).map_err(|_| mo_domain::model::OrganizerError::UnreadableMedia {
                message: format!("decode failed: {path}"),
            })?;
        let thumb = fit(&img, self.size);
        let mut buf = std::io::Cursor::new(Vec::new());
        thumb
            .write_to(&mut buf, image::ImageFormat::Jpeg)
            .map_err(|_| mo_domain::model::OrganizerError::UnreadableMedia {
                message: "encode failed".into(),
            })?;
        let bytes = buf.into_inner();
        let _ = std::fs::create_dir_all(&self.cache_dir);
        let _ = std::fs::write(&cached, &bytes);
        Ok(bytes)
    }
}

/// Aspect-preserving fit inside `size`×`size` (like Python's Image.thumbnail).
fn fit(img: &image::DynamicImage, size: u32) -> image::DynamicImage {
    let (w, h) = img.dimensions();
    if w.max(h) <= size {
        return img.clone();
    }
    let scale = size as f64 / w.max(h) as f64;
    let nw = ((w as f64 * scale).round() as u32).max(1);
    let nh = ((h as f64 * scale).round() as u32).max(1);
    img.resize_exact(nw, nh, image::imageops::FilterType::Lanczos3)
}

/// Extract a frame via the system ffmpeg (optional runtime dep — graceful
/// MediaUnsupported when absent, ADR-14).
fn video_thumbnail(path: &Path, size: u32) -> Result<Vec<u8>, mo_domain::model::OrganizerError> {
    use std::process::Command;
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-ss", "1", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-vf"])
        .arg(format!("scale={size}:-1"))
        .args(["-f", "image2pipe", "-c:v", "mjpeg", "pipe:1"])
        .output()
        .map_err(|_| mo_domain::model::OrganizerError::MediaUnsupported {
            message: "ffmpeg unavailable".into(),
        })?;
    if !out.status.success() || out.stdout.is_empty() {
        // Very short clips may lack a frame at 1s — retry from 0.
        let retry = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(path)
            .args(["-frames:v", "1", "-vf"])
            .arg(format!("scale={size}:-1"))
            .args(["-f", "image2pipe", "-c:v", "mjpeg", "pipe:1"])
            .output()
            .map_err(|_| mo_domain::model::OrganizerError::MediaUnsupported {
                message: "ffmpeg unavailable".into(),
            })?;
        if !retry.status.success() || retry.stdout.is_empty() {
            return Err(mo_domain::model::OrganizerError::UnreadableMedia {
                message: "no frame extracted".into(),
            });
        }
        return Ok(retry.stdout);
    }
    Ok(out.stdout)
}
