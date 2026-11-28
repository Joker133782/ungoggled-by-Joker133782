# Changelog

## 0.3.54

### In short

- Test my goggles. On the Live tab and under Settings › Goggles. It goes through plugging in, the goggles' answer, the drone's picture, the screen and a steady picture, ticks each off as the Pi sees it, and ends with what to check. [live/goggles-test-link]
- A warning for a weak power supply or heat. A red notice on the Live tab appears when the Pi's power supply is too weak or the Pi gets too hot, and the System tab remembers that it happened. [system/health]
- A calmer spectator stream. The page opens without a certificate warning and says in plain words whether the stream is off, waiting for the pilot's picture or live. One switch, a quality choice and a counter of people watching; the reduced stream now steps back for the live picture. [live/stream]
- Auto-record saves a flight in parts. Parts of about a minute, so cutting the power loses about the last minute. The recording panels also show how much room is left on the SD card or USB drive. [settings/recording-settings]
- Export and import your settings. On the System tab: keep your settings across a new SD-card image, or copy them to a second Pi. An update now also keeps every setting by itself. [system/system-panel]
- Safer updates from the phone. Before installing, the panel warns about a running picture or recording, a weak power supply and a full card. A damaged download is noticed right away; if the download fails there is a plain link to save the file. [system/software-update]
- Replay on TV, and more button actions. Replay on TV shows the last 30 seconds on the screen (button on the Live tab, or a GPIO button). Buttons can also switch the stream, stop playback or show the next idle screen, and the beeper tells you whether a press counted and when a flight has reached the card. [live/recording]
- Keep this 4K60 mode? A 4K60 mode asks for 15 seconds and goes back by itself if the screen stays black. [settings/hdmi]
- Rename the Wi-Fi, tap a network. The Pi's Wi-Fi can be renamed without a new password, scanned networks are a tappable list, and the Live tab reminds you once to change the standard Wi-Fi password. [settings/wifi-panel]
- A Pi health panel. Power supply, heat, card space and errors, clock and tools, with a green, amber or red dot per row, only for facts the Pi can state for certain. [system/health]
- Recordings are MP4. Every recording is saved as an MP4: it plays on a phone and can be shared with the phone's share sheet, and on the TV the bar skips through it. [videos/recordings]
- The Live tab explains itself. In plain words, and a few switches moved to the panels they belong to (graphs, terminal). [live/status]
- A new Pi shows how to connect. Until a console password is set, the screen shows two QR codes in place of the idle screen: join the Pi's Wi-Fi, and open the console. It goes away by itself once a password is set. [settings/password]
- Choose your board. A new Pi starts with no beeper, LEDs or hat button set; Settings › Beeper, LEDs & buttons has a Board choice (nothing connected, NuclearHazard V5 hat, my own wiring). An updated Pi keeps the pins it had. [settings/hardware]
- Reset forgotten passwords with a button. A GPIO button held for 10 seconds resets the console password, SSH and the Pi's Wi-Fi to “ungoggled”, like the reset-password file but without taking the card out. Not set up by default. [settings/hardware]
- A tidier System tab. Pi health is a grid of tiles with an icon and a status each, the list of what changed in an update is a list of cards, and the buttons of the System panel are grouped (power, diagnostics, settings file, guided tour). [system/health]
- News for every version you skipped. After an update the guided sheet tells what is new since the version your phone last saw, for up to the last five versions, not only for the newest one. [system/system-panel]
- QR codes on the TV. In the Spectator stream panel, switch on the codes for the TV: beside the live picture, or over the whole screen, so people standing around can scan them (join the Wi-Fi, open the stream page). Off again after a restart. [live/stream]
- The console on a touch screen. A touch screen on the Pi's ribbon-cable port (DSI) shows the console like a phone does: tap, scroll with sharp text, swipe sideways to the next tab, and type with its own keyboard (German or English, with every symbol a Wi-Fi password can hold). One switch and a size choice under Settings › Touch screen; the live picture on HDMI always comes first. [settings/touch-panel]
- The picture follows the monitor. With two monitors and the HDMI port on Automatic, unplugging the monitor with the picture moves the picture (and a playing video) to the other one. A monitor without the picture stays black instead of showing text. [settings/hdmi]

### Details

