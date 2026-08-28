//! Thumbnail service — port of `backend/api/media.py` (FR-40). M3 scope:
//! image decode + disk cache. Video frames (ffmpeg-sidecar) arrive in M5.

use image::GenericImageView;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};

/// In-memory decoded-thumb entries kept hot across table remounts.
const LRU_CAPACITY: usize = 256;

pub struct ThumbnailService {
    cache_dir: PathBuf,
    /// Upper bound for generated thumbnails (the configured setting).
    size: u32,
    /// Decoded bytes, hottest last (`Vec` scan is fine at this capacity and
    /// saves a new dependency).
    lru: Mutex<VecDeque<(String, Vec<u8>)>>,
    /// Keys currently being generated: concurrent grid requests for the same
    /// path coalesce onto one decode instead of N parallel ffmpeg/decodes.
    inflight: Mutex<HashSet<String>>,
    inflight_cv: Condvar,
}

/// Largest source image the thumbnail path will decode. A decompression bomb
/// (a few kilobytes whose header claims 20k×20k) would otherwise allocate
/// hundreds of megabytes per thumbnail — and a virtualized scan grid asks for
/// many at once, which is how the app gets OOM-killed.
const MAX_SOURCE_PIXELS: u64 = 64_000_000;

impl ThumbnailService {
    pub fn new(cache_dir: PathBuf, size: u32) -> Self {
        Self {
            cache_dir,
            size,
            lru: Mutex::new(VecDeque::new()),
            inflight: Mutex::new(HashSet::new()),
            inflight_cv: Condvar::new(),
        }
    }

    fn cache_key(path: &str, mtime_secs: u64, size_bytes: u64, size: u32) -> String {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut h = DefaultHasher::new();
        path.hash(&mut h);
        mtime_secs.hash(&mut h);
        size_bytes.hash(&mut h);
        size.hash(&mut h);
        format!("{:016x}.jpg", h.finish())
    }

    /// Block until we hold generation rights for `key`. Losers of the race
    /// wake once the winner releases — their `generate` then re-reads the
    /// cache file the winner just wrote, so N concurrent requests for one
    /// path decode exactly once.
    fn claim(&self, key: &str) {
        let mut g = self.inflight.lock().unwrap_or_else(|p| p.into_inner());
        while g.contains(key) {
            g = self.inflight_cv.wait(g).unwrap_or_else(|p| p.into_inner());
        }
        g.insert(key.to_string());
    }

    fn release(&self, key: &str) {
        self.inflight
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(key);
        self.inflight_cv.notify_all();
    }

    fn lru_get(&self, key: &str) -> Option<Vec<u8>> {
        let mut lru = self.lru.lock().unwrap_or_else(|p| p.into_inner());
        let idx = lru.iter().position(|(k, _)| k == key)?;
        let (k, bytes) = lru.remove(idx)?;
        lru.push_back((k, bytes.clone()));
        Some(bytes)
    }

    fn lru_put(&self, key: String, bytes: Vec<u8>) {
        let mut lru = self.lru.lock().unwrap_or_else(|p| p.into_inner());
        lru.push_back((key, bytes));
        while lru.len() > LRU_CAPACITY {
            lru.pop_front();
        }
    }

