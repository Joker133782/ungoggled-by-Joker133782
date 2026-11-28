# User guide: the web console

[← Back to the README](../README.md)

The web console runs on the Pi itself. Join the Pi's Wi-Fi (`ungoggled` /
`ungoggled` on a fresh image) and open **http://192.168.50.1**. It has four tabs:
**Live** (status, preview, recording, spectator stream), **Videos** (USB player and
saved recordings), **Settings** and **System** (updates, versions, clock, power,
graphs, diagnostics). Every panel has a **?** link to the built-in help page.

The receiver starts automatically at boot and recovers by itself after USB
disconnects or stream changes. The Live tab shows the incoming resolution, the
measured camera fps and bitrate, the HDMI mode and refresh rate, and the rendered
fps; the System tab shows the Pi's temperature.

- [Web interface](#web-interface)
- [Goggles type](#goggles-type)
- [Beeper, LEDs & buttons](#beeper-leds--buttons)
- [USB - ActionCam Video Player (experimental)](#usb---actioncam-video-player-experimental)
- [Recording (experimental)](#recording-experimental)
- [Spectator stream (experimental)](#spectator-stream-experimental)

## Web interface

**Password:** the control interface (settings, recordings, Wi-Fi, everything
except the spectator stream page) needs a password of at least 8 characters. The
first visit asks you to set one. Until then the screen shows two QR codes (join
the Pi's Wi-Fi, open the console) in place of the idle screen, drawn by
`first_start.rs` / `assets::render_first_start`; the Wi-Fi password is on it only
while it is the standard one. After 5 wrong passwords in a row, that address
is locked out for 5 minutes; many wrong passwords from different addresses slow
the login down for everybody. Everyone logs in again after an update or reboot.

**One password for everything (since 0.3.52):** the control password is also the
Pi's SSH/`root` password and the one the web terminal asks for. Until a control
password is set, both are `ungoggled`. Setting or changing the control password
sets the system password as well (through `chpasswd`, never on a command line); a
Pi that already had a control password takes it over the first time you log in
after the update. Changing the root password with `passwd` is possible, but the
next change of the control password overwrites it again.

**Changing it:** Settings, Password (current password, then the new one twice).
The change signs every other device out and is applied to the SSH/`root`
password as well.

**Forgot the password?** The password also opens SSH, so there is no way back in
over the network. Instead put an empty file named `reset-password` on the SD
card's boot partition (the small one with `config.txt`; Windows and macOS open
it) and start the Pi. `prepare-pi.sh` then deletes `auth.json`, sets the
`root` password back to `ungoggled` and removes the file; the next visit to the
web interface asks for a new control password as on first start. A damaged
`auth.json` makes the login refuse everybody with a message pointing to this
reset (the service itself keeps running).

**Reset by button** (since 0.3.54): an extra button (Settings → Beeper, LEDs &
buttons) with the action **Reset the passwords** does the same without taking
the card out, when it is held for 10 seconds (the hold cannot be changed). It
also puts the Pi's Wi-Fi back to the name and password `ungoggled`. Nothing is
set up by default; a long low note and three short high ones tell that it is
done; it is refused while an update installs and written to the log
(`access reset:`). A throwaway instance started with
`UNGOGGLED_KEEP_SYSTEM_PASSWORD` only drops the control password.

**Start/stop** (System tab) controls USB reception. **Reconnect goggles** (Live
tab) restarts the USB session. The display controller stays running so it can
show the idle screen.

**Idle screen** (formerly *fallback image*): what the HDMI output shows while
there is no live picture. Built in are a plain dark screen, three looping videos
(*Logo loop*, *Logo loop 3D*, *FPV comic*) and a “No signal” image. You can upload
PNG, JPEG or WebP images (up to 12 MiB, up to 16 images); they are converted to
PNG, limited to 1920 × 1080 and displayed with preserved aspect ratio. You can
also upload up to three looped videos (MP4 with H.264, up to 1080p and 64 MiB),
demuxed on upload without re-encoding and hardware-decoded like the live feed.
The selection survives reboots.

**HDMI mode:** automatic mode prefers progressive 1080p at up to 60 Hz. You can
choose any other mode the display advertises, including interlaced modes such as
1080i for equipment that requires them. Interlaced modes are listed by field
rate, so 1080i60 carries 30 full frames per second. Video is scaled to the
selected resolution. Applying a mode briefly interrupts output. A 60 Hz HDMI signal may carry a 30 fps camera feed: the UI shows those
rates separately. It does not increase the camera frame rate. With a display on
each micro-HDMI port you can also pick the output port. Since 0.3.51 the Pi
also lists 3840x2160 at 50 and 60 Hz when the display offers it
(`hdmi_enable_4kp60`, which also raises the video chip's clock a little): that
works only on the micro-HDMI port next to the USB-C port and needs a
high-speed (HDMI 2.0) cable, and the automatic mode keeps using 1080p. If the
picture turns black after choosing a 4K mode, pick Automatic again and restart
the Pi if it does not come back.

**Stretch to fill the screen:** two switches under **Settings → HDMI**, “Stretch
the live picture to fill the screen” and “Stretch USB videos to fill the screen”,
pull a 4:3 picture over the whole 16:9 screen instead of showing black bars at the
sides. Both are off by default; the USB one also works while a video is playing.
The Pi's display chip refuses to stretch some live picture sizes; those are shown
as they arrive.

**Preview:** this is a small live JPEG preview (up to 640 × 360, 5 fps) for
framing and monitoring, not a broadcast stream. Preview does not change the HDMI
mode. Disable preview to reduce processing and network traffic.

**Last 30 minutes:** the System tab shows the Pi's last half hour as small graphs:
video (bitrate, camera and TV frame rate), Pi health (temperature, CPU, RAM),
network (Wi-Fi, Ethernet) and SD card. Touch or hover over a graph to read the
same moment off all of them. Shading marks periods without live video. Groups can
be switched off with the chips above the graphs. History is held in RAM, sampled once
per second; it is cleared when the application restarts and does not write
continuously to the SD card.

**Wi-Fi:** enter the SSID and a new password, then apply. Reconnect your computer
using those credentials. HDMI reception continues during the network change. The
Pi's own access point uses 5 GHz (channel 36). The same panel can also join an
existing Wi-Fi network instead: scan or type its name, enter its password and
join. The Pi's own access point goes down while it is joined elsewhere, and comes
back by itself if joining does not succeed within 30 seconds.
The web interface is intended for your private local network; do not expose port
80 to the Internet.

**HTTPS:** the same interface is also served on port 443 over HTTPS, with a
self-signed certificate generated once on first use and kept in the data
directory from then on. A real, publicly trusted certificate isn't possible
here — that needs a publicly resolvable domain name, which a private access
point at a fixed local IP doesn't have — so the first visit from a new
browser shows a "connection isn't private" warning; proceed past it once
("Advanced" → "Proceed"). Without this, browsers refuse to treat the page as
installable and "Add to Home Screen" falls back to a plain bookmark with the
address bar still showing; over HTTPS, once the warning is accepted, it
installs as a real fullscreen app. Set `--tls-listen ""` to disable it.

**Clock:** air-unit recording timestamps come from the Pi clock. When the Pi's
clock is off, the browser sets it automatically; **Set it from this phone**
(System tab) does the same by hand.

**System:** reboot or shut down the Pi from the web interface; both ask for
confirmation first. **Download diagnostics** saves a support bundle. **Export settings** / **Import settings** save the settings as a small file (no passwords in it) and read one back, for example after flashing a new image; what does not fit this version stays at its default and is listed.

**The log (since 0.3.52):** the Pi keeps its service log on the SD card for 30
days, also across power cuts, and never more than 100 MB (the oldest part goes
first), so a problem can be looked at after the flight. The support bundle has
it all: the service log, the kernel messages (USB events, under-voltage, SD
card errors), the list of boots, which protocol the goggles were remembered
with, and the USB state. On the Pi itself:

```
journalctl -u dji-hdmi              # everything kept, oldest first
journalctl -u dji-hdmi -b -1        # the boot before this one
journalctl _TRANSPORT=kernel        # kernel messages
```

The lines worth searching for: `Goggles protocol:` (which protocol, and how many
seconds after the start the first picture came), `status phase:` (picture
starts and stops), `usb_state:`, `power/thermal:` (under-voltage or overheating),
`heartbeat:` (a summary every minute while goggles are attached) and `DUML`
(the first message of each kind the goggles send). The time stamps are only
right once the clock has been set (`clock synced: true`); the Pi has no
battery-backed clock.

**Terminal:** an optional root shell in the browser, for troubleshooting with
someone who knows Linux. Off by default; switch it on and open it in the
Terminal panel of the System tab.

## Goggles type

**Settings tab, Goggles panel (since 0.3.52):** *Automatic* tries the
Goggles 3 way first and remembers per pair of goggles which way worked; a fixed
choice (Goggles 3, Goggles 2, FPV Goggles V1/V2) never tries anything else.
Changing it restarts the receiver. A value of `UNGOGGLED_GOGGLES` in
`/etc/default/dji-hdmi` still applies while the choice says Automatic. More in
[GOGGLES.md](GOGGLES.md).

## Beeper, LEDs & buttons

All optional. Goggles, video and HDMI each get a
distinct happy tone when they connect and a distinct sad tone when they disconnect,
plus one chime at startup. A new install has nothing set (**Board: Nothing
connected**). **Board → NuclearHazard V5 hat** fills in the hat's pins and the usual
wiring: piezo **GPIO6**, shutdown button **GPIO19** (the hat's button, shuts the Pi
down when pressed), goggles LED **GPIO17**, video LED **GPIO23** and HDMI LED
**GPIO24**; **My own wiring** shows every pin to set. A Pi updated from an older
release keeps the pins it had. Once applied, **Test buzzer** plays a
short beep to confirm the wiring. The three status LEDs are plain (non-addressable)
LEDs, each wired to its own GPIO with a series resistor; each simply lights up
while its own state (goggles attached, video live, HDMI connected) is true, and
turns off otherwise — no special driver needed. **Beep every 5 seconds until the
clock is synced** (off by default) keeps chirping after boot until a browser has
opened the web interface (or NTP has synced the clock), so you don't record with a
wrong date.

**Extra buttons (since 0.3.52):** up to four more momentary switches, each with
one action: shut the Pi down, reboot it, save the last 30 seconds, start/stop a
recording, restart the receiver, replay the last 30 seconds on the screen, switch
the spectator stream on or off, stop a replay or USB video, show the next idle
screen, or run a script. With a beeper, a done action gives two quick rising
notes and a refused one two low notes; a flight that has reached the card gives
three rising notes. Wire each between its GPIO pin
and a ground (GND) pin and add it under **Settings → Beeper, LEDs & buttons →
Add a button**. Each button has a hold time (tap, 1, 2, 3 or 5 seconds);
shutdown and reboot start with 2 seconds so a knock in a bag does nothing. A
button on **GPIO 3** (physical pin 5, with the GND pin 6 right next to it) also
*starts* a Pi that was shut down, so a single switch there can do both. **Add
power button (GPIO 3)** sets that up in one click. The starting is done by the
Pi's firmware, not by software (nothing runs while the Pi is off): after a proper
shutdown the Pi waits with `WAKE_ON_GPIO=1` (the default of the Pi 4 bootloader;
`POWER_OFF_ON_HALT` must stay `0`) and boots when GPIO 3 is shorted to ground.
It does not start a Pi whose power was simply cut; that boots as soon as power is
back. Check the two bootloader values with `vcgencmd bootloader_config`. Every press, and the
reason when nothing happened (an update being installed, no clip to save yet,
a script that failed), is written to the log.

A script button runs the file with the name you give from
`/var/lib/dji-hdmi/button-scripts/` as `root`, with that folder's parent as the
working directory, for at most 60 seconds. The web interface can only choose a
name; the file itself has to be put there over SSH or the web terminal and be
executable:

```
mkdir -p /var/lib/dji-hdmi/button-scripts
printf '#!/bin/sh\nsystemctl restart NetworkManager\n' > /var/lib/dji-hdmi/button-scripts/wifi-restart.sh
chmod +x /var/lib/dji-hdmi/button-scripts/wifi-restart.sh
```

## Touch screen (DSI)

A touch screen on the Pi's ribbon-cable port (DSI), such as the Waveshare 4.3" (800 x 480) or the official 7" screen, shows the same web console as a phone: tap, drag to scroll (a flick glides on), tabs at the bottom, and a quick sideways swipe goes to the next or previous tab. **Settings › Touch screen** has the switch (on from the start; without a screen it does nothing), the size (Small, Normal, Large, Huge) and a status line. The console on the screen signs itself in; nothing new is reachable over Wi-Fi without the password.

- **Keyboard:** tapping a text field brings up an on-screen keyboard: German QWERTZ with ä ö ü ß or English QWERTY (globe key, remembered), Shift (twice for caps lock), `?123` for digits and every symbol a Wi-Fi password can hold, Delete (hold to repeat), Enter (confirms the form) and a key that puts the keyboard away.
- **Software:** the screen needs Chromium and a small display server (Xorg with its framebuffer and touch drivers) on the Pi. New SD-card images have both. On an updated Pi, join a Wi-Fi with internet (Settings › Wi-Fi) and tap **Install the touch screen software** (about 180 MB download, 420 MB on the card; the display server alone about 8 MB and 20 MB).
- **Not on the screen:** downloads, choosing files and the spectator page (use a phone). Help pages open on the screen with a Close button.
- **The live picture comes first:** the browser and the display server run at low priority and never take the HDMI output; while a live picture runs the browser may use at most one CPU core, and it is paused when memory runs short.
- **Two HDMI monitors:** a monitor without the ungoggled picture stays black. With the output port on Automatic, the picture (and a playing video) moves to the other monitor when its monitor is unplugged; plugging it in again does not take the picture back.
- **Log:** `journalctl -u dji-hdmi | grep "touch panel"` shows what the screen does (found, display server and browser started, restarted, memory, CPU quota while live); `grep "HDMI:"` shows where the picture went and when the other outputs were set black.

## USB - ActionCam Video Player (experimental)

Plug a USB drive or an action camera acting as USB mass storage into one of
the Pi's regular USB-A ports (never the USB-C gadget port the goggles use).
It is mounted read-only automatically, but only as FAT/FAT32, exFAT or NTFS
(what cameras, memory cards and Windows use; since 0.3.52 a drive with another
filesystem such as ext4 is never opened, and one that cannot be mounted is tried
again every 30 seconds); video files found on it (`.mp4`,
`.mov`, `.mkv`, `.avi`, `.m4v`, `.insv`, `.lrv`) are listed in the web
interface under **USB - ActionCam Video Player** (Videos tab), each with a cached thumbnail (a single
extracted frame; the cache lives under the runtime directory, which is
tmpfs, so it is gone again after any reboot or power loss, not left on the
SD card). Playing one takes over the HDMI output from live goggles video and
the idle screen; play/pause and seeking are controlled from the web
interface, but only the picture goes to the monitor, nothing streams back to
the browser. Unlike the idle-screen video, there is no size limit and no
re-encoding. A line under the time bar shows the pictures per second that reach
the screen and the speed compared with real time: very large action-camera clips
are more than the Pi 4 can decode in real time and play in smooth slow motion.

This plays through **mpv**, not GStreamer, so it needs `mpv` installed on
the Pi. It is included in the SD-card image. An update installed from the
web interface also carries mpv's `.deb` files and installs them offline if
missing, so a Pi running an older release picks it up automatically on its
next update, without needing internet access on the Pi itself; that is a
one-time, best-effort step that never affects the rest of the update (see
`scripts/bundle-mpv.sh`). If it still could not install for some reason, the
web interface reports that mpv is missing instead of failing silently.
Playback otherwise uses whatever codec and resolution the file needs and
whatever the Pi's mpv/ffmpeg install can decode for it. HEVC hardware decode
(e.g. DJI Osmo Nano footage) is hardware-verified with this image's 640MiB
CMA pool; without that headroom GStreamer's own worst-case buffer
pre-allocation can starve the decoder before it even starts (see
[FINDINGS.MD](../FINDINGS.MD)).

## Recording (experimental)

Four independent ways to capture the live goggles feed to the SD card
exactly as received (no re-encoding). The switches are under **Settings →
Recording**, the buttons on the **Live** tab, and every saved file is listed
under **Recordings** on the **Videos** tab, with download (MP4), share (phones), deletion, and playback
on the HDMI output, each with a thumbnail:

- **Auto-record every flight**: a toggle. While on, every live session is
  buffered in RAM (under the runtime tmpfs, not the SD card) and saved to
  the SD card in parts of about a minute (each part starts at a keyframe, so
  it plays on its own; `flight-<stamp>.mp4`, `-2`, `-3`, ...) and when the
  feed drops — no start/stop needed. Cutting the power without a shutdown
  loses about the last minute. Keeps the 5 most recent flights (all parts
  of a flight count as one); the oldest is deleted automatically once a new
  one is saved.
- **Crash buffer (last 30 seconds)**: a toggle, like the goggles' own
  instant-replay. The ~30 s ring buffer always runs in the background at low
  memory cost regardless of this setting; turning it on makes a feed drop
  (e.g. a crash) auto-save it, with no button to press. Keeps the 3 most
  recent clips, a separate rotation from the 5 kept flights.
- **Start recording** / **Stop recording**: manual, writes straight to the
  SD card as it records (as a raw stream, so a cut power loses nothing; it
  becomes an MP4 when stopped), independent of the toggles above (all can
  run at once).
- **Save last 30 seconds now**: grabs the current ~30 s ring buffer on
  demand, independent of the crash-buffer toggle, for a moment you did not
  plan to record and the feed never dropped for.

**Record to USB drive instead of SD card** (Settings → Recording) writes
recordings to a plugged-in USB drive; without one they stay on the SD card.

Manual and auto-recording both stop themselves, and auto-recording's save
is skipped, with less than 2 GB of free space left on the SD card; the
HDMI output then shows a "SD card full" notice once the goggles feed
itself stops (it never interrupts a live picture just to show that).

The goggles' own on-screen display (battery, channel, signal bars) is part
of the picture whenever the goggles themselves are configured to add it to
the output, so it is part of a recording the same way; that is a setting
on the goggles/DJI Fly, not something the Pi controls. Not
hardware-verified for the auto-record/RAM-buffer path specifically (the
manual recording and USB-video thumbnail pipeline it shares code with have
been, against real action-cam footage).

## Spectator stream (experimental)

Lets phones and tablets connected to the Pi's own Wi-Fi watch the live feed
in a plain browser, at `/watch.html`, separately from the HDMI output. This
is not the goggles' own low-latency link the pilot flies with — only
something extra for bystanders, with a latency of a second or two. Off by
default; turn it on with the **Spectator stream** switch (Live tab), with a quality choice:
**Original** relays the original goggles stream unmodified (close to the HDMI
picture, but only realistic for one or two viewers at once, since every
viewer costs roughly that much of the Pi's own Wi-Fi bandwidth); **Reduced**
decodes and re-encodes at a lower resolution and bitrate in software, to let
the Pi's own Wi-Fi carry more simultaneous viewers at reduced quality (it can
disturb the picture on the TV, because the Pi has to do the extra work). The
panel shows how many people are watching right now. No
protocol choice changes that trade-off between viewer count and quality:
the Pi's own Wi-Fi radio is the actual limit (roughly 50–100 Mbit/s total,
shared with the web interface itself), not the streaming method.
**Show QR codes for spectators** gives bystanders one code to join the Wi-Fi and
one to open the stream page. The stream page never asks for the control password
and opens over plain `http://` (since 0.3.54), so a phone does not meet the
browser's certificate warning; the console itself stays on HTTPS.

Delivered as MPEG-TS over one long-lived HTTP connection, decoded in the
browser with [mpegts.js](https://github.com/xqq/mpegts.js) (shipped with the
interface and served by the Pi itself, so the page works on the Pi's own Wi-Fi
without internet), not HLS: HLS's segment files add several seconds of latency that
cannot be configured away, which defeats the point for live FPV spectating.
The GStreamer muxing pipeline and `mpegts.js` playback were verified
end-to-end in a real browser against synthetic test video; not against the
live goggles feed on real hardware. **Reduced** additionally needs
`gstreamer1.0-plugins-ugly` (for its software H.264 encoder), which the flash
image contains. A Pi set up from an older image and never reflashed may lack it;
`apt install gstreamer1.0-plugins-ugly` adds it. **Original** needs nothing
beyond what every image already has.
