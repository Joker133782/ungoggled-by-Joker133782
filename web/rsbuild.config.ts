import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig } from "@rsbuild/core";
import { pluginReact } from "@rsbuild/plugin-react";
import tailwind from "@tailwindcss/postcss";
import { NO_NOTES, newestNotes, recentNotes } from "./src/notes.ts";

// The release notes of the version being built (the `### In short` bullets of
// the newest CHANGELOG section) and of the four before it go into the bundle:
// the guided "what's new" sheet shows them, and they always belong to the code
// that shows them. A build without the CHANGELOG (a partial copy) just has no
// sheet.
function releaseNotes() {
  try {
    const changelog = fileURLToPath(new URL("../CHANGELOG.md", import.meta.url));
    const text = readFileSync(changelog, "utf8");
    return { newest: newestNotes(text), recent: recentNotes(text, 5) };
  } catch {
    console.warn("CHANGELOG.md not found: the console is built without notes");
    return { newest: NO_NOTES, recent: [] };
  }
}
const notes = releaseNotes();

export default defineConfig({
  plugins: [pluginReact()],
  source: {
    define: {
      __RELEASE_NOTES__: JSON.stringify(notes.newest),
      __RELEASE_HISTORY__: JSON.stringify(notes.recent),
    },
  },
  html: {
    title: "ungoggled",
    favicon: "./public/favicon.svg",
    meta: { "theme-color": "#0c0f14" },
    tags: [
      { tag: "link", attrs: { rel: "manifest", href: "/manifest.json" } },
      {
        tag: "link",
        attrs: { rel: "apple-touch-icon", href: "/icons/icon-192.png" },
      },
    ],
  },
  server: { host: "127.0.0.1", proxy: { "/api": "http://127.0.0.1:8080" } },
  tools: { postcss: { postcssOptions: { plugins: [tailwind()] } } },
});
