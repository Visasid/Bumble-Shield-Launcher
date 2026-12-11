import react from "@vitejs/plugin-react";
import { readFileSync } from "node:fs";
import { globalAgent } from "node:https";
import { defineConfig, type ProxyOptions } from "vite";

const site = "https://bumbles.mooo.com";
const portalProxy: Record<string, ProxyOptions> = {
  "^/portal-background$": {
    target: site,
    agent: globalAgent,
    changeOrigin: true,
    rewrite: () => "/",
    headers: { cookie: "", authorization: "" },
    configure(proxy) {
      proxy.on("proxyRes", (response) => {
        response.headers["content-type"] = "text/plain; charset=utf-8";
        response.headers["x-content-type-options"] = "nosniff";
        delete response.headers["set-cookie"];
      });
    },
    proxyTimeout: 10_000,
    timeout: 12_000,
  },
  "^/api/v1/(?:releases|seasons|stats/(?:eternal|[a-fA-F0-9-]{36})|players/[a-zA-Z0-9_]{3,16})$": {
    target: site,
    agent: globalAgent,
    changeOrigin: true,
    proxyTimeout: 10_000,
    timeout: 12_000,
  },
};

export default defineConfig({
  plugins: [react()],
  define: { __APP_VERSION__: JSON.stringify(JSON.parse(readFileSync(new URL("./package.json", import.meta.url), "utf8")).version) },
  server: {
    port: 3000,
    strictPort: true,
    proxy: portalProxy,
    watch: { ignored: ["**/src-tauri/**", "**/crates/**", "**/target/**"] },
  },
  preview: { port: 3000, strictPort: true, proxy: portalProxy },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  clearScreen: false,
});
