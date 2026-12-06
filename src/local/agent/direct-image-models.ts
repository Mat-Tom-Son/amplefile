/**
 * Making a picture straight from a provider's own HTTP API with the API key
 * the person saved in Settings → AI Providers: OpenAI (GPT Image, through the
 * Images API) and Google (Nano Banana, through the Gemini Interactions API).
 * See docs/image-generation.md.
 */
import type { ImageProviderId } from "./image-provider-keys.js";

export type ImageShape = "wide" | "square" | "tall";

export interface DirectImageModel {
  provider: ImageProviderId;
  id: string;
  name: string;
}

const openAI = (id: string, name: string): DirectImageModel => ({ provider: "openai", id, name });
const google = (id: string, name: string): DirectImageModel => ({ provider: "google", id, name });

/** Model ids as each provider's own API names them (checked against their documentation, October 2026). */
export const directImageModels: readonly DirectImageModel[] = [
  openAI("gpt-image-2", "GPT Image 2"),
  openAI("gpt-image-2.5-flare", "GPT Image 2.5 Flare"),
  openAI("gpt-image-2.5-sunburst", "GPT Image 2.5 Sunburst"),
  openAI("gpt-image-1-mini", "GPT Image 1 Mini"),
  openAI("gpt-image-1", "GPT Image 1"),
  google("gemini-3.1-flash-image", "Nano Banana 2 (Gemini 3.1 Flash Image)"),
  google("gemini-3.1-flash-lite-image", "Nano Banana 2 Lite (Gemini 3.1 Flash Lite Image)"),
  google("gemini-3-pro-image", "Nano Banana Pro (Gemini 3 Pro Image)"),
  google("gemini-nano-banana-2.1", "Nano Banana 2.1"),
  google("gemini-2.5-flash-image", "Nano Banana (Gemini 2.5 Flash Image)"),
];

const baseUrls: Record<ImageProviderId, string> = {
  openai: "https://api.openai.com/v1",
  google: "https://generativelanguage.googleapis.com/v1beta",
};

/**
 * GPT Image 2 and later take a custom size (multiples of 16, at most 3:1);
 * GPT Image 1 models take only their three fixed sizes.
 */
function openAIImageSize(modelId: string, shape: ImageShape): string {
  const classic = modelId.startsWith("gpt-image-1");
  if (shape === "square") return "1024x1024";
  if (shape === "tall") return "1024x1536";
  return classic ? "1536x1024" : "2048x864";
}

/** Ratios every Nano Banana model accepts. */
const googleAspectRatios: Record<ImageShape, string> = { wide: "16:9", square: "1:1", tall: "9:16" };

export async function generateDirectImage(input: {
  model: DirectImageModel;
  prompt: string;
  shape: ImageShape;
  apiKey: string;
  signal?: AbortSignal;
}): Promise<{ data: string; mimeType: string }> {
  const base = baseUrls[input.model.provider];
  const openai = input.model.provider === "openai";
  const request: { url: string; headers: Record<string, string>; body: unknown } = openai
    ? {
      url: `${base}/images/generations`,
      headers: { authorization: `Bearer ${input.apiKey}` },
      body: { model: input.model.id, prompt: input.prompt, size: openAIImageSize(input.model.id, input.shape), n: 1, output_format: "png" },
    }
    : {
      url: `${base}/interactions`,
      headers: { "x-goog-api-key": input.apiKey },
      body: {
        model: input.model.id,
        input: [{ type: "text", text: input.prompt }],
        response_format: { type: "image", mime_type: "image/png", aspect_ratio: googleAspectRatios[input.shape] },
      },
    };
  let response: Response;
  try {
    response = await fetch(request.url, {
      method: "POST",
      redirect: "error",
      headers: { "content-type": "application/json", ...request.headers },
      body: JSON.stringify(request.body),
      ...(input.signal ? { signal: input.signal } : {}),
    });
  } catch {
    if (input.signal?.aborted) throw new Error("Image generation stopped.");
    throw new Error(`Could not reach ${openai ? "OpenAI" : "Google"}. Check the connection and try again.`);
  }
  if (!response.ok) {
    let recovery = "Try again later.";
    if (response.status === 401) recovery = "Update the API key in Settings → AI Providers.";
    else if (response.status === 403) recovery = "Check that the provider account has access to this image model.";
    else if (response.status === 429) recovery = "Check the provider account’s quota and try again later.";
    else if (response.status === 400) recovery = "Revise the image description and try again.";
    throw new Error(`${input.model.name} refused the request (HTTP ${response.status}). ${recovery}`);
  }
  const payload = await response.json().catch(() => null) as Record<string, unknown> | null;
  const [image] = openai ? openAIImages(payload) : googleImages(payload);
  if (!image) throw new Error(`${input.model.name} returned no image. Try another description or image model.`);
  return image;
}

function openAIImages(payload: Record<string, unknown> | null): Array<{ data: string; mimeType: string }> {
  const data = Array.isArray(payload?.data) ? payload!.data as Array<Record<string, unknown>> : [];
  return data.flatMap((item) => typeof item.b64_json === "string" && item.b64_json
    ? [{ data: item.b64_json, mimeType: sniffImageType(item.b64_json) ?? "image/png" }]
    : []);
}

/** Image blocks from an interaction: each model_output step's content, then the output_image convenience field. */
function googleImages(payload: Record<string, unknown> | null): Array<{ data: string; mimeType: string }> {
  const found: Array<{ data: string; mimeType: string }> = [];
  const take = (block: unknown) => {
    if (!block || typeof block !== "object") return;
    const value = block as Record<string, unknown>;
    if (value.type !== "image" || typeof value.data !== "string" || !value.data) return;
    const declared = typeof value.mime_type === "string" ? value.mime_type : typeof value.mimeType === "string" ? value.mimeType : undefined;
    found.push({ data: value.data, mimeType: declared ?? sniffImageType(value.data) ?? "image/png" });
  };
  for (const step of Array.isArray(payload?.steps) ? payload!.steps as Array<Record<string, unknown>> : []) {
    for (const block of Array.isArray(step.content) ? step.content : []) take(block);
  }
  if (!found.length) take({ type: "image", ...(payload?.output_image as Record<string, unknown> | undefined) });
  return found;
}

function sniffImageType(base64: string): string | undefined {
  if (base64.startsWith("iVBOR")) return "image/png";
  if (base64.startsWith("/9j/")) return "image/jpeg";
  if (base64.startsWith("UklGR")) return "image/webp";
  if (base64.startsWith("R0lGOD")) return "image/gif";
  return undefined;
}
