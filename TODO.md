# TODO

Open items only. The history of what was done and how it was tested is in
[docs/WORKLOG.md](docs/WORKLOG.md), measurements in [FINDINGS.MD](FINDINGS.MD),
changes per release in [CHANGELOG.md](CHANGELOG.md).

## Next

- **The next update** (a bigger one, version 0.3.54): everything under `## Unreleased` in the changelog. Not released; it needs the owner's go. Open decision: update only, or also a new flash image (recommendation: both, after the 0.3.52 image has been tried on a real SD card).
- **Since 2026-11-17 (all uncommitted, test package 0.3.63 in `flash-images/test-walkthrough/`):** the Goggles 3 test passed on the test Pi (link through the new FunctionFS/`usb_bulk` path, replug, goggles reboot, update installed with a live picture); recordings are saved as MP4 (`recording::write_mp4_file`; a manual recording stays raw while it runs and becomes MP4 on stop; old raw files untouched, seeking in a raw file is switched off); the update notes, Pi health and System panels were redesigned (Opus agent); the guided sheet covers the last five versions (`0.3.50` to `0.3.53` got their `### In short` lists afterwards, owner to read them before the release). **Not tested by the owner yet (postponed):** the 0.3.62 package on a phone (new panels, MP4 recordings, Download MP4 and Share, Replay on TV, the news sheet for skipped versions), the first-start TV screen, the walkthroughs. Left to do: README screenshots (regenerate with `scripts/readme-screenshots/` at the release), E15 release script findings (see the Opus report), a last Fable review (Fable ends 2026-11-17).
- **Open, 2026-11-18: QR codes on the HDMI screen (built).** The QR codes (switch and layout in the Spectator stream panel, runtime-only) are in the test package 0.3.63; not yet seen with real goggles. Notes: `flash-images/naechste-schritte-2026-11-18.md`.
- **Built 2026-11-25, rebuilt 2026-11-27 on Xorg, uncommitted: the web interface on the DSI touch panel** (`src/panel/`, Settings › Touch screen, on-screen keyboard, tab swipe, wiki `touch-panel`). Xorg with the fbdev driver on `/dev/fb0` plus a kiosk Chromium window, touch natively through libinput, a loopback-only panel session; the screencast design is gone. Checked on the test Pi through the update installer (test package 0.3.73; CHANGELOG details). Same package: black on unused HDMI outputs, the picture follows the monitor on the automatic port (hotplug fix). **Waits for the owner's eyes and finger:** scrolling feel and tearing by eye, swipe on every tab with a real finger, long press, the keyboard; unplug/replug each monitor with real cables; a live picture with goggles while the panel scrolls (the browser's CPU quota while live was only checked by hand, not with goggles). **Open:** a rotation setting for panels mounted the other way round (not built), a 1 GB Pi (the browser may stay paused for memory), the software install from an updated Pi with real internet (only the error path and the start were run), the flash image with Chromium and Xorg (not built; expect about +170 MB compressed for Chromium plus about +8 MB for the display server). The test Pi's HDMI mode is 3840x2160@60: an overlay (the live decoder, the kmssink stand-in) at 4K60 times out on the HDMI CRTC (`flip_done timed out`, FINDINGS 2026-11-07); use Automatic (1080p) there.

## Built in this round (2026-11-12 to 15), checked on the test Pi unless noted

