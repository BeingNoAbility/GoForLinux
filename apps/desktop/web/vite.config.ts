import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const host = process.env.TAURI_DEV_HOST;

export default defineConfig(({ mode }) => {
  const appMode =
    mode === "web" || process.env.VITE_APP_MODE === "web" ? "web" : "desktop";

  const ipcBridgePath = path.resolve(
    __dirname,
    appMode === "web"
      ? "src/lib/ipcBridge.web.ts"
      : "src/lib/ipcBridge.desktop.ts",
  );

  return {
    base: "./",
    plugins: [react(), tailwindcss()],
    clearScreen: false,
    define: {
      __GFL_APP_MODE__: JSON.stringify(appMode),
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
