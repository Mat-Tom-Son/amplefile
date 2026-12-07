import { useEffect, useRef, useState, type ClipboardEvent, type DragEvent } from "react";
import { connectedFolderPathDragType } from "../../constants";
import { createFixtureContextAttachment } from "../../fixtures/shared";
import { api, errorText } from "../../lib/api";
import { draggedConnectedFolderPaths, hasNativeFiles } from "../../lib/file-actions";
import type { ContextAttachment } from "../../types";

/** A drop or paste can finish after the person opens another Chat. Keep the
 * attachment and its progress with the composer that received the gesture. */
export function useWorkerAttachments({ folderId, chatId, fixtureMode, onUploadDroppedFiles, onAddPathToChatContext, onError }: {
  folderId: string;
  chatId?: string;
  fixtureMode: boolean;
  onUploadDroppedFiles?: (transfer: DataTransfer) => Promise<string[]>;
  onAddPathToChatContext?: (paths: readonly string[]) => void;
  onError: (text: string | null) => void;
}) {
  const [attachments, setAttachments] = useState<ContextAttachment[]>([]);
  const [pending, setPending] = useState(0);
  const [dragActive, setDragActive] = useState(false);
  const generation = useRef(0);
  useEffect(() => {
    setPending(0);
    setDragActive(false);
    return () => { generation.current++; };
  }, [folderId, chatId]);

  async function readAttachment(path: string) {
    if (fixtureMode) return createFixtureContextAttachment(path);
    const result = await api<{ attachment: ContextAttachment }>(`/api/connected-folders/${folderId}/context-attachments`, {
      method: "POST", body: { path },
    });
    return result.attachment;
  }

  async function attachFiles(transfer: DataTransfer) {
    if (!onUploadDroppedFiles) return;
    const owner = generation.current;
    setPending(n => n + 1);
    onError(null);
    try {
      // Directory entries are only readable during the native drop event.
      const paths = await onUploadDroppedFiles(transfer);
      for (const path of paths) {
        if (owner !== generation.current) return;
        const attachment = await readAttachment(path);
        if (owner !== generation.current) return;
        setAttachments(current => current.some(item => item.sourcePath === attachment.sourcePath) ? current : [...current, attachment]);
      }
    } catch (error) {
      if (owner === generation.current) onError(errorText(error));
    } finally {
      if (owner === generation.current) setPending(n => n - 1);
    }
  }

  function dragKind(event: DragEvent<HTMLElement>) {
    if (onAddPathToChatContext && Array.from(event.dataTransfer.types).includes(connectedFolderPathDragType)) return "paths";
    if (!fixtureMode && onUploadDroppedFiles && hasNativeFiles(event)) return "files";
  }
  function dragOver(event: DragEvent<HTMLElement>) {
    if (!dragKind(event)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "copy";
    setDragActive(true);
  }
  const dropHandlers = {
    onDragEnter: dragOver, onDragOver: dragOver,
    onDragLeave(event: DragEvent<HTMLElement>) {
      if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDragActive(false);
    },
    onDrop(event: DragEvent<HTMLElement>) {
      const kind = dragKind(event);
      if (!kind) return;
      event.preventDefault();
      setDragActive(false);
      if (kind === "files") void attachFiles(event.dataTransfer);
      else {
        const paths = draggedConnectedFolderPaths(event.dataTransfer);
        if (paths.length) onAddPathToChatContext?.(paths);
      }
    },
  };

  function onPaste(event: ClipboardEvent<HTMLTextAreaElement>) {
    if (!onUploadDroppedFiles) return;
    const transfer = pastedImageTransfer(event.clipboardData);
    if (!transfer) return;
    event.preventDefault();
    void attachFiles(transfer);
  }

  function remove(path: string) { setAttachments(current => current.filter(item => item.sourcePath !== path)); }
  return { attachments, setAttachments, attaching: pending > 0, dragActive, dropHandlers, onPaste, readAttachment, remove };
}

/**
 * Extracts pasted image files from the clipboard as a fresh DataTransfer with
 * descriptive names, or null when the paste carries no images (plain text
 * pastes stay untouched).
 */
function pastedImageTransfer(clipboard: DataTransfer | null, now: Date = new Date()): DataTransfer | null {
  if (!clipboard) return null;
  const images = Array.from(clipboard.files).filter((file) => file.type.startsWith("image/"));
  if (!images.length) return null;
  const stamp = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")} ${String(now.getHours()).padStart(2, "0")}.${String(now.getMinutes()).padStart(2, "0")}.${String(now.getSeconds()).padStart(2, "0")}`;
  const transfer = new DataTransfer();
  images.forEach((file, index) => {
    const extension = file.name.includes(".") ? file.name.slice(file.name.lastIndexOf(".")) : `.${file.type.split("/")[1] ?? "png"}`;
    const name = file.name && file.name !== `image${extension}`
      ? file.name
      : `Pasted image ${stamp}${images.length > 1 ? ` (${index + 1})` : ""}${extension}`;
    transfer.items.add(new File([file], name, { type: file.type, lastModified: file.lastModified }));
  });
  return transfer;
}
