# TODO

Open items only. The history of what was done and how it was tested is in
[docs/WORKLOG.md](docs/WORKLOG.md), measurements in [FINDINGS.MD](FINDINGS.MD),
changes per release in [CHANGELOG.md](CHANGELOG.md).

## Next

- **0.3.54 is released (2026-11-28):** the update and the flash image are on the Nextcloud share (`latest.json` announces 0.3.54) and in the GitHub release v0.3.54; what it contains is in [CHANGELOG.md](CHANGELOG.md). The released files themselves were not tried on real hardware: an update over a real 0.3.53 install, and the flash image on a real SD card (first boot, the root partition growing to the card, the receiver linking, the touch screen coming up by itself). The 0.3.52 image was never tried on a real card either. The code is the one that ran as the test packages 0.3.62 to 0.3.73 on the test Pi (its installer refuses a downgrade to the released 0.3.54).
- **Touch screen (DSI):** an updated Pi needs one install from Settings › Touch screen (the Pi must have internet once); a new image has it. Not yet checked: the install button on a Pi that really lacks the display server, a 1 GB Pi, a reboot with the panel unplugged, unplugging and replugging a monitor with real cables on a Pi whose HDMI-A-1 is only forced "connected" by the kernel command line (simulated through sysfs, unit-tested), and the swipe exclusion on graphs and sliders on the panel. The pictures are not synchronised with the panel's refresh (the fbdev driver cannot): the owner saw no tearing. The browser profile is on the SD card (`/var/lib/dji-hdmi/panel-browser`) so the keyboard choice stays; the alternative is tmpfs.
- **4K60 with the live picture or a video:** a video overlay at 3840x2160@60 makes HDMI-A-1 time out (`flip_done`, see FINDINGS.MD 2026-11-07); use the automatic mode (1080p). Worth a clear warning in the HDMI panel or a better fix.
- **Release housekeeping:** the oldest flash image on the share (0.3.49) is to be removed after the owner's go (keep the 2 newest); the README screenshots (`scripts/readme-screenshots/`) still show the UI of before 0.3.54 and should be regenerated; GitHub Actions are enabled on the fork and `release.yml` is active (a tag can start it, it fails on "release already exists"): decide whether to disable it.
- **Open from earlier:** the QR codes on the TV with real goggles (both layouts, switching time), the phone tests of the news sheet for skipped versions and the guided tours, the proof-reading of the "In short" lists of 0.3.50 to 0.3.53 that were written afterwards, audit item 5 (`change_password` without the `X-DJI-Control` check, left untouched on purpose), and the questions in `flash-images/fragen-2026-11-15.md` (reduced stream, renaming the Wi-Fi).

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
