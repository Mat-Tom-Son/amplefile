
import { lazy, Suspense } from "react";

const FileIconFrame = lazy(() => import("./FileIconFrame"));

export function FileTypeIcon({ path }: { path: string }) {
  return <Suspense fallback={<span className="file-icon glyph-file-icon" aria-hidden="true" />}>
    <FileIconFrame path={path} />
  </Suspense>;
}
