export type Status = {
  version?: string;
  phase: string;
  enabled: boolean;
  hdmi: string;
  hdmi_connected?: boolean;
  usb_state?: string | null;
  bitrate_mbps: number;
  input_width?: number;
  input_height?: number;
  input_fps?: number;
  input_nominal_fps?: number;
  output_fps?: number;
  /** While a USB video plays (else null): clip seconds per second of real
   * time (1 = real time), new pictures per second on the screen, and the
   * clip's own frame rate. */
  usb_speed?: number | null;
  usb_fps?: number | null;
  usb_clip_fps?: number | null;
  hdmi_width?: number;
  hdmi_height?: number;
  hdmi_hz?: number;
  hdmi_interlaced?: boolean;
  hdmi_modes?: string[];
  temperature_c?: number;
  uptime_seconds: number;
  video_bytes: number;
  discarded_bytes?: number;
  /** Control packets the goggles sent since the receiver started. */
  control_packets?: number;
  decoder_starts?: number;
  message?: string;
  display_error?: string;
  beeper_error?: string | null;
  power_button_error?: string | null;
  goggles_led_error?: string | null;
  video_led_error?: string | null;
  hdmi_led_error?: string | null;
  buttons_error?: string | null;
  time_unix_ms?: number;
  time?: string;
  timezone?: string;
  time_synced?: boolean;
  fallback_video?: boolean;
  goggles_mode?: string;
  /** Spectators connected to the stream right now. */
  stream_viewers?: number;
  /** The plain-HTTP port the spectator page is served on (80 as shipped). */
  http_port?: number;
  /** The Pi's own power/heat flags (vcgencmd get_throttled), as words. */
  power?: { now: string[]; since_boot: string[] };
  goggles_protocol?: "goggles3" | "goggles2";
  goggles_protocol_state?: "probing" | "video" | "forced" | "remembered";
  disk_warning?: boolean;
  /** An update changed boot settings that only take effect after a reboot. */
  reboot_required?: boolean;
};
/** The counted summary of the last 30 days of the service log (`/api/diagnosis/summary`). */
export type DiagnosisSummary = {
  available: boolean;
  lines?: number;
  boots?: number | null;
  service_starts: number;
  picture_started: number;
  picture_lost: number;
  first_video: {
    count: number;
    median_s: number | null;
    min_s: number | null;
    max_s: number | null;
  };
  usb_attached: number;
  usb_detached: number;
  hdmi_unplugged: number;
  power_now_events: number;
  power_problem_boots_seen: number;
  max_temp_c: number | null;
};
/** One row of `/api/health`: a fact about the Pi with a traffic-light level. */
export type HealthRow = {
  id: string;
  label: string;
  level: "ok" | "warn" | "bad" | "info";
  text: string;
};
export type HealthReport = { rows: HealthRow[]; worst: HealthRow["level"] };
export type HdmiConnector = {
  id: number;
  name: string;
  connected: boolean;
};
export type ButtonAction =
  | "shutdown"
  | "reboot"
  | "save_clip"
  | "toggle_recording"
  | "restart_receiver"
  | "replay_clip"
  | "toggle_stream"
  | "stop_playback"
  | "next_idle_screen"
  | "script"
  | "reset_access";
export type GpioButton = {
  pin: number;
  action: ButtonAction;
  hold_ms: number;
  script: string | null;
};
export type GogglesMode = "auto" | "goggles3" | "goggles2" | "v1v2";
export type Settings = {
  goggles: GogglesMode;
  hdmi_mode: string;
  hdmi_connector: number | null;
  fallback_image: string | null;
  preview_enabled: boolean;
  beeper_pin: number | null;
  power_button_pin: number | null;
  goggles_led_pin: number | null;
  video_led_pin: number | null;
  hdmi_led_pin: number | null;
  beep_until_time_synced: boolean;
  buttons: GpioButton[];
  stream_enabled: boolean;
  stream_quality: string;
  auto_record: boolean;
  crash_buffer: boolean;
  record_to_usb: boolean;
  wifi_always_ap: boolean;
  terminal_enabled: boolean;
  stretch_live: boolean;
  stretch_usb: boolean;
  /** Show the web interface on a DSI touch panel (`GET /api/panel`). */
  panel_enabled: boolean;
  /** How big the interface is on the panel, percent: 100, 125, 150 or 175. */
  panel_scale: number;
};
/** What the touch panel on the DSI port does (`GET /api/panel`, `src/panel/`). */
export type PanelState =
  | "off"
  | "no_panel"
  | "no_framebuffer"
  | "no_browser"
  | "low_memory"
  | "restarting"
  | "starting"
  | "running";
