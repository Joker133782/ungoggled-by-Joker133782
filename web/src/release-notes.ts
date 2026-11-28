import { NO_NOTES } from "./notes.ts";
import type { ReleaseNotes } from "./notes.ts";

// Put into the bundle by `rsbuild.config.ts` (`source.define`) from the top of
// CHANGELOG.md. Not defined under `node --test`.
declare const __RELEASE_NOTES__: ReleaseNotes | undefined;
declare const __RELEASE_HISTORY__: ReleaseNotes[] | undefined;

/** The release notes of the version this console was built for. */
export const RELEASE_NOTES: ReleaseNotes =
  typeof __RELEASE_NOTES__ === "undefined" ? NO_NOTES : __RELEASE_NOTES__;

/** The notes of the last few releases, newest first (the first is
 *  `RELEASE_NOTES`): what a phone that skipped versions is told. */
export const RELEASES: ReleaseNotes[] =
  typeof __RELEASE_HISTORY__ === "undefined" ? [] : __RELEASE_HISTORY__;
