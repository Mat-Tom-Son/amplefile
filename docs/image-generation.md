# Image generation

Workers and the AmpleFile Agent can make pictures: banners, illustrations,
backgrounds, and anything else a person asks for. A picture comes from Codex's
own picture tool under the person's Codex sign-in, with no API key, or from an
OpenAI or Google image model with a key saved in AmpleFile. Either way works
in a Chat on any AI agent app. In a Worker Chat the picture shows under the
reply, and it becomes a file in the folder only when the person adds it or
asked the Worker to save it there.

## Rust preview on Linux

The preview uses the same image-provider routes and a native `generate_image`
tool. Worker pictures use the machine-local generated-image store. The
AmpleFile Agent returns the file without adding it to the Chat picture store.
On Linux, a relative path saves into the Agent's profile-local management
folder. A picture without a saved path uses temporary space.

On Linux, an explicit path can replace an unchanged, writable, single-link image of the returned format. The staged file must preserve its owner, access rules and extended attributes. Images carrying executable privileges or integrity signatures are refused. A different returned extension uses a free filename or refuses. Explicit image saves use the Worker's before- and after-turn History capture. Add to Folder remains its own file operation.

Provider requests use a bounded connection timeout and remain interruptible by Stop. The preview limits responses to 71 MiB of encoded data and 50 MiB of picture bytes. Preview images must fit within 16,384 pixels per side and 32 million pixels in total. A damaged model preference falls back to Automatic.

A preview key stays in the machine's native secure storage under a profile-specific account. Linux uses Secret Service or KWallet. The preview validates newly entered keys, stores a nonsecret backend marker, and keeps its own entries apart from released Safe Storage. An explicit import from a separate profile copy reads the released key and writes it to the preview's credential slot.

The remaining sections describe the released desktop.

## The tool

Every session has a native `generate_image` tool
(`src/local/agent/image-generation-tool.ts`). It takes:

- `prompt`: a full description of the picture (subject, composition, style,
  mood, colors, and any text it must show);
- `path`: optional; where to save it, relative to the session's folder, when the
  person asked for a file there;
- `temporary` keeps the picture out of the folder even when `path` supplies a file name.
- `shape`: `wide` (about 21:9, for a Connected Folder banner), `square`, or `tall`;
- `references`: optional; up to four existing pictures in the folder (PNG, JPEG,
  WebP, or GIF, at most 20 MB each, as folder-relative or absolute paths) to
  use as examples of style or content, for when the person points at pictures
  to match or asks for a new version of one. Each must be an ordinary file
  inside the folder, reached through no link, and outside `.amplefile` and
  `.pi`. Codex uses them; an API-key model takes none, and the result says it
  worked from the description alone;
- `model`: an optional `{ provider, id }` naming one image model whose provider
  has a key, or `{ provider: "codex", id: "codex" }` for Codex.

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

## Pictures through Codex

Codex has a picture tool of its own (`image_gen.imagegen`) that works under the
person's ChatGPT sign-in, with no image provider's key. When `generate_image`
goes to Codex (`src/local/engine/codex-pictures.ts`), the asking Chat hands
the picture to a child Chat on Codex in the same Connected Folder, the same
kind of child a harness's own `delegate_task` makes:

- AmpleFile asks the Engine for a delegated task (`delegated_task.request`)
  under the asking turn's running run, on the Codex model chosen for that
  Connected Folder or as the default when it is a Codex model, otherwise
  Codex's first model. The Engine admits it through the owning Chat before
  committing, so it is recorded under the turn's request, counted, folded
  under its parent in the Chat list with its **Working** status, and
  reconciled on restart without replay like every delegation.
- The child's whole assignment is a short guide: make exactly one picture with
  its image tool from the description, in the asked shape; look at the
  reference pictures, by their absolute paths, only as examples of style or
  content; change no file; reply with one sentence. The child is offered none
  of AmpleFile's tools.
- `generate_image` waits for the child. **Stop** on the asking Chat stops the
  child with it, and a child that fails or stops gives the asking Chat a plain
  refusal while its turn goes on. When the child finishes, AmpleFile reads the
  picture Codex saved from the child's picture step and returns it exactly as
  an API-key picture: shown under the step, kept in the generated-image store,
  saved into the folder only when a path was asked for.

A Chat running on Codex has the same tool in its own session, so it uses that
tool directly: `generate_image` routed to Codex tells it to, rather than
starting a second Codex session to do what its own tool already does. The Chat
shows that picture under the step that made it, the same way, kept in
AmpleFile's app state; whether it also becomes a file in the folder is the
Worker's doing, as with any file it writes. A child Chat other than the
asking Chat's own turn cannot ask Codex for a picture.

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
Connected Folder). Its first entry, **Automatic**, shows what Automatic would
use right now, and the row says it in a sentence. **Codex · ChatGPT sign-in**
is listed while Codex is Ready, then the models of every provider with a key.
A chosen model that becomes unavailable (its provider's key removed, or Codex
signed out) falls back to Automatic until it is available again, and the
section says so. A model the Worker names for one picture still wins.

Automatic uses an API-key model when a key is saved: the first available from
a short preference list (Gemini 3.1 Flash Image, GPT Image 2, Gemini 2.5 Flash
Image, then GPT Image 1 Mini). Without a key it uses Codex while Codex is
Ready. With neither, the tool says that pictures need Codex signed in or an
OpenAI or Google API key, both in Settings → AI Providers.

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
any other model request. Through Codex, the description, the shape, and the
reference pictures Codex looks at go to OpenAI under the person's Codex
sign-in, as in any Codex Chat. Pictures shown in a Chat stay in AmpleFile's
machine-local app state; only those the person adds, or asked the Worker to
save, become files in the Connected Folder.
