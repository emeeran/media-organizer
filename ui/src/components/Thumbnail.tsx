import { useEffect, useState } from "react";
import { thumbnailUrl } from "../api";

/** Async thumbnail: IPC bytes → object URL (revoked on unmount). */
export default function Thumb({ path, isVideo = false }: { path: string; isVideo?: boolean }) {
  const [url, setUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let dead = false;
    let created: string | null = null;
    if (isVideo) {
      // Video thumbnails shell out to ffmpeg; if absent we show the placeholder.
      setFailed(true);
      return;
    }
    thumbnailUrl(path, 256)
      .then((u) => {
        if (dead) {
          URL.revokeObjectURL(u);
          return;
        }
        created = u;
        setUrl(u);
      })
      .catch(() => setFailed(true));
    return () => {
      dead = true;
      if (created) URL.revokeObjectURL(created);
    };
  }, [path, isVideo]);
  if (!url) {
    return failed ? (
      <div className="thumb-placeholder" aria-label="no preview" />
    ) : null;
  }
  return <img src={url} alt="" loading="lazy" />;
}
