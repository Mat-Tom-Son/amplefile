/** The sample surfaces share the browser's origin with the development API. */
export function requestedFixture() {
  const fixture = new URLSearchParams(window.location?.search ?? "").get("fixture");
  return fixture === "connected-folder" || fixture === "agent" ? fixture : null;
}
