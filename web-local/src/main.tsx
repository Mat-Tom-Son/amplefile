import React from "react";
import ReactDOM from "react-dom/client";

import "@fontsource-variable/inter";
import "@fontsource-variable/inter/wght-italic.css";
import "@fontsource/poppins/500.css";
import "@fontsource/poppins/600.css";
import "@fontsource/poppins/700.css";
import "./brand.css";
import "./styles.css";
import "./components/chat/work-steps.css";
import "./work-request.css";
import "./extension-questions.css";
import "./components/chat/model-context-inspector.css";
import "./popover/popover.css";
import "./panels.css";
import "./components/panes/computer-control-setup.css";
import "./application-appearance.css";
import "./motion.css";
import { App } from "./App";
import { ModelContextInspector } from "./components/chat/ModelContextInspector";
import { startExitMotion } from "./lib/motion";
import { desktopPlatform, previewPlatform } from "./lib/platform";
import { startWindowStorage } from "./lib/window-storage";

// A new window forgets what an earlier window in its slot left, before anything reads it.
startWindowStorage();

const platform = desktopPlatform();
if (platform) document.documentElement.dataset.platform = platform;
else delete document.documentElement.dataset.platform;
if (window.ampleFileDesktop) document.documentElement.dataset.desktop = "true";
else delete document.documentElement.dataset.desktop;
// The inert previews imitate the Mac window; panels.css draws its material and buttons.
const previewWindow = previewPlatform() === "darwin";
if (previewWindow) document.documentElement.dataset.previewWindow = "mac";
else delete document.documentElement.dataset.previewWindow;

const windowMaterial = window.ampleFileDesktop?.window.material ?? (previewWindow ? "vibrancy" : undefined);
if (windowMaterial === "mica" || windowMaterial === "vibrancy") {
  document.documentElement.dataset.windowMaterial = windowMaterial;
} else {
  delete document.documentElement.dataset.windowMaterial;
}

startExitMotion();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {new URLSearchParams(window.location.search).has("dev-context")
      ? <ModelContextInspector onClose={() => { window.location.search = ""; }} />
      : <App />}
  </React.StrictMode>,
);
