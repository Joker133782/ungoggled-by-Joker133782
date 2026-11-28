// The two Node modules `rsbuild.config.ts` reads the CHANGELOG with. The web
// project has no @types/node (and gets none for this), so only what the build
// config uses is declared here.
declare module "node:fs" {
  export function readFileSync(path: string, encoding: "utf8"): string;
}
declare module "node:url" {
  export function fileURLToPath(url: URL | string): string;
}