- **New: the web interface on a DSI touch panel** (`src/panel/`, `GET /api/panel`, `POST /api/panel/restart`, `POST /api/panel/install-browser`, settings `panel_enabled` (on) and `panel_scale` (125 %), Settings › Touch screen, wiki `touch-panel`). A plain Xorg (`xorg.rs`: the `fbdev` driver on the console framebuffer `/dev/fb0`, ShadowFB, 16 bit, no GPU, no automatic devices, `-sharevts -novtswitch -nocursor -noreset -nolisten tcp -s 0 -dpms -background none -displayfd`, its configuration and an X authority cookie in `/run/dji-hdmi/panel-x`) draws into the framebuffer's top-left window, which the panel's CRTC scans out; the X screen comes out at the panel's 800x480 by itself (the fbdev emulation reports the smallest output as visible). An ordinary Chromium window on it (`browser.rs`: `--ozone-platform=x11 --kiosk --disable-gpu`, the size setting as `--force-device-scale-factor`) shows `https://127.0.0.1/?panel=1`; the touch controller (found by its capabilities in `/proc/bus/input/devices`) reaches it through X and libinput, so taps, scrolling with its fling, long presses and text selection are Chromium's own (`--touch-slop-distance=4`: scrolling starts after 4 DIP instead of about 15). The DevTools protocol over two pipes (no port) only hands the browser its session (`auth::Store::login_panel`, `Storage.setCookies`, accepted from loopback only, renewed after a password change), opens the page and clears its history. The browser never leaves the Pi (`--host-resolver-rules`). Both run in transient scopes (`systemd-run --scope`) with CPU and IO weight 10 and `oom_score_adj` 1000; Xorg's scope allows only the framebuffer, input devices and the console ttys (`DevicePolicy=closed`: its start-up probe opens `/dev/dri/card*` read-write, which would make it the DRM master whenever nobody holds it), the browser's no device at all, and the browser starts with a plain environment (with a user session bus around it moved itself into a scope of its own). The browser starts only with 450 MB free (`MemAvailable`), is stopped below 120 MB or above 750 MB of its own, both restart with a growing wait after a crash of either, a touch controller that appears later starts them again, and while a live picture runs the browser's scope gets a CPU quota of one core in 10 ms steps (`CPUQuota=100%`, `CPUQuotaPeriodSec=10ms`; scrolling then about 52 pictures a second instead of 60; 60 % of a core gave 21-30 with gaps up to 130 ms). Nothing here takes the DRM master for longer than a moment: while Xorg starts or stops and while the kernel console is bound to or unbound from the framebuffer the service holds it (`display::hold_master`), because Xorg's framebuffer set-up (FBIOPUT_VSCREENINFO, unblank) and the console's make the kernel's console emulation commit to every screen when nobody holds it (measured in the spike: HDMI showed the console for 4.3 s at an Xorg start next to the idle picture); with it held those commits are refused and HDMI keeps its picture (checked with the planes in debugfs every 20 ms: idle picture, mpv and kmssink, panel off/on, the Restart button, Chromium and Xorg killed; the service holds the master for 40-250 ms and gives it back). The kernel console is unbound while the panel shows our picture and bound again (window blanked) when it stops, also at a service stop. Without its software, with too little memory or while starting, the panel shows its own picture (logo and one line), which Xorg keeps until the browser's window covers it. Nothing happens without a DSI panel or on an instance started with `--output none`. The profile lives in `/var/lib/dji-hdmi/panel-browser` (an empty one after a failed start). Measured on the test Pi with the installed test package, touches written into the touch controller's event device (not a real finger), Settings tab, 800x480 at 125 %, the same scripts as before (`xorg_fbrate.py` counts changed pictures in the panel's window): 57-60 pictures a second while scrolling (fast swipes and slow drags), no gap over 37 ms; from the touch to the first changed row: start of a drag 37 ms (median, p95 45), dragging on 18 ms (p95 23), start of a quick swipe 14 ms (p95 37); Chromium about 50 % of one core while scrolling, Xorg 4-5 %, about 9 % at rest; memory 400-417 MB (Chromium) + 9 MB (Xorg); display server and browser up in about 3.5 s; text stays sharp while the page moves. The pictures are not synchronised with the panel's refresh (the fbdev driver has no way to): most scroll pictures are written while the panel draws, so a seam could show while scrolling (the owner saw none on the panel). The earlier screencast design of the test packages (headless Chromium, JPEG pictures copied into the framebuffer, scrolling decided by the service) reached 47-54 pictures a second at 113-131 % of a core with blurred text while moving; it is gone, and with it its wait for the panel's vertical blank, which in test packages 0.3.67-0.3.70 kept a DRM file that had become the master and locked HDMI out.
- **New: a sideways swipe goes to the next tab on the touch panel** (`PanelChrome.tsx`, `swipeDirection` in `panel-mode.ts`, unit-tested): a quick sideways swipe (at least 60 CSS px, twice as far sideways as up or down, within 0.7 s) goes to the next or previous tab in the tab-bar order (Live, Videos, Settings, System), without wrap-around, replacing the history entry. The page decides it from passive touch listeners, so taps, scrolling and long presses are never held up or swallowed; not with a dialog, the help sheet or the keyboard open, nor when the finger starts on a slider, a graph, the terminal, the keyboard, the field being typed in or anything that scrolls sideways. Chromium's own history swipe stays off (`--disable-features=OverscrollHistoryNavigation`, `overscroll-behavior: none`, the history cleared once the page is up): it used to run back through the visited tabs to a white page. Checked on the panel with injected swipes on every tab, both ways (the ends do nothing, no white page), and with the keyboard and the help sheet open. A long press no longer opens the browser's own context menu (Back, Print, Save as: a window of its own); the text selection in a field (Cut/Copy/Paste) still comes.
- **New: a monitor without the picture stays black, and the picture follows the monitor** (`display.rs`, `video.rs`). The service drives one HDMI output; every other connected HDMI output used to show the kernel console's framebuffer (text, and with a touch panel the panel's picture in its top-left corner). A `Blanker` with a DRM file of its own puts a black buffer (full HD at most, so at most 8 MB) on each of them whenever the service sets its picture, and every 5 s after that when something changed (a monitor plugged in later, the console back after a hotplug); it lets go of one that gets the picture or is unplugged. It is the DRM master only for that moment and leaves the outputs alone while kmssink or mpv hold the master (a monitor plugged in during a clip stays dark until the clip ends). The live decoder, the TV QR picture, mpv and the chosen output are not touched. **Fixed (automatic port, found by the owner with two monitors): unplugging the monitor with the idle picture did not move it to the other monitor.** The image forces HDMI-A-1 "connected" (`video=HDMI-A-1:1920x1080@60D` on the kernel command line, so a Pi booted without a monitor still has a mode), and the display code took "connected" for "a monitor is there", so the picture stayed on the forced, now empty, port, while the web interface (which looks at the EDID) had noticed. Now a port with a monitor (an EDID could be read; a forced probe reads it again) wins over one that only reads connected; the port in use stays while it keeps its monitor (a monitor that comes back does not take the picture back); without a monitor anywhere the forced port keeps the picture as before. The picture moves within about 3 s and the live decoder and the idle video start again there (kmssink and mpv are now started on the chosen connector; they used to pick the first connected one themselves); a playing USB video or recording starts again on the other monitor where it was (`mpv --start`). A port chosen in Settings never moves (unchanged: nothing while it is unplugged). Simulated on the test Pi without touching a cable (`off`/`on-digital`/`detect` written to `/sys/class/drm/card1-HDMI-A-*/status`): two rounds back and forth with the touch panel on, the picture moved each time and the other monitor was black; with a recording playing it moved on at 5.0 s and back at 18.9 s. Not checked with real cables or goggles. Also: the idle picture is drawn before the DRM master is taken (a 4K one held it for about 3.6 s, long enough for a starting kmssink or mpv to find it taken).
- **New: panel mode of the console** (`?panel=1`, `panel-mode.ts`, `PanelChrome.tsx`): no background art, blur, shadows or transitions (they halved the pictures a second in software rendering), the phone layout with the tab bar at the bottom at every size, larger touch targets, `<select>` lists drawn in the page (`appearance: base-select`, in the page's own look and size), help pages in a sheet with a Close button, a short notice instead of downloads, file choosers and the spectator page, no Log out, no clock setting from the panel (its clock is the Pi's own), no tour opening by itself, and the live preview at one picture a second.
- **New: an on-screen keyboard for the touch panel** (`keyboard.ts`, `PanelKeyboard.tsx`): German QWERTZ with ä ö ü ß or English QWERTY (globe key, remembered), Shift (twice: caps lock), a layer with digits and all 32 ASCII symbols, space, Backspace with key repeat, Enter (a real `keydown`, then the form is submitted), and a hide key. Keys act on `pointerdown` and cancel it, so the field keeps its focus and caret; React-controlled fields get the native value setter and an `input` event, `contenteditable` gets the editing commands. The field is scrolled above the keyboard; in an open dialog the keyboard is drawn inside the dialog. Checked with taps through the DevTools protocol on the Pi (18 checks: typing incl. symbols and umlauts, caret and selection, repeat, layout memory, Enter, hide, outside tap).
- **Image:** `scripts/provision-image.sh` installs `chromium xserver-xorg-core xserver-xorg-video-fbdev xserver-xorg-input-libinput` (no recommends; Chromium pulled seven packages, about 390 MB installed, 168 MB of packages; the display server about 23 more small packages, about 15 MB installed, 8 MB of packages; a test keeps the list equal to the install button's). An updated Pi does not get them by the update: Settings › Touch screen offers to install what is missing with apt while the Pi has internet (`systemd-run` unit `ungoggled-browser-install`, so a service restart does not cut it off; plain-words errors for no internet, a full card, a busy apt); a Pi that has the browser from an earlier test package but no display server is offered the install again (`GET /api/panel` says what is `missing`).

- **New: QR codes for spectators on the TV** (`src/tv_qr.rs`, `src/tv_picture.rs`, `GET/POST /api/stream/tv-qr`, Spectator stream panel). Only while switched on by hand, never remembered, never on the idle screen by itself. **Beside the picture:** the QR picture is the screen's primary plane (the same way the idle screen and notices are shown), the live decoder starts again with `kmssink render-rectangle=<x,y,w,h>` so the display chip scales the video into the free area; no extra load on the Pi (an overlay on top of the picture is not possible: `kmssink` holds the display while it plays, and drawing into the frames would give up the direct hardware path). **Full screen:** the decoder stops showing (it keeps decoding into a `fakesink` only while the console's preview is on); the stream, the recording and the phones' view go on. Switching restarts the TV's decoder once (about a second); the goggles, the recording and the spectators are not touched. The picture follows the network (a joined Wi-Fi, a changed address) while it is on; on a joined network only the stream address is shown. The Wi-Fi name and password of the Pi's own access point are in the picture, because the pilot switched it on to let people join.

