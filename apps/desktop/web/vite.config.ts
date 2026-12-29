import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const host = process.env.TAURI_DEV_HOST;
const pkgVersion = (() => {
  try {
    const raw = fs.readFileSync(path.join(__dirname, "package.json"), "utf8");
    const parsed = JSON.parse(raw) as { version?: string };
    return typeof parsed.version === "string" ? parsed.version : "";
  } catch {
    return "";
  }
})();

export default defineConfig(({ command, mode }) => {
  const appMode =
    mode === "web" || process.env.VITE_APP_MODE === "web" ? "web" : "desktop";

  const ipcBridgePath = path.resolve(
    __dirname,
    appMode === "web"
      ? "src/lib/ipcBridge.web.ts"
      : "src/lib/ipcBridge.desktop.ts",
  );

  const webCspPlugin = {
    name: "gfl-web-csp",
    transformIndexHtml(html: string) {
      if (appMode !== "web" || command !== "build") return html;
      const csp =
        "default-src 'self'; base-uri 'none'; form-action 'none'; object-src 'none'; " +
        "img-src 'self' https://dl.flathub.org https://*.flathub.org data:; " +
        "style-src 'self' 'unsafe-inline'; script-src 'self';";
      return html.replace(
        '<meta charset="UTF-8" />',
        `<meta charset="UTF-8" />\n    <meta http-equiv="Content-Security-Policy" content="${csp}" />`,
      );
    },
  };

  return {
    base: "./",
    plugins: [react(), tailwindcss(), webCspPlugin],
    clearScreen: false,
    define: {
      __GFL_APP_MODE__: JSON.stringify(appMode),
      __GFL_APP_VERSION__: JSON.stringify(pkgVersion),
    },
    resolve: {
      preserveSymlinks: true,
      alias: {
        "@gfl/ipc-bridge": ipcBridgePath,
      },
    },
    build: {
      rollupOptions: {
        output: {
          manualChunks(id) {
            if (
              id.includes("node_modules/react/") ||
              id.includes("node_modules/react-dom/") ||
              id.includes("node_modules/scheduler/")
            ) {
              return "react-vendor";
            }
            if (id.includes("node_modules/lucide-react/")) {
              return "icons";
            }
            if (id.includes("node_modules/zustand/")) {
              return "state-vendor";
            }
            if (id.includes("/catalog/")) {
              return "catalog-data";
            }
          },
        },
      },
    },
    test: {
      environment: "jsdom",
      globals: false,
      setupFiles: ["./tests/setup.ts"],
      include: ["tests/**/*.test.{ts,tsx}"],
    },
    server: {
      port: 1420,
      strictPort: true,
      host: host || false,
      hmr: host
        ? {
            protocol: "ws",
            host,
            port: 1421,
          }
        : undefined,
      watch: {
        ignored: ["**/src-tauri/**"],
      },
    },
  };
});