Goggles test and log summary, power notice, spectator page and plain-HTTP link, storage line, settings export/import, update advice and download check, auto-record parts with a fsync, replay on the TV and four more button actions with beeper tones, 4K60 "keep this mode?", Wi-Fi rename without a password and a tappable network list (**only unit-tested: it would cut the Pi's SSH access**), first-start reminder for the standard Wi-Fi password, Pi health panel, MP4 download and share (own writer, `src/mp4.rs`), reduced spectator relay at low priority. Reviews: Fable part 5 (product ideas), part 6 and part 7 (review of the changes; findings fixed, reports in `flash-images/review-part6-changes-fable.md` and `review-part7-final-fable.md`).

Since the owner's answers of 2026-11-15:

- **E19 no hat by default**: a new install has no pin set; Settings has a **Board** choice (nothing connected / NuclearHazard V5 hat / my own wiring). A `settings.json` that exists keeps its pins, also when it lacks a pin key (`settings::fill_legacy_pins`). Checked with the real installer on the test Pi (pin keys removed, 0.3.55 test package: pins kept) and with a fresh data directory (all null).
- **N8 `reset_access` button action**: held 10 s (fixed), removes the control password, root password and Wi-Fi back to `ungoggled`, own tone, log line, refused during an update (`src/access_reset.rs`). Checked on the test Pi with a throwaway instance (press 4 s: nothing, press 10.8 s: `auth.json` gone, sessions signed out, one reset only, root password and Wi-Fi profile untouched because of `UNGOGGLED_KEEP_SYSTEM_PASSWORD`). **The real root-password and Wi-Fi part is only unit-tested** (it would cut the SSH access), like the Wi-Fi rename.
- **The guided tour and "what's new" sheet** (from the owner's hand-over package, reviewed by Fable, adapted: notes embedded at build time from the changelog, explicit `[tab/id]` hints, panel ids, no demo code). Checked in the browser with the mock API on a desktop and a 375 px viewport: every target of the 7 tour cards and the 14 notes cards is found and ringed, the bubble clears the tab bar, Escape and Done mark it as seen, nothing opens twice. **Not seen on a real phone** (Android back gesture, iOS Safari, blocked site data).

## Needs a test on real hardware or a phone

- The goggles tests listed in `flash-images/review-part4-goggles-fable.md`, **together with the "Test my goggles" sheet**: happy path; drone off (step 3 times out after 60 s); charge-only cable; USB-A port; HDMI unplugged; screen on another input (answer No); goggles plugged in before the Pi boots; goggles rebooted mid-test; a weak supply. The thresholds (20 s hold, 2 decoder restarts) are guesses.
- Auto-record parts end at the next sequence parameter set (SPS). Confirm with real goggles that an SPS comes before every keyframe (the crash buffer relies on the same). If not, parts end by size only, as before.
- The measured camera frame rate (`name.fps`, used for the MP4 speed) against a stopwatch: record 60 s from real goggles and compare the MP4's length. Also that the real stream has an SPS and an IDR picture before every keyframe (the MP4 needs both), and that an MP4 of a real recording plays on a phone (the level 5.2 stream is relabelled 4.2).
- Replay on the TV and the "Keep this mode?" dialog on a real screen; the beeper tones (done, refused, saved) on a real beeper; a real switch on a free GPIO pin as an extra button, and GPIO 3 waking a halted Pi 4.
- The Wi-Fi rename without a password and the new network list with a real access point (with a keyboard and screen on the Pi, since the connection drops).
- Share from a phone (share sheet, a 100 MB clip) and the phone's download of an update from the Nextcloud share (`web/src/nextcloud.ts`), also on the Pi's Wi-Fi without internet.
- The 0.3.52 flash image on a real SD card: first boot, the root partition grows to the card size (the health panel shows it), the receiver links at boot.
- Stretch to fill the screen: the USB switch with a real clip, and the live switch with real goggles in a 4:3 mode (the display chip refuses some stretches).
- Only unit-tested so far: V6, V9, R9, P2, G7 of the code review.

## Open problems

- **Update leaves the gadget silent.** After an update install the goggles can report the port as configured while no data flows; a plain `systemctl restart` fixes it, so the cause is the updater's stop/swap/start gap (`src/update/install.rs`). `src/functionfs.rs` repairs the symptom; the cause is unknown and needs goggles to reproduce.
- **Reduced spectator stream decodes the picture a second time.** Now at low priority and with fewer threads; the real fix (take the decoded picture from the `tee name=decoded` branch in `src/video.rs`) is open. A colleague's short black flicker every few seconds in flight (Goggles 3) is not reproduced; this stream and the VideoCore clock (`core_freq_min=500` is set by the system fixes) are the candidates.
- **Goggles 2 from a colleague** (via an OTG adapter) showed no video; his bundle held no journal. The Goggles 2 path has never run on hardware (review items G2, G3).
- **`web/src/nextcloud.ts` is public and holds the Nextcloud host and share token.** Flagged on 2026-11-08, no decision yet.
- `docs/WORKLOG.md` (the old TODO text) holds local paths, a key file name and the open security-review items of 2026-11; read it once before the next push to the public fork.

## Possible later changes (the owner's answers of 2026-11-15; details and pros and cons in `flash-images/fragen-2026-11-15.md`)

- **N11 signed update packages** (a warning for a package without the owner's signature): later, not now.
- **The Nextcloud share token in `web/src/nextcloud.ts`** stays as it is for now (option A); option D (a Cloudflare Worker that holds it) is on the list.
- **N9 replay the last flight on the idle screen**: after the goggles tests; **N4 flight timeline**: after real flights (as recommended).
- **Hardening, far back:** S8 (thumbnailer without root), S9 (Wi-Fi password in argv), S10 (Host allowlist, rollback below the first release with a password, CSRF header on login).
- **Reduced spectator stream**: take the decoded picture from the `tee name=decoded` branch (the owner will report how the current one behaves).
- **Goggles 2 from a colleague**: ask him for the diagnostics download and `journalctl -u dji-hdmi -b`, plus `cat /sys/class/udc/*/state`.
- The walkthrough's open points (see its known-issues): a phone that is new to a Pi sees the tour, not the notes of the running version (the tour comes first); the long list of cards of a big release (14) has no cap.

## Parked on purpose

- **Several HDMI outputs** (re-claiming the screen after a VT switch or re-plug, moving to another connector): decided 2026-11-06 not now, the field setup has one monitor.
- **4K60 playback of Action 2 clips in real time**: out of reach at stock clocks; boot-level experiments killed the firmware and are stopped by decision. `hdmi_enable_4kp60=1` ships (0.3.51).
- **Kernel driver `rpi-hevc-dec`**: our patched module ships with the update. The upstream issue is raspberrypi/linux#7743; the maintainers want to revisit the idea once the driver is upstream. Nothing to do.
- **Declined by the owner**: a password step-up for installing updates (S3), a limit on spectator numbers (S6).
- N13 (status line over the live picture): the display chip is already the bottleneck.
