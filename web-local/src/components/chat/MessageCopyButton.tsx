import { useEffect, useState } from "react";
import { Checkmark20Regular, Copy20Regular } from "@fluentui/react-icons";
import { copyToClipboard } from "../../lib/clipboard";
import { FluentGlyph } from "../chrome/common";

export function MessageCopyButton({ text, kind }: { text: string; kind: "Message" | "Code" }) {
  const [status, setStatus] = useState<"idle" | "copied" | "failed">("idle");
  useEffect(() => {
    if (status !== "copied") return;
    const timer = window.setTimeout(() => setStatus("idle"), 1600);
    return () => window.clearTimeout(timer);
  }, [status]);
  const copied = status === "copied";
  const label = `${copied ? "Copied" : "Copy"} ${kind}`;
  async function copy() {
    try {
      await copyToClipboard(kind === "Code" ? { text } : { text, html: markdownToClipboardHtml(text) });
      setStatus("copied");
    } catch { setStatus("failed"); }
  }
  return <>
    <button type="button" className={kind === "Message" ? "message-copy-button" : undefined}
      aria-label={label} title={label} onClick={() => void copy()}>
      <FluentGlyph icon={copied ? Checkmark20Regular : Copy20Regular} size={14} />
      {kind === "Code" && <span>{copied ? "Copied" : "Copy"}</span>}
    </button>
    {status === "failed" && <span role="alert">Copy failed. Select the text to copy it manually.</span>}
  </>;
}

function markdownToClipboardHtml(markdown: string): string {
  const blocks = markdown.trim().split(/\n{2,}/).filter((block) => block.trim());
  const html = blocks.map((block) => {
    const trimmed = block.trim();
    const codeFence = /^```[^\n]*\n([\s\S]*?)\n```$/.exec(trimmed);
    if (codeFence) return `<pre><code>${escapeHtml(codeFence[1] ?? "")}</code></pre>`;
    const heading = /^(#{1,3})\s+(.+)$/.exec(trimmed);
    if (heading) {
      const level = Math.min(3, heading[1]?.length ?? 1);
      return `<h${level}>${inlineMarkdownToHtml(heading[2] ?? "")}</h${level}>`;
    }
    const lines = trimmed.split(/\r?\n/);
    if (lines.every((line) => /^[-*]\s+/.test(line.trim()))) {
      return `<ul>${lines.map((line) => `<li>${inlineMarkdownToHtml(line.trim().replace(/^[-*]\s+/, ""))}</li>`).join("")}</ul>`;
    }
    if (lines.every((line) => /^\d+[.)]\s+/.test(line.trim()))) {
      return `<ol>${lines.map((line) => `<li>${inlineMarkdownToHtml(line.trim().replace(/^\d+[.)]\s+/, ""))}</li>`).join("")}</ol>`;
    }
    return `<p>${inlineMarkdownToHtml(lines.join("\n"))}</p>`;
  }).join("");
  return `<div>${html}</div>`;
}

function inlineMarkdownToHtml(value: string): string {
  return escapeHtml(value)
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\n/g, "<br>");
}

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

