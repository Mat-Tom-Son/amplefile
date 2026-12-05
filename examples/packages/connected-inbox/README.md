# Connected inbox full-trust Pi Extension example

This demonstrates the native Pi compatibility lane: `package.json` declares a full-trust Extension, `index.ts` owns executable or network behavior, and the adjacent `surface.json` declares static, data-only views. AmpleFile does not read that manifest or draw surfaces.

The sample tool accepts HTTPS JSON endpoints, caps responses at 128 KB, and returns the result to the agent. It deliberately does not store credentials or claim a real email connection.

AmpleFile has no install flow for packages. Install this directory with Pi itself, and only when its source is trusted; a project-scoped package loads when a Chat in that registered Connected Folder runs on the Pi runtime.

The manifest is not a sandbox for the Extension. Extension code runs with the current user's permissions and must disclose its endpoints, credentials, and side effects during package review.
