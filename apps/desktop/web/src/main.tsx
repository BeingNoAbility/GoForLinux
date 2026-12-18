import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./index.css";
import { App } from "./App";
import { initDocumentTheme } from "./lib/theme";

// Apply saved/system light-or-dark theme synchronously before the first React render.
initDocumentTheme();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
