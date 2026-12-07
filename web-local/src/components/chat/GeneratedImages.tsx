import { useEffect, useRef, useState, type CSSProperties } from "react";
import { Checkmark16Regular, Copy16Regular, FolderAdd16Regular, FolderOpen16Regular } from "@fluentui/react-icons";

import type { ChatToolImage } from "../../../../src/shared/chat-presentation";
import { api, errorText } from "../../lib/api";
import { copyToClipboard } from "../../lib/clipboard";
import { generatedImageBlob, connectedFolderRawFileBlob } from "../../lib/raw-file";
import { showToast } from "../../ui/feedback";

/** The completed pictures in a turn's steps, once each, in the order they were made. */
export function turnGeneratedImages(entries: ReadonlyArray<{ kind: string; phase?: string; image?: ChatToolImage }>): ChatToolImage[] {
  const seen = new Set<string>();
  const images: ChatToolImage[] = [];
  for (const entry of entries) {
    if (entry.kind !== "tool" || !entry.image || (entry.phase && entry.phase !== "complete") || seen.has(entry.image.id)) continue;
    seen.add(entry.image.id);
    images.push(entry.image);
  }
  return images;
}

/**
 * Pictures a Worker made in this turn, shown under its reply
 * whatever the Worker-steps setting is. Hovering one offers Copy and Add to
 * folder, or Show in Files once it is in the folder.
 */
export function GeneratedImages({ images, connectedFolderId, onOpenConnectedFolderFile }: {
  images: ChatToolImage[];
  connectedFolderId: string;
  onOpenConnectedFolderFile?: (path: string) => void;
}) {
  if (!images.length) return null;
  return (
    <div className="generated-images">
      {images.map((image) => <GeneratedImage key={`${connectedFolderId}:${image.id}`} image={image} connectedFolderId={connectedFolderId} onOpenConnectedFolderFile={onOpenConnectedFolderFile} />)}
    </div>
  );
}

