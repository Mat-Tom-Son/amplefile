/**
 * Making a picture straight from a provider's own HTTP API with the API key
 * the person saved in Settings → AI Providers: OpenAI (GPT Image, through the
 * Images API) and Google (Nano Banana, through the Gemini Interactions API).
 * See docs/image-generation.md.
 */
import { sniffImageMimeType } from "../conversation-context.js";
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
}): Promise<{ bytes: Buffer; mimeType: string }> {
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
  const data = openai ? openAIImageData(payload) : googleImageData(payload);
  if (!data) throw new Error(`${input.model.name} returned no image. Try another description or image model.`);
  const bytes = Buffer.from(data, "base64");
  const mimeType = sniffImageMimeType(bytes);
  if (!mimeType) throw new Error(`${input.model.name} returned an unsupported picture format. Try another image model.`);
  return { bytes, mimeType };
}

function openAIImageData(payload: Record<string, unknown> | null): string | undefined {
  if (!Array.isArray(payload?.data)) return;
  return payload.data.find(item => typeof item?.b64_json === "string" && item.b64_json)?.b64_json;
}

/** Each model_output step's image content, then the output_image convenience field. */
function googleImageData(payload: Record<string, unknown> | null): string | undefined {
  for (const step of Array.isArray(payload?.steps) ? payload.steps : []) {
    for (const block of Array.isArray(step?.content) ? step.content : []) {
      if (block?.type === "image" && typeof block.data === "string" && block.data) return block.data;
    }
  }
  const output = payload?.output_image as { data?: unknown } | undefined;
  return typeof output?.data === "string" ? output.data : undefined;
}
