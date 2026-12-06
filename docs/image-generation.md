# Image generation

Workers and the AmpleFile Agent can make pictures with an OpenAI or Google image model:
banners, illustrations, backgrounds, and anything else a person asks for. In a
Worker Chat the picture shows under the reply, and it becomes a file in the
folder only when the person adds it or asked the Worker to save it there.

## The tool

Every session has a native `generate_image` tool
(`src/local/agent/image-generation-tool.ts`). It takes:

- `prompt`: what the picture shows (subject, style, mood, colors);
- `path`: optional; where to save it, relative to the session's folder, when the
  person asked for a file there;
- `temporary` keeps the picture out of the folder even when `path` supplies a file name.
- `shape`: `wide` (about 21:9, for a Connected Folder banner), `square`, or `tall`;
- `model`: an optional `{ provider, id }` naming one image model whose provider has a key.

A save path must stay inside the folder, pass through ordinary directories, and stay outside `.amplefile`, `.pi`, and
`.git` and separately registered Connected Folders. AmpleFile stages the complete picture beside
its destination. Before replacing the named image, AmpleFile checks that it is
the same unchanged, writable, single-link file it saw before generation. On a Mac, replacement preserves
Finder tags, the resource fork, access rules and extended attributes. If the
returned PNG, JPEG, WebP or GIF bytes need a different extension, the matching name must be free. For
example, a JPEG returned for `banner.png` can create `banner.jpg` only if
that name is available. Without a path the picture stays out of the folder.
The result gives the picture's absolute file path (for example, to apply it as
a banner), its dimensions, and the model.

## Pictures an AI agent app makes itself

Codex has a picture tool of its own that works under its own sign-in, with no
image provider's key. A Chat running on Codex may use it instead of
`generate_image`. The Chat shows that picture under the step that made it, the
same way, kept in AmpleFile's app state; whether it also becomes a file in the
folder is the Worker's doing, as with any file it writes. Settings → AI Models →
**Image Model** applies whenever a Chat uses `generate_image`, including a Chat
running on Codex.

## In the Chat

Every picture a Worker makes is kept in AmpleFile's own app state
(`generated-images/` under the state root, `src/local/agent/generated-image-store.ts`),
outside every Connected Folder, under a random id. The Chat log records only that id
with the picture's name, type, and size on the finished `generate_image` step,
never the bytes, so a Chat that travels with its folder shows "not on this
computer" elsewhere instead of a broken image. A picture the Worker saved in the
folder still loads from there. On the same computer, the Chat can also recover a
picture from a verified copy previously added with **Add to Folder**.

The pictures show under the Worker's reply whatever the Worker-steps setting
is. The Chat loads pictures near the part of the conversation in view and releases
their preview memory as they scroll away. Hovering one offers:

- **Copy**, which puts the picture alone on the clipboard as PNG, so pasting
  gives the picture rather than its name;
- **Add to folder**, which writes it at the top of the Connected Folder under its
  name (beside, never over, an existing file of that name) with the same
  restore point as an upload;
- **Show in Files**, in place of Add to folder, once the picture is in the
  folder. It counts only while the file there is still this picture, compared by
  content, so a different file that took its name is never shown in its place.

The routes are `GET /api/generated-images/:id` (the bytes) and
`GET`/`POST /api/connected-folders/:connectedFolderId/generated-images/:id[/add]`.
The AmpleFile Agent's popover does not show pictures, so its tool keeps them
in temporary space and does not say they appear in the Chat.

## Models and providers

AmpleFile calls OpenAI's and Google's image APIs itself, over HTTPS at their
fixed addresses (`src/local/agent/direct-image-models.ts`), whichever harness
runs the Chat. Each needs an API key, entered in **Settings → AI Providers →
Image Providers** and kept in AmpleFile's own credential store
(`src/local/agent/image-provider-keys.ts`; the desktop app encrypts it with the
operating system's secure storage, the browser-only development lane keeps an
owner-only file). A key is sent only to its own provider and never returned to
the window, a Chat, or the CLI. Provider errors give local recovery instructions. Removing a desktop key removes it from both the encrypted settings and their recovery copy. These models are
listed only while their provider has a key:

- **OpenAI** (Images API, `POST /images/generations`): `gpt-image-2`,
  `gpt-image-2.5-flare`, `gpt-image-2.5-sunburst`, `gpt-image-1-mini`, and
  `gpt-image-1`. A wide picture is 2048×864 (1536×1024 for GPT Image 1 models,
  which take only fixed sizes).
- **Google** (Gemini Interactions API, `POST /interactions`):
  `gemini-3.1-flash-image`, `gemini-3.1-flash-lite-image`, `gemini-3-pro-image`,
  `gemini-nano-banana-2.1`, and `gemini-2.5-flash-image`. Wide is 16:9, which
  every Nano Banana model accepts.

**Choosing the model.** Settings → AI Models → **Image Model** holds one
machine-wide choice for every Worker and the AmpleFile Agent, saved as soon as
it is picked (`image-model.json` in AmpleFile's app state, never in a
Connected Folder). Its first entry, **Automatic**, shows the model Automatic would
use right now. A chosen model whose provider's key is later removed falls back
to Automatic until a key is added again, and the section says so. A model the
Worker names for one picture still wins.

With no model named or chosen, AmpleFile uses the first available model from a
short preference list: Gemini 3.1 Flash Image, GPT Image 2, Gemini 2.5 Flash
Image, then GPT Image 1 Mini. With no key saved, the tool says that pictures
need an OpenAI or Google API key, added in Settings → AI Providers.

## Making a picture the Connected Folder's banner

`amplefile connected-folders appearance apply --connected-folder <id> --banner-image <path>`
turns an image file into the Connected Folder's banner. `--icon <name>` and
`--color <#rrggbb>` change those parts the same way. Each named part replaces
only itself, and the rest of the appearance stays. The image is read
host-side, resized to fit 1600×640, and stored as the same bounded data URL the
appearance store keeps for an upload. It is a receipted act with one-step
`appearance undo`. The file manager window does not draw banners; the banner
stays part of the Connected Folder's saved appearance. See [Connected Folder customization](connected-folder-customization.md).

## Privacy

The prompt goes to the image model's provider under that provider's terms, like
any other model request. Pictures shown in a Chat stay in AmpleFile's
machine-local app state; only those the person adds, or asked the Worker to
save, become files in the Connected Folder.