function GeneratedImage({ image, connectedFolderId, onOpenConnectedFolderFile }: {
  image: ChatToolImage;
  connectedFolderId: string;
  onOpenConnectedFolderFile?: (path: string) => void;
}) {
  const figureRef = useRef<HTMLElement>(null);
  const [nearby, setNearby] = useState(() => typeof window !== "undefined" && typeof window.IntersectionObserver !== "function");
  const [naturalRatio, setNaturalRatio] = useState<number>();
  const [picture, setPicture] = useState<{ blob: Blob; url: string } | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [missing, setMissing] = useState(false);
  const [addedPath, setAddedPath] = useState<string>();
  const folderPath = image.path ?? addedPath;
  const addRevision = useRef(0);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    const figure = figureRef.current;
    if (!figure || typeof window.IntersectionObserver !== "function") return;
    const observer = new window.IntersectionObserver(entries => {
      const latest = entries.at(-1);
      if (latest) setNearby(latest.isIntersecting && latest.boundingClientRect.width > 0);
    }, { root: figure.closest(".message-list"), rootMargin: "320px 0px" });
    observer.observe(figure);
    return () => observer.disconnect();
  }, []);

  // A copy already in progress still needs its source if the reader scrolls away.
  const loadPicture = nearby || busy;
  useEffect(() => {
    setPicture(null);
    if (!loadPicture) return;
    const controller = new AbortController();
    const { signal } = controller;
    let objectUrl: string | null = null;
    const revision = addRevision.current;
    const savedPath = image.path ? Promise.resolve(image.path) :
      api<{ addedPath?: string }>(`/api/connected-folders/${encodeURIComponent(connectedFolderId)}/generated-images/${encodeURIComponent(image.id)}`, { signal })
        .then(info => {
          if (!signal.aborted && revision === addRevision.current) setAddedPath(info.addedPath);
          return info.addedPath;
        }).catch(() => undefined);

    void generatedImageBlob(image.id, signal)
      .catch(async error => {
        const path = await savedPath;
        if (signal.aborted || !path) throw error;
        return connectedFolderRawFileBlob(connectedFolderId, path, signal);
      })
      .then(blob => {
        if (signal.aborted) return;
        objectUrl = URL.createObjectURL(blob);
        setPicture({ blob, url: objectUrl });
        setMissing(false);
      })
      .catch(() => { if (!signal.aborted) setMissing(true); });
    return () => {
      controller.abort();
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [loadPicture, image.id, image.path, connectedFolderId, attempt]);

  async function copy() {
    if (!picture || busy) return;
    setBusy(true);
    try {
      await copyToClipboard({ text: "", image: await pngDataUrl(picture.blob, picture.url) });
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch (error) {
      showToast({ text: `Could not copy the picture: ${errorText(error)}`, tone: "error" });
    } finally {
      setBusy(false);
    }
  }

  async function addToFolder() {
    if (busy) return;
    setBusy(true);
    try {
      const added = await api<{ path: string }>(`/api/connected-folders/${encodeURIComponent(connectedFolderId)}/generated-images/${encodeURIComponent(image.id)}/add`, { method: "POST", body: {} });
      addRevision.current += 1;
      setAddedPath(added.path);
      showToast({ text: `Added ${added.path} to the folder`, tone: "success" });
    } catch (error) {
      showToast({ text: `Could not add the picture: ${errorText(error)}`, tone: "error" });
    } finally {
      setBusy(false);
    }
  }

  const ratio = image.width && image.height ? image.width / image.height : naturalRatio;
  if (missing) return <figure ref={figureRef} className="generated-image-missing">Couldn’t load {image.name}. <button type="button" onClick={() => { setMissing(false); setAttempt(value => value + 1); }}>Try Again</button></figure>;
  return (
    <figure ref={figureRef} className="generated-image" style={ratio ? { "--generated-image-ratio": ratio } as CSSProperties : undefined}>
      {picture ? <img src={picture.url} alt={image.name} onLoad={event => {
        const element = event.currentTarget;
        if (!ratio && element.naturalWidth && element.naturalHeight) setNaturalRatio(element.naturalWidth / element.naturalHeight);
      }} /> : <span className="generated-image-loading" role={nearby ? "status" : undefined} aria-label={nearby ? `Loading ${image.name}` : undefined} />}
      <div className="generated-image-actions">
        <button className={copied ? "is-copied" : undefined} type="button" disabled={!picture || busy} onClick={() => void copy()}>
          {copied ? <Checkmark16Regular aria-hidden="true" /> : <Copy16Regular aria-hidden="true" />}{copied ? "Copied" : "Copy"}
        </button>
        {folderPath ? (
          onOpenConnectedFolderFile ? <button type="button" onClick={() => onOpenConnectedFolderFile(folderPath)}><FolderOpen16Regular aria-hidden="true" />Show in Files</button> : null
        ) : (
          <button type="button" disabled={busy} onClick={() => void addToFolder()}><FolderAdd16Regular aria-hidden="true" />Add to Folder</button>
        )}
      </div>
    </figure>
  );
}

/** The picture as PNG data for the clipboard; other formats are redrawn as PNG from the shown image. */
async function pngDataUrl(blob: Blob, objectUrl: string): Promise<string> {
  if (blob.type === "image/png") {
    const bytes = new Uint8Array(await blob.arrayBuffer());
    let binary = "";
    for (let index = 0; index < bytes.length; index += 0x8000) binary += String.fromCharCode(...bytes.subarray(index, index + 0x8000));
    return `data:image/png;base64,${btoa(binary)}`;
  }
  const element = new Image();
  element.src = objectUrl;
  await element.decode();
  const canvas = document.createElement("canvas");
  canvas.width = element.naturalWidth;
  canvas.height = element.naturalHeight;
  canvas.getContext("2d")!.drawImage(element, 0, 0);
  return canvas.toDataURL("image/png");
}