export type PanelStatus = {
  enabled: boolean;
  state: PanelState;
  /** What the panel still needs ("browser", "display server"). */
  missing: string[];
  panel: { name: string; width: number; height: number } | null;
  framebuffer: {
    width: number;
    height: number;
    bytes_per_pixel: number;
  } | null;
  touch: { name: string; device: string } | null;
  browser: {
    installed: boolean;
    version: string | null;
    memory_mb: number | null;
    running_seconds: number | null;
  };
  /** Xorg with the framebuffer and touch drivers (`src/panel/xorg.rs`). */
  display_server: { installed: boolean };
  mem_available_mb: number | null;
  error: string | null;
  /** The software install (`POST /api/panel/install-browser`); null if none ran. */
  install: { running: boolean; ok: boolean | null; message: string } | null;
};
/** One entry of the idle-screen library (`GET /api/images`). */
export type ImageEntry = {
  id: string;
  url: string;
  /** A small JPEG: a scaled-down image, or a video's poster frame. */
  thumbnail: string;
  kind: "image" | "video";
  name: string;
  /** Shipped with ungoggled: always there, can't be deleted. */
  builtin: boolean;
  size: number;
  modified: number;
  width: number | null;
  height: number | null;
  fps: number | null;
};
export type ImageLimits = {
  videos: { used: number; max: number };
  images: { used: number; max: number };
};
export type ImageLibrary = { images: ImageEntry[]; limits: ImageLimits };
export type Sample = {
  t: number;
  bitrate_mbps: number | null;
  input_fps: number | null;
  output_fps: number | null;
  temperature_c: number | null;
  phase: string;
  hdmi: string;
  cpu_percent: number;
  ram_used_mib: number;
  ram_total_mib: number;
  disk_read_kib_s: number;
  disk_write_kib_s: number;
  wifi_rx_mbps: number;
  wifi_tx_mbps: number;
  lan_rx_mbps: number;
  lan_tx_mbps: number;
};
export type History = {
  /** Identifies one run of the service; `t` restarts with every run. */
  instance: number;
  now: number;
  samples: Sample[];
};
export type RecordingStatus = {
  recording: boolean;
  name?: string;
  bytes?: number;
  seconds?: number;
  /** Where recordings go, how much room is left, and the rules that make room. */
  storage?: {
    target: "sd" | "usb";
    free_bytes: number | null;
    min_free_bytes: number;
    recordings_bytes: number;
    keep_flights: number;
    keep_crash_clips: number;
  } | null;
};
export type Recording = {
  name: string;
  size: number;
  modified: number | null;
  thumbnail: boolean;
};
export type UsbVideo = {
  id: string;
  name: string;
  device: string;
  size: number;
  /** Unix seconds; absent if the file's modification time couldn't be read. */
  mtime?: number;
  thumbnail: boolean;
};
export type UsbVideoStatus = {
  playing: boolean;
  name?: string;
  paused?: boolean | null;
  position?: number | null;
  duration?: number | null;
  /** False for a raw recording: mpv cannot skip through it. */
  seekable?: boolean;
  drives: string[];
  scan: { done: number; total: number } | null;
};
export type Wifi = {
  available: boolean;
  ssid?: string;
  applying?: boolean;
  error?: string;
};
export type WifiNetwork = { ssid: string; signal: number; secured: boolean };
/** `GET /api/wifi/share`: what a spectator's phone needs to join. */
export type WifiShare =
  | {
      mode: "ap";
      ssid: string | null;
      security: "WPA" | "nopass";
      password: string | null;
    }
  /** Joined another network; the Pi's own access point is down. */
  | { mode: "client"; ssid: string | null }
  | { mode: "none" };
export type TerminalStatus = {
  enabled: boolean;
  /** Someone (maybe this browser) has a terminal open right now. */
  active: boolean;
  idle_seconds: number;
  max_seconds: number;
};
export type WifiClient = {
  active: boolean;
  ssid?: string | null;
  ip?: string | null;
  applying?: boolean;
  error?: string | null;
};