- **Changed: the update notes, the Pi health panel and the System panel were redesigned** (`NoteList`, `Health.tsx` with `health-icons.ts`, the grouped System panel in `App.tsx`): notes as cards with an icon (taken from the note's panel hint, or the console's own note of the same text when a package carries none; an old package's plain bullet is shown as one text), health rows as bordered tiles in a grid (4 columns on a desktop, 1 on a phone) with an icon per row id of `health.rs` and the status as a word, and four groups in the System panel, each with its own help link (`power-actions`, `log`, `settings-backup`, `start-walkthrough`).
- **Changed: the guided "what's new" sheet covers the last five versions.** The build puts the `### In short` lists of the newest five numbered CHANGELOG sections (and the unreleased one in front) into the console (`recentNotes`, `__RELEASE_HISTORY__`). A phone that last saw the notes of an older version is shown the notes of every release since, newest first, each card marked with its version ("New since v0.3.49"); a phone that is one version behind gets the sheet of this version as before; the tour for a phone that has never had one is unchanged. `System > What's new` still shows this version only. The `### In short` lists of 0.3.50 to 0.3.53 were written afterwards from their sections, so these releases count too.
- **New: recordings are saved as MP4, not as a raw stream.** A flight part, a crash clip, "Save last 30 seconds now" and "Replay on TV" become `<name>.mp4` when they are saved (`mp4::write_mp4`, no re-encoding; written to `<name>.mp4.part`, synced and renamed, so a cut power never leaves a short file that looks finished). A manual recording is still written raw while it runs, because that survives a cut power, and becomes the MP4 when it is stopped (in the background; skipped with less than 2 GB to spare). Whatever cannot be made into an MP4 (no complete picture, no stream parameters) is kept as the raw `.h264`, so nothing that was recorded is lost; the same goes for a recording a power cut left behind and for all recordings from before this release, which are not touched. The MP4 holds the measured frame rate, so no `.fps` note is written beside it. MP4s are pruned, listed, downloaded (`GET /api/recordings/{name}`, `video/mp4`, `Range`) and played like the raw files; "Download MP4" of an MP4 is the file itself. Checked on the Pi with a real recording of the goggles (961 pictures, 32.03 s at 30 fps): mpv knows the length and the frame rate and skips to any position with software and hardware decoding.
- **Fixed: a raw recording played on the TV at the wrong speed, without a length, and ended when the bar was dragged.** The stream holds no timing, so mpv assumed 25 pictures a second and knew no length; the bar showed the end, and a drag made mpv drop the file (checked on the Pi with software and hardware decoding, over mpv's control socket: every seek in the raw file leaves mpv idle, and reloading the file at a start position ends right away as well), which the render loop took for the end of the clip and showed the Linux console. Now mpv gets the recording's measured rate (`name.fps`, else 30, as for the MP4), the length is the number of pictures divided by that rate (counted once per file by `mp4::picture_count`, `recording::raw_duration`), and `usb-videos/status` says `seekable: false` for a raw recording: the bar only shows progress, and `usb-videos/seek` refuses. Recordings are MP4 now, which mpv can skip through; this only concerns the raw files that remain (see above).
- **Changed: the log says "USB suspend" once per series** instead of up to 50 times a second while the cable is out.

- **New: a weak power supply or an overheating Pi is shown in the console.** A red notice appears on the Live tab while the Pi reports under-voltage (or slows itself down), and the System tab remembers that it happened since the Pi started. It used to be in the log only. A new help entry explains what to do.
- **Changed: the Live tab explains itself in plain words** instead of hover tooltips that a phone cannot show ("No goggles on the USB-C port", "Goggles plugged in, not answering yet", "Goggles connected. Waiting for the drone's picture").
- **Changed: the spectator stream page opens over plain `http://`**, so a spectator's phone no longer meets the browser's certificate warning. The console itself stays on HTTPS. The QR code and the link use the plain address.
- **Changed: the spectator stream has one switch and a quality choice** ("Original", "Reduced") instead of two switches that excluded each other, and shows how many people are watching.
- **New: the recording panels show how much room is left** on the SD card or USB drive, how much the recordings take, and which ones are removed by themselves (the 5 newest auto-recorded flights, 3 crash clips).
- **Changed: fewer panels on the Settings tab.** The graph switches moved into the Graphs panel (chips above the graphs) and the terminal switch into the Terminal panel on the System tab. Stop/start receiver moved into the Diagnostics fold, "Sync Time" became a status line with a small "set it from this phone" button, and the raw "Hardware report" link is gone (the diagnostics download contains it).
- **Changed: an update keeps every setting by itself.** A setting added in a later release used to fall back to its default at the first update after it was introduced (this happened to the chosen HDMI output once); the migration now carries every value over and only replaces the ones that no longer fit.
- **Changed: the reduced-quality spectator relay runs at low priority** (`nice -n 15`, `avdec_h264 max-threads=2`, `x264enc threads=2`, nearest-neighbour scaling). On the test Pi the relay runs with nice 15 and delivers a valid MPEG-TS with a stand-in picture; whether it removes the black flicker some pilots saw could not be checked without a real flight. The bigger fix (reuse the already decoded picture of the live pipeline) is still open.
- **New: MP4 download and share for recordings** (`GET /api/recordings/{name}/mp4`, E3/N6). A small writer of our own (`src/mp4.rs`, two passes, small memory whatever the size) wraps the raw H.264 into an MP4 without re-encoding: one track, constant frame duration, pictures before the first keyframe left out. (GStreamer's `mp4mux` refuses these files: "Buffer has no PTS" in every variant tried on the Pi.) It is written into a temporary file next to the recording that is unlinked at once and streamed from the open handle; one conversion at a time, refused when the drive has less free space than the recording needs. The goggles' own timing cannot be trusted, so the camera's frame rate is measured while the picture arrives and written beside every recording (`name.fps`, snapped to 24/25/30/48/50/60/90/100/120 within 2.5 %) and used as the MP4's frame rate; recordings without such a note are made at 30 fps. A picture of 1080p or less that the goggles label level 5.2 is relabelled 4.2 in the MP4 (one byte, in `avcC` and in every in-band SPS), because phone decoders refuse 5.2 (the same finding as for the spectator stream); the temporary file is unlinked before the first byte is written, so a crash leaves nothing behind. The frame rate is the median of the last 30 seconds of one-second samples (a partial first second or a link that breaks up before a crash does not drag it off), and a manual recording gets it again when it stops. A recording or a flight part that does not begin with a keyframe header gets the stream's current SPS/PPS in front, so it can be made into an MP4 too. Checked on the Pi: the MP4 of a built-in video decodes completely with GStreamer (480 pictures, last one at 15.97 s) and its length follows the noted rate. The recordings list has **Download MP4**, **Share** (phones, clips up to 150 MB) and a small link to the raw file.
- **New: Pi health panel** (`GET /api/health`, `src/health.rs`; also `health.json` in the diagnostics download). Rows: power flags, temperature (amber from 70, red from 80 °C), free space (amber below 3 GB, red below 1 GB), whether the system filled the card, card errors counted from the kernel log (only `mmcblk0` lines, not the Wi-Fi chip) and a read-only root, how many of the last starts ended without a shutdown (information only), clock, software and pending restart, mpv and the stream plugins, Wi-Fi.
- **Changed after the final review:** the "saved" tone waits until every copy to the card has finished (a counter of running saves); "Replay on TV" saves its clip as `replay-*.h264` (the newest two are kept, and saving a clip now respects the 2 GB reserve); the MP4 conversion also keeps the reserve; Share is two taps (prepare, then "Share now") because browsers only open the share sheet straight from a tap; the "Keep this mode?" revert has a backstop on the Pi (20 s, `POST /api/settings/confirm-mode` cancels it), so it also works when the page was closed; health: only real I/O errors count as card errors, and the card-size row is only judged when the system runs from the card.
- **New: "Keep this mode?" after a 4K60 mode, Wi-Fi rename without a password, a tappable list of scanned networks, a reminder to change the standard Wi-Fi password.** The reminder (Live tab, `FirstStartCard`) shows while `wifi::status` reports `default_password` and goes away with "Not now" or by changing the password. The confirmation is counted in the browser; the status now carries `http_port` so the spectator link names the right port when it is not 80.
- **New: replay on the TV and four more button actions.** `POST /api/recording/replay` saves the ring buffer and plays it through the existing recording playback (refused while a live picture runs or an update installs). New GPIO button actions `replay_clip`, `toggle_stream`, `stop_playback`, `next_idle_screen`. The beeper plays two rising notes for an action that was done, two low notes for one that was refused, and three rising notes when a whole flight or crash clip has been written to the card (not for each part of a long flight).
- **New: guided goggles test** ("Test my goggles"). It follows `/api/status` through five steps (USB attached, handshake, picture, screen with a Yes/No question, 20 s steady) with a timeout each, and ends with one verdict and one thing to check (cable, drone, HDMI, power...). It only reads, it never restarts the receiver. New `GET /api/diagnosis/summary` counts the last 30 days of the log (pictures started and lost, time to the first picture, USB and HDMI drop-outs, power problems, hottest temperature); the same summary is in the diagnostics download as `log-summary.json`.
- **Changed: the spectator page explains itself.** A small public status (`/api/watch-status`: off, waiting or live, nothing else, no input) lets it say "The stream is switched off" or "Waiting for the pilot's picture" instead of an error, start playing by itself when the picture arrives, reconnect after a break, and offers a Fullscreen button and a LIVE mark.
- **New: advice before installing an update** (a live picture or recording is running, the power supply is weak, the SD card is almost full; nothing is blocked) and a "What changed" list afterwards, taken from the package's `### In short` list.
- **New: export and import of the settings** (System tab). The export is `ungoggled-settings.json` (no passwords); the import reads it as tolerantly as an update does and lists what did not fit.
- **New: a damaged update download is noticed on the phone,** and when the download fails the update panel shows a plain link that saves the file with the phone's browser, to be chosen in the upload box. (The update server's `latest.json` can now carry a `sha256`.)
- **Changed: auto-record saves a flight in parts of about a minute** (at a keyframe, so each part plays on its own), where it used to save only when the Pi's memory was a third full or the picture stopped. Cutting the power without a shutdown now loses about the last minute of a flight, not up to a quarter gigabyte. A finished part is written out to the card (`fsync`) before it gets its final name, and what arrives while a part is being closed is kept.
- **Changed: no GPIO pin is set on a new install** (`Settings::default`: the beeper, the shutdown button and the three LEDs are off). Until now every Pi started with the NuclearHazard V5 hat's pins (6, 19, 17, 23, 24) and listened on GPIO 19 whether a hat was there or not. The Settings panel has a **Board** list: *Nothing connected*, *NuclearHazard V5 hat* (fills in those pins) and *My own wiring* (every pin by hand); it only changes these five pins, never the extra buttons. A `settings.json` that exists keeps what it says; a pin key that such a file does not name (a file older than the key) still means the hat's pin, in `Store::open`, in the update's migration and in an import (`fill_legacy_pins`, tested), so no update switches a hat off. Only a missing file, or an empty object, gets the new defaults.
- **New: button action "Reset the passwords"** (`reset_access`, N8; `src/access_reset.rs`). Held for exactly 10 seconds (settings with another hold are refused when they are saved, and the action refuses it again), it removes the control password (`auth::Store::reset`: deletes `auth.json`, signs every session out, forgets the lockouts), puts the root password back with `chpasswd` and the Pi's access point to the name and password `ungoggled` (`wifi::reset_to_factory`, the normal Wi-Fi change, so it restarts the access point). The three parts run one after the other whatever the others did, the Wi-Fi last; a part that fails turns the whole action into a "refused" tone and a log line that says what was and was not done. Refused while an update installs and while a Wi-Fi change is running. A beeper tone of its own (one long low note, three short high ones). A server started with `UNGOGGLED_KEEP_SYSTEM_PASSWORD` (throwaway instances) only drops the control password. Never set by default.
- **New: the guided tour and the "what's new" sheet** (`web/src/walkthrough.ts`, `notes.ts`, `components/Walkthrough.tsx`; built from the owner's hand-over package after a Fable review). A phone that has never been walked through gets a tour of seven cards on its first visit (plug in, goggles test, record and replay, videos, auto-record, Wi-Fi, updates); a phone that has not seen the running version gets that version's `### In short` bullets, one card each. The bullets are read from `CHANGELOG.md` by the web build (`rsbuild.config.ts`, `source.define`) and so always belong to the code that shows them, for an update, a file install, a flashed image and a rollback alike (the package kept them in the phone's storage across the post-update reload, which cannot work for the first release that has it: the old console does the reloading). Each bullet is `Short title. Text. [tab/id]`; the hint names the panel "Show me" jumps to (a keyword guess had put four of the thirteen real bullets on the wrong panel), `scripts/version.py` strips it from `latest.json` and the wiki, and a test keeps every hint, every card target and every wiki chapter real. Closing a sheet marks it as seen in that phone's `localStorage` (`ungoggled-walkthrough`; nothing is stored on the Pi); a browser that refuses storage never gets a sheet by itself (reading `localStorage` can throw: no crash), and a browser without `<dialog>.showModal` gets none either. Notes of a build without a version number (`## Unreleased`) are only a click away (System > What's new). Panels got stable ids (`status`, `goggles-test-link`, `recording`, `recordings`, `stream`, `goggles`, `hdmi`, `hardware`, `usb`, `system-panel`; the System panel is not `system`, that is the tab link's hash). The System panel has `Show the tour`, `What's new` and a switch for the sheets that open by themselves. `scripts/version.py` now reads `CHANGELOG.md` as UTF-8.
- **New: the first-start screen with QR codes** (N7; `src/first_start.rs`, `assets::render_first_start`). While no control password is set and the Pi is its own access point (not joined to another network, which has its own address screen), the idle screen is replaced by a 1920x1080 picture with two QR codes: the Wi-Fi (`WIFI:S:...;T:WPA;P:...;;`, drawn from the access point's real name) and `http://<address of the access point>` (`address1=` of its NetworkManager profile, else 192.168.50.1; the port when it is not 80). The Wi-Fi password appears (in the code and as text) only while it is the published factory one; a chosen password is never put on a screen. It uses the existing `network_notice` mechanism of `video.rs` (swapped only when no live picture is running), is checked every two seconds, and goes away when a password is set; it returns after the new password reset (N8). New dependency: the pure-Rust `qrcode` crate (no C code). Checked: unit tests (module-exact drawing, centring, the decision rules), the rendered picture decoded with OpenCV (all four codes, also at a third of the size and blurred), and read by eye. Not seen on a real screen.
- **Removed: the legacy gadgetfs transport** (`src/gadget.rs`, `--transport`, `--gadget-dir`). The service has used FunctionFS (`functionfs.rs`) for a long time; gadgetfs was a diagnostic path that lost the accessory handshake after a goggles reboot and is not mounted on an installed Pi. What both shared (`start_bulk`: the handshake driver, the reader of the goggles' stream, the identity replies, the stalled-write watchdog and `write_bulk`) moved unchanged into `src/usb_bulk.rs` with its two tests; the descriptor test went with the gadgetfs descriptors. The startup log lines no longer say `transport=`. **Needs one run with real goggles** (the receiver must still link, show the picture and survive a goggles reboot): the code is the same text in another file, and the Pi-side checks (service starts, FunctionFS ready, USB state) pass, but the host side of the USB path was not exercised.
- **Note for a switch back to 0.3.53:** that version reads the extra buttons as a whole, so one button with an action it does not know (`reset_access`, `replay_clip`, `toggle_stream`, `stop_playback`, `next_idle_screen`) makes it drop all extra buttons, with a warning. Pins and all other settings survive.
- **Changed after the last review:** every notice picture on the TV (joined network, first start) gets a new file name, so a changed notice is really shown (the display rebuilt only when the path changed); the first-start screen draws no Wi-Fi code for a password it does not show (a code without it would read as an open network); the password reset resets root first, waits for a running Wi-Fi change instead of failing, and keeps a joined home network from taking the radio back at the next boot; a settings file that is damaged beyond reading, or has a pin clash, keeps the hat's pins as before; importing a file that holds a reset button warns; the walkthrough sheet notices when the browser closes it by itself.
- **Tests:** `tests/smoke.py` runs again (it had failed since the plain-HTTP port started redirecting the API to HTTPS in 0.3.54): it talks TLS, logs in, and checks that the settings and recording routes answer 401 without a session while `/api/watch-status` and `/api/auth` stay public. The slow terminal test waits up to 15 s per attempt. The unused GitHub release checker (`newestRelease`, the upstream repository constant) was removed from `web/src/release-version.ts`.
- Shorter hints in the HDMI panel.

## 0.3.53

### In short

- A damaged settings file does not stop the Pi. It is kept as a copy, every setting that can still be read is taken over, and the rest falls back to the defaults.
- No more blank screen for unrelated settings. Changing the stream, recording, buttons or the goggles type no longer rebuilds the picture.
- The Pi remembers the time. After a restart the clock no longer jumps back to the day the image was built, so the log and new recordings carry the right date. [system/system-panel]
- More robust start and updates. A hanging USB video, a USB connection that stops taking data, a crash in a background task or an update that died halfway can no longer freeze the picture or block reboot and shut down.
- Safer boot setup. The fan setting, a lost config file and a failed module install are looked after by themselves; the console says when one restart is needed.

### Details

- **Fixed: a damaged settings file no longer stops the Pi from starting.** It is kept as a copy (`settings.json.bad-...`), every setting that can still be read is taken over, and the rest falls back to the defaults.
- **Fixed: changing an unrelated setting no longer blanks the screen.** Stream, recording, buttons, pins, the goggles type and the like are applied without rebuilding the picture; only HDMI output, preview and stretching still do.
- **Fixed: a USB video whose player hangs now ends by itself** instead of slowing the whole receiver down.
- **Fixed: reboot and shut down work when an update died halfway** and left its state as "installing"; only a really running update still blocks them.
- **Fixed: the Pi's clock is only sent to the air unit once it is right** (set from the browser or by network time). A Pi without a battery clock used to tell the air unit the time of its last shutdown.
- **Fixed: a USB connection that stops accepting data no longer freezes the video.** The receiver restarts after ten seconds.
- **Fixed: one crash in a background task can no longer take the whole web interface down.**
- **Fixed: after every restart the Pi's clock went back to the day the image was built** (the web interface only set it again when somebody opened it), so the log, new recordings and file dates carried a wrong date. The Pi now remembers the time while it is right (every five minutes and when it shuts down) and starts from there.
- **Fixed: a recording that cannot get a preview picture is no longer retried on every refresh of the list.**
- **Fixed: leftovers of a cut-short idle-screen video upload** are cleaned up at the next start.
- **Fixed: original FPV Goggles (V1/V2)** now take the USB interface over from a kernel driver that already holds it.
- **Safer boot configuration:** the fan overlay is left out (or removed again) when a pin setting uses GPIO 14, when the serial console is on, or when `# ungoggled: no-fan` stands in `config.txt`; overlay parameters added later no longer attach to our overlay; the record of held kernel packages is saved before the module is loaded; a failed module install is retried once per boot instead of at every start; a lost or empty `config.txt` is restored from the backup; the "restart once" notice follows changes to the boot files and no longer goes stale.
- **More robust image build and start:** the Raspberry Pi OS download and the extracted image are checked and redone if incomplete; the service now starts even if the USB gadget or a video plugin is missing (the web interface stays reachable to fix it); the image check covers the spectator-stream plugins and mpv.
- Help center: the console links to the log chapter and the 4K note; messages repeated after a receiver restart are logged again.

## 0.3.52

### In short

- One password for everything. The console password is now also the Pi's SSH and root password. Forgot it? An empty file named reset-password on the SD card's boot drive gives a fresh start. [settings/password]
- A new help center. The ? next to every panel opens a searchable help with a pin diagram and wiring pictures, and it works without internet.
- Choose your goggles. Settings, Goggles: Automatic, Goggles 3, Goggles 2 or FPV Goggles V1/V2. [settings/goggles]
- More buttons on GPIO pins. Up to four extra buttons can shut down, reboot, save a clip, record or run a script of your own. [settings/hardware]
- A log that survives power cuts. It is kept for 30 days on the SD card with much more about the goggles, and Download diagnostics contains it. [system/system-panel]
- Long flights are saved in parts. A flight is saved in parts of about a minute, so cutting the power loses at most the last minute, and big recordings download without filling the Pi's memory. [settings/recording-settings]
- Many smaller fixes. The spectator page works without internet, older phones show the console again, two devices no longer undo each other's settings, deleting a recording asks first, and USB sticks are only opened as FAT, exFAT or NTFS.

### Details

- **New: the log is kept for 30 days, across reboots.** It used to live in the Pi's memory and was gone at every power cut, so afterwards nobody could see what had gone wrong. It now goes to the SD card and rolls over by itself: lines older than 30 days are dropped, and so is the oldest part as soon as the log reaches 100 MB, so it can never fill the card. **Download diagnostics** (System tab) contains it, together with the Pi's kernel messages (USB, under-voltage, SD card), the remembered goggles and the USB state.
- **New: much more in the log about the goggles.** When the goggles connected, which protocol was tried and which one produced the first picture, USB suspend/resume, every kind of control message the goggles send, every change of the picture state, a one-line summary every minute while goggles are attached (picture rate, decoder starts, temperature), and warnings when the Pi reports under-voltage or overheating.
- **Fixed: Goggles 3 could be sent the Goggles 2 start sequence while the drone was still off.** Goggles that have shown a picture once are now kept with the protocol that worked and never probed with the other one. Goggles seen for the first time try the other protocol less and less often (the Goggles 3 phase doubles each round, up to two minutes) instead of every twenty seconds.
- **New: a new help center** (the **?** next to every panel): searchable, with a Raspberry Pi 4B pin diagram (which GPIO sits on which pin, and what ungoggled uses), wiring pictures for the beeper, LEDs, buttons and fan, drawings of the settings, a troubleshooting section and a glossary. It works without internet, on the Pi's own Wi-Fi. The hint texts in the web interface are now a single short line; the explanations moved into the help center.
- **New: choose the goggles type in the web interface** (Settings, first panel): Automatic, Goggles 3, Goggles 2 or FPV Goggles V1/V2. A fixed choice never tries any other protocol; changing it restarts the receiver. `UNGOGGLED_GOGGLES` in `/etc/default/dji-hdmi` still works while the choice says Automatic.
- **New: up to four more buttons on GPIO pins** (Settings, Beeper, LEDs & buttons). A momentary switch between a pin and ground can shut the Pi down, reboot it, save the last 30 seconds, start/stop a recording, restart the receiver, or run a script of your own (`/var/lib/dji-hdmi/button-scripts/`). Shutdown and reboot default to a two-second hold so a knock in the bag does nothing; a button on GPIO 3 (physical pins 5 and 6; "Add power button" sets it up) also starts a Pi that was shut down.
- **Fixed: original FPV Goggles (V1/V2) that stop sending without any USB error stayed silent forever.** The start packet is now sent again after 10 seconds of silence, and the connection is rebuilt after 90 seconds. A picture decoder that had to restart no longer waits for the next parameter set: it starts at the next full picture.
- **Fixed: a changed control port (`--control-port`) was used for sending but not for the goggles' answers.**
- **Changed: one password for everything.** The control password is now also the Pi's SSH and root password (and the one the web terminal asks for). Until you set a control password nothing changes: both are still `ungoggled`. Setting or changing the control password sets the other as well, and a Pi that already has a control password takes it over the first time you log in after this update. Forgot it? Put an empty file named `reset-password` on the SD card's small boot drive (the one with `config.txt`, it opens on Windows and Mac) and start the Pi: the control password is removed (the next visit asks for a new one) and SSH/root is back to `ungoggled`. The control password must now be at least 8 characters on the Pi's side too.
- **New: change the password in the web interface** (Settings, Password): current password, new password twice. It changes the Pi's SSH/root password with it, and every other device has to log in again.
- **Fixed: the spectator page needed the internet.** Its video player was loaded from a public server, so on the Pi's own Wi-Fi (no internet) the page stayed on "Connecting…". The player now comes from the Pi itself.
- **Safer: USB drives are only opened as FAT, exFAT or NTFS** (what cameras, memory cards and Windows use). A stick with another filesystem, ext4 for example, is no longer mounted.
- **Safer login:** the session cookie is only sent over HTTPS; many wrong passwords from different addresses slow the login down for everybody; one typo weeks ago no longer counts towards a lockout; two people opening a brand-new Pi at the same moment can no longer both set the first password; the password file is written safely (a power cut can no longer leave a half-written one that stops the Pi from starting) and is readable by root only.
- **Fixed: the console said "Disconnected" on older iPhones and Android phones** although the Pi was fine. The status check used a browser feature that those phones do not have.
- **Fixed: two devices could silently undo each other's settings.** Every change is now merged into the current settings on the Pi instead of sending a whole old copy back.
- **Deleting a recording now asks first.**
- **Fixed: long flights.** With "Auto-record every flight" a flight is kept in the Pi's memory until it lands, and a long one could fill that memory. It is now saved in parts (`flight-…-2.h264`, …) when the memory gets full; the five newest flights are kept, all parts of a flight count as one. Saving no longer freezes the picture or the web page, a copy that is cut short never shows up as a finished recording, and switching off the Pi waits for the copy to finish.
- **Fixed: downloading a big recording could run the Pi out of memory** and take the live picture down with it. Recordings are now streamed from the card, and a download that broke can continue.
- **Fixed: a Wi-Fi scan that the phone gave up on blocked every later Wi-Fi change** (and updates) until the Pi's service was restarted.
- **Fixed: a wrong power-button pin switched the Pi off right after every start.** The button only counts once it has been seen released.
- **Fixed: the picture could freeze for seconds when a USB stick was plugged in or pulled** with "Record to USB" on. A drive that is slow to open no longer holds up the live picture; a stick that cannot be opened is retried every 30 seconds instead of every 2.
- **Fixed: the screen could stay dead while the web interface still worked** after a rare internal error. The service now restarts itself.
- **Fixed: "stretch to fill" could switch itself off for the whole flight** when the picture decoder was only slow to start the very first time.
- **Fixed: a clip tapped in the moment the previous one ended was dropped.**
- **Fixed: 4K at 60 Hz is never switched on next to a manual `hevc_freq` or `over_voltage` setting** in `config.txt`: that combination switches the Pi's HDMI output off.
- The spectator stream at "Low quality" can no longer slow the live HDMI picture down when the Pi cannot keep up with re-encoding; and if it cannot start, it is retried every 15 seconds instead of constantly.
- The three built-in waiting-screen videos are no longer rewritten (15 MB) on every start, which protects the SD card.
- The service gets 30 seconds to stop (it was 5) so a flight can be saved, and a higher open-files limit.

## 0.3.51

### In short

- 4K at 60 Hz. On the HDMI port next to the USB-C port, with a high-speed cable; one restart after the update is needed and the console says so. [settings/hdmi]
- A fan that switches itself on. A fan on GPIO 14 now starts from 60 °C.

### Details

- **New: 4K at 60 Hz on the first HDMI port.** The Pi's boot setting `hdmi_enable_4kp60` is now switched on by the update, and in new flash images. The video chip then runs a little faster (550 instead of 500 MHz), which plays big action-camera clips a few pictures per second smoother, and a monitor that can do it now lists 3840x2160 at 50 and 60 Hz in Settings, HDMI. This needs one restart of the Pi after the update; the interface tells you when. 4K at 60 Hz only works on the HDMI port next to the USB-C port and needs a high-speed HDMI cable; "Automatic" still picks 1080p. A value set by hand in `config.txt` wins.
- **New: the fan switches on from 60 C.** A fan on GPIO 14 (what raspi-config sets up under Performance Options, Fan) is now controlled by the Pi's own temperature from 60 C by default, also after the one restart. A fan that was already set up by hand (another pin or temperature) is left as it is. A Pi without a fan is not affected.

## 0.3.50

### In short

- Pulling out the action camera stops the player. The Pi no longer stays on its text console: playback stops by itself and the idle screen comes back. [videos/usb]

### Details

- **Fixed: pulling the action camera out of the Pi while a clip was playing left the screen on the Pi's text console, with the player and the list of clips still shown in the web interface.** Playback now stops by itself, exactly as if Stop had been pressed, and the idle screen comes back within a few seconds. The same happens whenever the player stops for another reason (the clip ends, or the file can no longer be read). The list of clips is hidden while no USB drive is detected, and a clip from a drive that is gone can no longer be started.
- A drive pulled out during playback no longer leaves a dead mount behind on the Pi.

## 0.3.49

- **Fixed: after switching the monitor off and on again, the Pi showed its text console instead of the picture until the service was restarted.** The Pi now notices that its picture is no longer on the output (within a few seconds) and puts it back, whether the monitor was away for a moment or for a while.
- **New: stretch to fill the screen.** Two new switches in Settings → HDMI, "Stretch the live picture to fill the screen" and "Stretch USB videos to fill the screen", pull a 4:3 picture over the whole 16:9 screen instead of showing black bars at the sides. Both are off by default, so nothing changes unless you switch them on; the USB one also works while a video is playing. It makes no difference to how smoothly a video plays. The Pi's display chip refuses to stretch some live picture sizes; those are shown as they arrive, after a short hiccup when the picture starts.
- **Slightly smoother USB playback of big action-cam clips.** The Pi no longer redraws a full-screen layer for on-screen text that this player never uses, which frees memory bandwidth for the video decoder: about 10 % more pictures per second on a DJI Action 2 4K 60 fps clip (35 to 38) and an Osmo/O4 clip (45 to 50). Real time at 60 fps is still out of reach for the Pi 4's decoder; the speed line under the time bar shows how close a clip gets. (An idea to gain more by showing the picture a little smaller was tried and dropped: it made the colours wrong.)
- **Fixed: large action-cam clips (e.g. DJI Action 2 4K) could turn the HDMI picture black during USB playback.** The Pi's video chip lowered its own clock while decoding, too far for scaling such a big picture down to the screen. It now keeps a minimum clock speed. This and the two items below are boot settings: they arrive with the update and switch on after the Pi's next restart — the interface shows a "Restart the Pi once" notice until then (no automatic restart, so never mid-flight).
- The Pi's video memory pool is raised to the size new flash images already use (640 MiB) on older installations that still have the smaller default, so HEVC clips that need it play there too.
- The hardware HEVC (H.265) decoder now gets its own reserved memory for its internal working buffers (a fixed version of the Raspberry Pi's decoder driver, built for exactly this Pi kernel), so video playback can no longer starve it of memory. Because that driver is built for one specific kernel, the Pi's kernel is now kept at that version (no kernel upgrades through apt) until an official kernel carries the fix. On any other kernel this part is skipped automatically and the stock driver is used; if the fixed driver ever fails to load, the Pi switches back to the stock one by itself.
- Flash images and updated Pis now share one mechanism for these boot settings, so a freshly flashed card and an updated one end up identical.
- **Fixed: every update and every switch back reset a manually chosen HDMI output to automatic.** The settings carry-over did not know that one setting; it is kept now.
- The Pi's own access point stays on channel 36. The move to channel 100 announced in 0.3.42 was withdrawn: that channel needs radar detection (DFS), and the Pi 4's Wi-Fi chip could not start the access point on it at all.
- **New: the USB video player now shows how smoothly a clip really plays.** A line under the time bar gives the pictures per second that reach the screen and the speed compared with real time (1.00× is real time). The same number appears in the HDMI output box and in the "TV" line of the frame-rate graph, which stayed at 0 during USB playback before. Very large action-camera clips are more than the Pi 4 can decode in real time; they play in smooth slow motion, and now you can see how slow.

## 0.3.42

- **Fixed: updating to 0.3.41 always failed and rolled back.** 0.3.41 added a password gate to the control interface, but the update process's own internal health check calls the status endpoint without logging in — so every single update to 0.3.41 failed its own check and was undone automatically. If you're reading this from a Software update panel that still says 0.3.40 (or earlier), this is why, and this release fixes it. Sorry — this should have been caught before 0.3.41 shipped.
- "Fallback image" renamed to "Idle Screen" throughout the interface and help pages — same feature, clearer name.
- A keyboard plugged into the Pi can now reach a login prompt (Ctrl+Alt+F2), independent of whatever ungoggled itself is showing on HDMI.
- The "last 30 minutes" history now also records CPU load, RAM use, SD card read/write and Wi-Fi/LAN throughput — not shown anywhere yet, just being recorded so the UI work can build on real data.
- The Pi's own access point moves from channel 36 to channel 100 in the next flash image, to stop overlapping either of the O4 Air Unit Pro's two video bands or 2.4GHz (where RC control often lives) — **not yet verified on real hardware that DFS works correctly in AP mode on this chip, see docs/WORKLOG.md before trusting this on a real flight.**
- Fixed: saving one setting (e.g. toggling Live preview) could silently revert a different setting changed moments earlier elsewhere on the page (e.g. Auto-record), because Recording, Spectator stream and the rest of the page each kept their own separate copy of settings and saved the whole thing. Now there's one shared copy.
- Fixed: confirmation dialogs (reboot, shut down) opened pinned to the top-left corner instead of centered.
- Fixed: the page could scroll sideways on a phone once a panel had enough content in it.
- New: the control-interface login now locks out an IP address for 5 minutes after 5 wrong passwords in a row — a prerequisite for the upcoming terminal feature, where a guessed password would mean a root shell, not just changed settings.

## 0.3.41

- New: if an update's automatic health check fails and rolls the update back, there's now a "Retry without the health check" option right there in the Software update panel — a safety valve for a health check that's wrong rather than the update actually being broken (this has happened before, see 0.3.35). Only offered for that specific failure, never for a corrupt download or another real problem.
- Fixed: the spectator stream page never showed any video, on any browser or device — the player was loading its video data through a URL that only resolves correctly on the page itself, not inside the background worker it actually ran in.
- Fixed: the spectator stream (High quality) could fail to decode on stricter devices because the goggles declare an H.264 level far higher than 1080p30 actually needs; it's now corrected before sending.
- The spectator stream page now also works on iPhone/iPad Safari (needed a newer build of the player library).
- New: the control interface (settings, recordings, Wi-Fi, everything except the spectator stream page) now needs a password — anyone on the Wi-Fi could previously reach and change anything, including through a shared spectator-stream link. The first visit asks you to set one; the spectator stream page itself never asks for it.
- Trimmed several panels' always-shown explanatory text that only duplicated the page's own "?" help link — less scrolling, especially on a phone. Nothing it explained changed; the full explanation is still one tap away in Help. Added the two entries that help page was missing (the skip-health-check retry option, and the new control password).

## 0.3.40

- Fixed: USB ActionCam HEVC (H.265) video — clips from cameras like the DJI Osmo Nano reliably failed to play at all (silently fell back to no picture) because the hardware decoder couldn't get enough memory for the stream's full resolution. The Pi's video memory pool is now sized to cover this.
- Fixed: USB ActionCam video playback was choppy even when it did play — every frame was being resized by the CPU instead of the display hardware. Now plays back smoothly in real time.
- USB ActionCam thumbnail generation is roughly 3x faster, and no longer competes with video playback for the Pi's video memory — previously, a thumbnail still being generated could make a video fail to start.
- Fixed: switching to a different clip while one was already playing left the old clip's progress bar position on screen instead of resetting for the new one.
- Fixed: unplugging a USB drive while browsing its videos didn't clear the list until manually rescanning.
- Fixed: the web interface could keep running an old cached copy of itself after installing an update, because the browser was never told a newer one was available.

## 0.3.39

- New: the Wi-Fi panel can now join an existing Wi-Fi network instead of just broadcasting its own hotspot — scan for nearby networks (or type a hidden one's name), enter its password, and join. The current network and IP show on the HDMI screen while connected, since the Pi's own hotspot goes down for as long as it's joined elsewhere. Falls back to its own hotspot on its own if the join doesn't succeed within 30 seconds — no reboot needed. A new "Always broadcast the access point after a reboot" switch controls whether a reboot resumes the joined network instead.
- The Pi's own Wi-Fi hotspot now uses 5 GHz (channel 36) instead of 2.4 GHz, for a faster, less congested spectator stream.
- Fixed: a status message meant for the HDMI screen (the "SD card full" warning, and now the new Wi-Fi status above) could stay hidden behind the looping waiting video, because the loop never stopped once a message wanted the screen instead.
- Fixed: the "record to USB" setting was silently reset to off on every update — a migration case for it was missing.

## 0.3.38

- USB ActionCam video list now appears almost instantly, even on a drive full of clips. Previously it generated every thumbnail (which can take up to ~20-30s per large 4K file) before showing the list at all; thumbnails now load in one at a time in the background after the list itself is already visible.
- The video list now shows when each clip was recorded, and sorts newest first — makes it much easier to tell whose footage is whose after a group flying session.
- Diagnostic-only: USB ActionCam playback now logs which video decoder/output path mpv actually used, to help track down choppy playback on high-resolution (e.g. 4K HEVC) clips — no behavior change yet, this is groundwork for actually fixing it once we can see what's happening on real hardware.

## 0.3.37

- Fixed: with HDMI output on "Automatic", moving the cable from one micro-HDMI port to the other left the screen black instead of switching to it. The port-watcher only ever checked whether its current port got a better signal, never whether it lost its signal entirely — so it never noticed the display had moved. Only matters in "Automatic" mode; a manually selected port still reports its own connection state as before.

## 0.3.36

- No functional change — a small test release to confirm the update mechanism itself works end to end again after the 0.3.35 health-check fix.

## 0.3.35

- Found and fixed the real reason every update since 0.3.30 failed its health check: the check asks the new release for its status over plain HTTP, but plain HTTP has redirected to HTTPS since 0.3.30 — and that redirect comes back empty, which doesn't parse as a status report. The check now follows that redirect instead of treating the empty response as a (failing) answer.

## 0.3.34

- Fixed the update health check's diagnostic info from 0.3.33 never actually showing up anywhere: it was only printed to a log that doesn't reliably survive a failed update's restart/rollback. The specific reason (unreachable, wrong version/build, or just not up long enough yet) is now saved directly into the update status instead, so it shows up wherever the "Change failed" message already does.

## 0.3.33

- The update health check now logs what it's actually seeing on each attempt (unreachable, wrong version/build, or just not up long enough yet), instead of only ever saying "did not pass its health check" with nothing else in the logs to explain why.

## 0.3.32

- HDMI output now works on either micro-HDMI port, not just the one closest to USB-C power — and when two displays are plugged in at once, a new "Output port" setting lets you pick which one shows the picture.
- USB drives now show up in the web interface as soon as they're detected (device name), even before scanning for videos, and a progress indicator shows while a scan for videos is running instead of looking stuck.
- New setting: "Record to USB drive instead of SD card" — recordings go to a plugged-in USB mass-storage drive when one is present, falling back to the SD card automatically when it's unplugged.
- New "Download diagnostics" button (System panel) — bundles recent logs, update history and hardware info into one file you can download, even from a phone, to attach when reporting a problem.

## 0.3.31

- Clearer HDMI error when a display is plugged into the wrong micro-HDMI port: "A display is connected, but to the wrong micro-HDMI port. Use the port closest to the USB-C power input." instead of a silent blank screen. Shown both as a banner on the HDMI panel and in the Goggles/HDMI status card's tooltip. Found after two real Pi 4s both turned out to have the cable in the second (non-default) port — the app only ever looked for the one closest to USB-C power.

## 0.3.30

- Plain HTTP now redirects to HTTPS instead of serving the app on both: whichever URL gets typed or bookmarked first always lands on the one secure origin, so a PWA install prompt (and anything else that cares about a secure context) isn't missed just because someone opened the HTTP link.
- Added a way to actually get Chrome's real "Install app" prompt instead of just a home-screen shortcut: download the self-signed certificate from `/api/tls-cert.crt` and trust it once per phone as a CA (Android: Settings → Security → Encryption & credentials → Install a certificate). Documented in the in-app wiki under "Installing as an app" — entirely optional, the shortcut already works fine for everyday use.

## 0.3.29

- The web interface is now a real installable PWA on Android: added `manifest.json` (name, theme color, fullscreen display) and 192/512px icons, wired into the page head. Chrome previously only offered "Create shortcut" instead of "Install app" because no manifest existed.

## 0.3.28 (repackaged)

- Fix the update file being rejected by an installer older than 0.3.7 with a confusing "Unexpected update file: packages/..." error: `scripts/package-update.py` only bundles mpv's offline-install `.deb` packages when `build/mpv-debs` actually has content (a one-time migration aid per `scripts/bundle-mpv.sh`'s own comment, not meant to ship forever), and now sets `minimum_updater` to `0.3.7` only when those files are actually present, so an installer too old to understand them gets the correct "install an intermediate version first" message instead of a cryptic rejection. Found by testing a real manual upload from a device running 0.3.2.

## 0.3.28

- Three selectable waiting-screen videos for the HDMI fallback (2D logo loop, 3D loop, FPV comic), demuxed to Annex-B H.264 with the same pipeline as a manual upload. The 2D logo loop is the default on a fresh install, replacing the previous placeholder loop. All three are treated as permanent built-in choices (refreshed on every start, not just first boot, so an in-place update brings them to an already-provisioned Pi too), leaving one library slot free for a custom upload.
- Favicon refined to match the finished brand kit (bordered tile, panel background color).

## 0.3.27

- Header bar (logo, connection status, version) is centered, and fades to much more transparent while scrolling so more of the background shows through.
- "Last 30 minutes" and HDMI are the same width now, matching the Wi-Fi/Spectator stream and Recording/USB row pairs below — all three side-by-side rows line up visually.
- Timeline hover tooltip shows a proper time ("20m 34s ago") instead of raw seconds.
- Fallback image: the preview box and the image/video picker tiles are noticeably wider and line up with the Upload/Delete buttons below instead of looking cramped.

## 0.3.26

- Every button throughout the web interface now has a matching icon (Apply, Upload, Download, Delete, Test buzzer, Play/Pause/Stop, Rescan, Check for updates, Install, Switch version, Cancel/Confirm, and more).
- All icons in the web interface — panel headings and buttons alike — render in the ungoggled accent (teal) color; icons inside filled teal (primary) buttons use the dark ink color instead so they stay visible.

## 0.3.25

- Every panel heading is centered now, not left-aligned.
- Fallback image: the preview box ("Video loop selected" etc.) is centered above its buttons instead of sticking to the left edge.
- Action buttons are noticeably wider; Start/Stop receiver and Reconnect goggles got their own icons (play/stop/refresh).

## 0.3.24

- Fix the recurring side-by-side row misalignment for good: Spectator stream and Wi-Fi access point, and now also Recording and USB - ActionCam Video Player (newly paired, same topic), sit at exactly equal height and position — each row's own leftover `margin-top` (from before they were paired) was fighting the row wrapper's margin every time.
- Per-toggle explanations ("— buffers in RAM while...") are real bullet points now, not dash-prefixed text.
- Help text throughout the web interface is justified and set in a bordered box; panel headings have a stronger accent-tinted underline; action buttons are centered.
- Fallback image panel: centered throughout.

## 0.3.23

- Software update: "Check for updates" now checks the owner's own Nextcloud share (not GitHub — unresolved with the upstream project, see project notes) for a newer version, shows its size and release notes, and downloads it over the viewing phone's own connection rather than the Pi's — the Pi itself never needs internet access. A splash after a successful download offers installing right away or leaving it staged to install later. Verified end to end: the version/size check, and a real multipart upload of a full-size package to the update endpoint, both confirmed working; the download step itself needs confirming on a real phone next (a sandboxed test browser couldn't complete a large upload to a LAN address, unrelated to the app).
- The in-app wiki's Updates page lists what's shipped so far in plain language, and the GitHub release check (unused for now) no longer points at the upstream project.

## 0.3.22

- System moved to the very bottom, below software updates; Spectator stream now sits beside Wi-Fi access point instead.
- System's three buttons (Sync Time, Reboot Pi, Shut down Pi) are now equal width and spread across the box, each with its own icon; "Sync time from this browser" shortened to "Sync Time".
- Spectator stream: the enable toggle and quality dropdown are now two independent toggles, "High quality" and "Low quality" — switching one on turns the other off, each with its own one-line explanation.
- Every panel's icon is now in the ungoggled accent color instead of grey.

## 0.3.21

- A second, smaller background glow left of center, so something is still visible on a phone's fullscreen crop (which cut off most of the original top-right one).
- Panels are more translucent again.
- Wi-Fi access point + System, and Software update + Installed versions, now sit side by side instead of each taking the full width — less scrolling, and the page doesn't look as left-heavy with everything stacked.

## 0.3.20

- Serve the web interface over HTTPS too (port 443, alongside the existing port 80), with a self-signed certificate generated once on first use. A real certificate needs a public domain name, which a private access point at a fixed local IP doesn't have; the one-time "connection isn't private" browser warning is the trade-off. Without this, Chrome and other browsers won't treat the page as an installable fullscreen app — "Add to Home Screen" falls back to a plain bookmark that still shows the address bar. Verified end to end: the certificate is generated and reused correctly, and a real browser completes the TLS handshake and loads the real interface over it. Disable with `--tls-listen ""`.

## 0.3.19

- Fix the HDMI panel and the "Last 30 minutes" chart not sitting at an equal distance from Preview: a leftover margin on the chart (from before it moved beside HDMI) was pushing it down independently of its row. Both now line up exactly.
- Panels are noticeably more translucent, so the background pattern actually shows through.

## 0.3.18

- The HDMI panel now stretches to match the height of the chart beside it, instead of leaving it visibly shorter.
- The header is a proper card matching the width of everything else below it (previously bled to the full window width via a now-removed trick), and a little smaller than the last pass.
- Panels are now translucent with a blur, so the page's background pattern shows through subtly without hurting readability.

## 0.3.17

- Layout: Preview now spans the full width; the HDMI panel moved beside the "Last 30 minutes" chart instead of leaving empty space below it. Software update and installed versions moved to the very bottom, next to the other rarely-used settings.
- The header (logo and connection status) is twice as large, to stand out more.

## 0.3.16

- Reorganized the web interface by how often each part is actually used: "Beeper, LEDs & power button" and "Fallback image" (split out of the HDMI panel) now sit at the very bottom, below the experimental features.
- Merged the header's Goggles/Video/HDMI status pills into the three stat cards above: each now carries its own red/green status icon (the ungoggled mark for goggles, a monitor for HDMI), and video streaming status is shown inside the goggles card, since it's a property of the goggles connection.

## 0.3.15

- New logo: a goggles-shaped mark with radio-wave arcs, replacing the previous crosshair icon in the header and as the browser favicon.
- A subtle, fully transparent radio-wave background behind the web interface, fading in from the top-right corner.
- The HDMI fallback now defaults to a short branded loop video ("ungoggled", waiting for the goggles' signal) instead of a plain dark background on a fresh install; the previous static image stays available to pick instead.

## 0.3.14

- Redesigned the web interface: a new dark color palette and typography, an icon plus a "?" help link on every panel, and shorter, plain-language in-page descriptions. The "?" links open a new in-app help wiki at `/wiki.html`, with a page per feature written for pilots rather than technicians.

## 0.3.13

- Recording: new "Crash buffer (last 30 seconds)" toggle, matching the DJI goggles' own instant-replay — the always-on ~30 s ring buffer now auto-saves itself the moment the feed drops, keeping the 3 most recent clips (a separate, smaller rotation from the 5 kept flights). The manual "save last 30 seconds" button keeps working independently, for a moment without a feed drop.
- Renamed "USB videos" to "USB - ActionCam Video Player" in the web interface.

## 0.3.12

- Fix the spectator stream's "Event" quality not playing in any browser: found by testing the real relay pipeline in a real browser after a prior fix regressed it. `x264enc` has no `profile` property on current GStreamer (it only exists as a caps field), so the earlier attempt to pin it to constrain the H.264 profile made the relay process fail to start at all, silently, rather than merely encode an incompatible profile as before. Fixed by constraining the profile with a capsfilter after the encoder instead of a property; verified end-to-end in a real browser against the exact relay pipeline, now decoding cleanly (Baseline profile, broadly compatible).

## 0.3.11

- Fix USB videos not appearing after an unclean restart: found by testing real restarts against a real mounted action cam over USB passthrough. A device already mounted from a previous run that did not unmount cleanly made the next mount attempt fail (already mounted) and silently left the device untracked, so it never showed up in the list even though it was reachable on disk. Now adopts an existing mount for a device instead of trying to mount over it.

## 0.3.10

- Recording: new "Auto-record every flight" toggle, buffering each live session in RAM (tmpfs) and saving it to the SD card as soon as the feed drops, keeping the 5 most recent flights. Manual start/stop recording stays available independently.
- Recording: saved files now get the same cached thumbnail treatment as USB videos, with download/delete/play-on-HDMI in one list.
- USB videos: list the camera's actual product name (e.g. "DJI DJIAction2"), not the raw Linux block device name (e.g. "sdc"), read from the USB device's own descriptor strings rather than the often-generic SCSI INQUIRY vendor/model.
- Checkboxes across the web interface (preview, beeper/LEDs, spectator stream, auto-record) now render as a green/red toggle switch instead of a native checkbox — one shared CSS rule, since every checkbox already used the same wrapper.
- Fixed USB-video thumbnails for real action-cam footage: found by testing against a DJI Action 2 over USB passthrough (see below) rather than only synthetic clips. A caps filter with only `width=` let `videoscale` leave height unchanged and rewrite the pixel-aspect-ratio to compensate instead of actually resizing, invisible at 16:9 but turning a real 4:3 4096x3072 recording into a 160x3072 thumbnail; fixed by forcing `pixel-aspect-ratio=1/1`. Also raised the generation timeout from 5s to 30s: a real 3.7 GB 4K60 HEVC clip took about 20s for GStreamer to read and index before decoding anything.

## 0.3.9

- Experimental spectator stream: phones/tablets on the Pi's own Wi-Fi can watch the live feed in a browser at `/watch.html`, separate from the HDMI output. MPEG-TS over a long-lived HTTP connection, decoded client-side with mpegts.js — real H.264, much lower latency than HLS. Toggle and quality ("High", relayed unmodified, ~1-2 viewers; "Event", transcoded lower-bitrate for more viewers) configurable in the web interface under **Spectator stream**, with the actual Wi-Fi bandwidth trade-off explained there. Verified end-to-end in a real browser against synthetic test video.

## 0.3.8

- Experimental: record the live goggles feed to the SD card (no re-encoding), started/stopped from the web interface, plus a "save last 30 seconds" shortcut backed by an always-on ring buffer. Stops itself, and won't start, below 2 GB free space; the HDMI output shows a "SD card full" notice once the goggles feed stops, without interrupting a live picture to show it. Recordings list in the web interface for download, deletion, or playback on the HDMI output.

## 0.3.7

- The update file now carries mpv's `.deb` packages and installs them offline after a successful update, so a Pi on an older release picks up USB-drive video playback automatically without needing internet on the Pi or a manual `apt install`. Best-effort: installing the packages never affects the rest of the update, succeeded or failed.

## 0.3.6

- Fix USB video seeking: mpv's IPC command array rejected the combined `absolute+exact` seek flag. Found by actually running the thumbnail GStreamer pipeline and the mpv IPC protocol for the first time, after getting sudo on the build host; both now verified to work as coded (except real DRM/KMS output, still unverified without a Pi and monitor).

## 0.3.5

- USB videos: play/pause and seek from the web interface (video stays on the HDMI output only), switching the playback backend from GStreamer to mpv. Needs `mpv` on the Pi, now included in the SD-card image; an already-flashed Pi needs a re-flash or `apt install mpv`.
- USB videos: thumbnails, cached in the tmpfs runtime directory so they never accumulate on the SD card and are gone after every reboot or power loss.

## 0.3.4

- Experimental: browse video files on a USB drive or action camera plugged into a regular USB-A host port and play one on the HDMI output, listed in the web interface. Not hardware-verified for every camera and codec; resolution and codec support depend on what the Pi's GStreamer install can decode.

## 0.3.3

- Experimental, hardware-unverified USB-host receiver for the original DJI FPV Goggles (V1/V2), based on the community-reverse-engineered `voc-poc` protocol. Opt in with `UNGOGGLED_GOGGLES=v1v2`; requires a USB-A host port, not the gadget USB-C port. The exact stream framing is not fully understood even upstream.

## 0.3.2

- Loop an uploaded MP4 (H.264, up to 1080p and 64 MiB) as the HDMI fallback while no video arrives. Uploads are demuxed without re-encoding and use the hardware decoder.
- Experimental DJI Goggles 2 support. The receiver tries the Goggles 3 and Goggles 2 start sequences, keeps the one that produces video and remembers it per pair of goggles by their USB identification. `UNGOGGLED_GOGGLES` and `UNGOGGLED_ACCESSORY_PID` in `/etc/default/dji-hdmi` override the choice.
- List installed versions in the web interface and switch back to an earlier one through the same safe transaction as an update, with automatic restore if it does not start.
- Record updates, switches and boot recoveries in an update history.
- Keep the SD-card image release, the active and preceding releases and one older update.

## 0.3.1

- Set O3/O4 recording timestamps from the Pi clock after the goggles USB session starts.
- Show the Pi clock in the web interface and copy the browser time (and timezone) when they differ by more than a second.
- Optional setting (off by default) to beep every 5 seconds until the Pi clock has been synced from a browser or NTP since boot.
- Default GPIO pins: piezo 6, shutdown button 19, goggles LED 17, video LED 23, HDMI LED 24.
- Offer every HDMI mode the display advertises, including interlaced modes and modes above 1080p60. Automatic mode still prefers progressive 1080p.

## 0.3.0

- Serve the web interface on standard HTTP port 80.
- Upload and install software updates from the web interface, with upload progress and automatic reconnection.
- One complete update file supports Pi 4 installations running 64-bit Raspberry Pi OS, without installing intermediate application releases.
- Preserve compatible HDMI, preview and fallback settings. Keep uploaded images, Wi-Fi settings and login credentials.
- Restore the previous application and settings if the new version fails its startup check. Recover interrupted installations at boot.
- Check GitHub releases from the browser and show newer stable versions, release notes and download links.
- Fix V4L2 hardware decoder negotiation for Goggles streams advertising H.264 level 5.2, without changing the encoded video.
- Fix fresh-image Wi-Fi being disabled by the stock NetworkManager radio state, and persist the configured radio country at boot.
- Add semantic version management and automated release builds containing an SD-card image and an ARM64 update file.
- Halve the SD-card image: the root filesystem is sized to its contents plus working headroom, and documentation, translations and cached package lists the appliance never reads are left out. The partition still expands to the whole card on first boot.
- Ship only the current application release in the SD-card image, instead of also carrying the release directories of earlier builds.
- Show goggles, video and HDMI state in a header that stays visible while scrolling. Goggles state comes from the USB controller, so a cable that is attached but has not finished the accessory handshake is no longer reported as disconnected.
- Report an attached HDMI display only when it answers with an EDID; the image forces an HDMI mode, which leaves the connector reporting "connected" with nothing plugged in.
- Recover on its own when the goggles keep the port configured but the gadget stops receiving events after an update restart, instead of needing a manual service restart.

## 0.2.0

- Live HDMI output for Goggles 3 with O3 Air Unit and O4 Air Unit Pro.
- Browser preview, HDMI controls, fallback images, Pi temperature and a 30-minute transmission history.
- Wi-Fi configuration and preconfigured Raspberry Pi OS Lite images.
- Rename the project to ungoggled. Default Wi-Fi SSID, Wi-Fi password and root password are `ungoggled`.