    /// JPEG bytes for the requested path (disk-cached by path|mtime|size|size,
    /// memory-cached, with same-path concurrent decodes coalesced). The
    /// requested size is clamped to the configured maximum. FR-40 AC4/AC5
    /// semantics: unsupported → MediaUnsupported, decode failure →
    /// UnreadableMedia.
    pub fn thumbnail(
        &self,
        path: &str,
        requested: Option<u32>,
    ) -> Result<Vec<u8>, mo_domain::model::OrganizerError> {
        let p = Path::new(path);
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let is_video = matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "avi" | "m4v" | "webm");
        let is_image = matches!(
            ext.as_str(),
            "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif" | "tiff"
        );
        if !is_video && !is_image {
            return Err(mo_domain::model::OrganizerError::MediaUnsupported {
                message: format!("unsupported thumbnail format: .{ext}"),
            });
        }
        let md = std::fs::metadata(p).map_err(|_| {
            mo_domain::model::OrganizerError::UnreadableMedia {
                message: format!("cannot stat {path}"),
            }
        })?;
        let size = requested.unwrap_or(self.size).clamp(32, self.size.max(32));
        let mtime = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let key = Self::cache_key(path, mtime, md.len(), size);
        if let Some(bytes) = self.lru_get(&key) {
            return Ok(bytes);
        }
        let cached = self.cache_dir.join(&key);
        if let Ok(bytes) = std::fs::read(&cached) {
            self.lru_put(key, bytes.clone());
            return Ok(bytes);
        }
        self.claim(&key);
        let result = self.generate(p, path, is_video, size, &key, &cached);
        self.release(&key);
        result
    }

    fn generate(
        &self,
        p: &Path,
        path: &str,
        is_video: bool,
        size: u32,
        key: &str,
        cached: &Path,
    ) -> Result<Vec<u8>, mo_domain::model::OrganizerError> {
        // Another request may have finished this exact decode while we waited.
        if let Ok(bytes) = std::fs::read(cached) {
            self.lru_put(key.to_string(), bytes.clone());
            return Ok(bytes);
        }
        let bytes = if is_video {
            // Videos used to skip the cache entirely, so every scroll pass
            // re-ran ffmpeg for the same frame.
            video_thumbnail(p, size)?
        } else {
            image_thumbnail(p, size)?
        };
        // A cache that cannot be written means every thumbnail re-decodes for
        // the rest of the session; that used to fail completely silently.
        if let Err(e) =
            std::fs::create_dir_all(&self.cache_dir).and_then(|_| std::fs::write(cached, &bytes))
        {
            log::warn!("thumbnail cache write failed for {path}: {e}");
        }
        self.lru_put(key.to_string(), bytes.clone());
        Ok(bytes)
    }
}

/// Decode-guarded still-image thumbnail.
fn image_thumbnail(p: &Path, size: u32) -> Result<Vec<u8>, mo_domain::model::OrganizerError> {
    let unreadable =
        |msg: String| mo_domain::model::OrganizerError::UnreadableMedia { message: msg };
    // Header only — this is what lets us refuse a bomb before it is allocated.
    let (w, h) = image::image_dimensions(p)
        .map_err(|e| unreadable(format!("cannot read image dimensions: {e}")))?;
    if (w as u64) * (h as u64) > MAX_SOURCE_PIXELS {
        return Err(mo_domain::model::OrganizerError::MediaUnsupported {
            message: format!(
                "image is {w}×{h} ({} pixels), above the {MAX_SOURCE_PIXELS}-pixel thumbnail limit",
                (w as u64) * (h as u64)
            ),
        });
    }
    let img = image::open(p).map_err(|_| unreadable(format!("decode failed: {}", p.display())))?;
    let thumb = fit(&img, size);
    let mut buf = std::io::Cursor::new(Vec::new());
    thumb
        .write_to(&mut buf, image::ImageFormat::Jpeg)
        .map_err(|_| unreadable("encode failed".into()))?;
    Ok(buf.into_inner())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_jpeg(dir: &Path, name: &str) -> String {
        std::fs::create_dir_all(dir).unwrap();
        let img = image::RgbImage::from_fn(64, 64, |x, _| image::Rgb([(x * 4) as u8, 90, 120]));
        image::DynamicImage::ImageRgb8(img)
            .save_with_format(dir.join(name), image::ImageFormat::Jpeg)
            .unwrap();
        dir.join(name).to_string_lossy().to_string()
    }

    #[test]
    fn requested_size_gets_its_own_cache_entry() {
        // The `size` param used to be discarded; two requests for different
        // sizes shared one cache file regardless.
        let base = std::env::temp_dir().join(format!("mo-thumb-size-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let svc = ThumbnailService::new(base.join("cache"), 240);
        let img = sample_jpeg(&base, "a.jpg");
        let small = svc.thumbnail(&img, Some(64)).unwrap();
        let large = svc.thumbnail(&img, Some(128)).unwrap();
        assert!(!small.is_empty() && !large.is_empty());
        let entries = std::fs::read_dir(base.join("cache")).unwrap().count();
        assert_eq!(entries, 2, "each size caches separately");
        // Sizes above the configured maximum clamp down to it.
        let clamped = svc.thumbnail(&img, Some(4096)).unwrap();
        assert!(!clamped.is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn lru_stays_bounded_across_many_requests() {
        let base = std::env::temp_dir().join(format!("mo-thumb-lru-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let svc = ThumbnailService::new(base.join("cache"), 240);
        for i in 0..(LRU_CAPACITY + 8) {
            let img = sample_jpeg(&base, &format!("i{i}.jpg"));
            svc.thumbnail(&img, Some(64)).unwrap();
        }
        assert_eq!(
            svc.lru.lock().unwrap().len(),
            LRU_CAPACITY,
            "memory cache must evict, not grow with the library"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
