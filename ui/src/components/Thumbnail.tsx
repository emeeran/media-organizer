import { useState } from "react";
import { thumbUrl } from "../api";

interface Props {
  path: string;
  isVideo?: boolean;
  size?: number;
}

/** An <img> thumbnail served by GET /media/thumb, with a graceful placeholder. */
export default function Thumbnail({ path, isVideo, size = 256 }: Props) {
  const [failed, setFailed] = useState(false);

  if (isVideo || failed) {
    return (
      <div className="thumb-placeholder" title={path}>
        {isVideo ? "▶" : "✕"}
      </div>
    );
  }
  return (
    <img src={thumbUrl(path, size)} alt="" loading="lazy" onError={() => setFailed(true)} />
  );
}
