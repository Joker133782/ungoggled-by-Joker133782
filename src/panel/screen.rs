//! The touch panel as the service sees it: the DSI connector (sysfs), the
//! console framebuffer it scans out (`/dev/fb0`, the kernel's DRM fbdev
//! emulation) and the kernel console that normally draws there.
//!
//! The panel's display server (`xorg.rs`) draws into the framebuffer's
//! top-left window, the part the panel's CRTC shows; our own picture (the
//! splash) goes there too while it is not running. That needs no DRM master,
//! so it never competes with the HDMI output (display.rs, kmssink, mpv).
//! Measured on a Pi 4 (6.18 kernel): the panel keeps showing the framebuffer
//! while kmssink or mpv own the HDMI output, and after they quit.
use anyhow::{Context, Result};
use std::{
    fs::{self, File, OpenOptions},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
};

/// A connected DSI panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dsi {
    /// The sysfs name, e.g. `card1-DSI-1`.
    pub name: String,
    pub width: u32,
    pub height: u32,
}

/// `800x480` (a sysfs `modes` line; an interlaced `...i` counts too).
pub fn parse_mode(line: &str) -> Option<(u32, u32)> {
    let (w, h) = line.trim().split_once('x')?;
    let h = h.trim_end_matches(|c: char| !c.is_ascii_digit());
    let (w, h) = (w.parse().ok()?, h.parse().ok()?);
    (w > 0 && h > 0 && w <= 8192 && h <= 8192).then_some((w, h))
}

/// The first connected DSI connector under `drm_class` (`/sys/class/drm`),
/// at its preferred (first listed) mode.
pub fn find_dsi(drm_class: &Path) -> Option<Dsi> {
    let mut names: Vec<String> = fs::read_dir(drm_class)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("card") && n.contains("-DSI-"))
        .collect();
    names.sort();
    names.into_iter().find_map(|name| {
        let dir = drm_class.join(&name);
        let status = fs::read_to_string(dir.join("status")).ok()?;
        if status.trim() != "connected" {
            return None;
        }
        let modes = fs::read_to_string(dir.join("modes")).ok()?;
        let (width, height) = parse_mode(modes.lines().next()?)?;
        Some(Dsi {
            name,
            width,
            height,
        })
    })
}

/// How a pixel of the framebuffer is laid out (little endian in memory).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Rgb565,
    Xrgb8888,
    Xbgr8888,
}

impl PixelFormat {
    pub fn bytes(self) -> usize {
        match self {
            Self::Rgb565 => 2,
            Self::Xrgb8888 | Self::Xbgr8888 => 4,
        }
    }
}

/// The console framebuffer's layout, from sysfs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// The whole (virtual) framebuffer.
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: PixelFormat,
    /// Where the visible part starts (panning; 0,0 on the Pi).
    pub x_offset: u32,
    pub y_offset: u32,
}

fn pair(text: &str) -> Option<(u32, u32)> {
    let (a, b) = text.trim().split_once(',')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// `Geometry` from the text of the sysfs files `virtual_size`,
/// `bits_per_pixel`, `stride` and `pan`, and the red channel's bit offset for
/// 32-bit pixels (from the `FBIOGET_VSCREENINFO` ioctl; 16 when unknown).
pub fn parse_geometry(
    virtual_size: &str,
    bits_per_pixel: &str,
    stride: &str,
    pan: Option<&str>,
    red_offset: Option<u32>,
) -> Option<Geometry> {
    let (width, height) = pair(virtual_size)?;
    let format = match bits_per_pixel.trim().parse::<u32>().ok()? {
        16 => PixelFormat::Rgb565,
        32 if red_offset == Some(0) => PixelFormat::Xbgr8888,
        32 => PixelFormat::Xrgb8888,
        _ => return None,
    };
    let stride: u32 = stride.trim().parse().ok()?;
    if width == 0 || height == 0 || (stride as usize) < width as usize * format.bytes() {
        return None;
    }
    let (x_offset, y_offset) = pan.and_then(pair).unwrap_or((0, 0));
    Some(Geometry {
        width,
        height,
        stride,
        format,
        x_offset,
        y_offset,
    })
}

/// The red channel's offset from a `struct fb_var_screeninfo` (160 bytes:
/// eight u32, then red {offset, length, msb_right}).
pub fn red_offset(var_screeninfo: &[u8]) -> Option<u32> {
    let bytes = var_screeninfo.get(32..36)?;
    Some(u32::from_ne_bytes(bytes.try_into().ok()?))
}

const FBIOGET_VSCREENINFO: libc::c_ulong = 0x4600;

/// A DRM fbdev framebuffer (`vc4drmfb` and the like) under `graphics_class`
/// (`/sys/class/graphics`) and its device file; `None` without one.
pub fn find_framebuffer(graphics_class: &Path, dev: &Path) -> Option<(PathBuf, Geometry)> {
    let mut names: Vec<String> = fs::read_dir(graphics_class)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("fb"))
        .collect();
    names.sort();
    names.into_iter().find_map(|name| {
        let dir = graphics_class.join(&name);
        let driver = fs::read_to_string(dir.join("name")).ok()?;
        if !driver.contains("drm") {
            return None;
        }
        let read = |f: &str| fs::read_to_string(dir.join(f)).ok();
        let device = dev.join(&name);
        let red = File::open(&device).ok().and_then(|f| {
            let mut info = [0u8; 160];
            use std::os::fd::AsRawFd;
            // SAFETY: the kernel writes at most sizeof(fb_var_screeninfo) = 160 bytes.
            let ok =
                unsafe { libc::ioctl(f.as_raw_fd(), FBIOGET_VSCREENINFO as _, info.as_mut_ptr()) };
            (ok == 0).then(|| red_offset(&info)).flatten()
        });
        let geometry = parse_geometry(
            &read("virtual_size")?,
            &read("bits_per_pixel")?,
            &read("stride")?,
            read("pan").as_deref(),
            red,
        )?;
        Some((device, geometry))
    })
}

/// One RGB row (3 bytes a pixel) in `format`, appended to `out`.
pub fn convert_row(rgb: &[u8], format: PixelFormat, out: &mut Vec<u8>) {
    let start = out.len();
    out.resize(start + rgb.len() / 3 * format.bytes(), 0);
    convert_into(rgb, format, &mut out[start..]);
}

/// `rgb` (3 bytes a pixel) in `format` into `out` (exactly as long): plain
/// loops over fixed-size chunks the compiler turns into vector code; one
/// window takes about a millisecond on a Pi 4.
pub fn convert_into(rgb: &[u8], format: PixelFormat, out: &mut [u8]) {
    let src = rgb.as_chunks::<3>().0;
    match format {
        PixelFormat::Rgb565 => {
            for (p, o) in src.iter().zip(out.as_chunks_mut::<2>().0) {
                let v = (u16::from(p[0] >> 3) << 11)
                    | (u16::from(p[1] >> 2) << 5)
                    | u16::from(p[2] >> 3);
                *o = v.to_le_bytes();
            }
        }
        PixelFormat::Xrgb8888 => {
            for (p, o) in src.iter().zip(out.as_chunks_mut::<4>().0) {
                *o = [p[2], p[1], p[0], 0xff];
            }
        }
        PixelFormat::Xbgr8888 => {
            for (p, o) in src.iter().zip(out.as_chunks_mut::<4>().0) {
                *o = [p[0], p[1], p[2], 0xff];
            }
        }
    }
}

/// The panel's window of the framebuffer.
pub struct Window {
    file: File,
    geometry: Geometry,
    pub width: u32,
    pub height: u32,
}

impl Window {
    /// The top-left `width` x `height` of the framebuffer at `device`
    /// (cut to the framebuffer if it is smaller).
    pub fn open(device: &Path, geometry: Geometry, width: u32, height: u32) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(device)
            .with_context(|| format!("open {}", device.display()))?;
        Ok(Self {
            file,
            width: width.min(geometry.width.saturating_sub(geometry.x_offset)),
            height: height.min(geometry.height.saturating_sub(geometry.y_offset)),
            geometry,
        })
    }

    /// Shows an RGB picture `w` x `h` (3 bytes a pixel), centred on black if
    /// it does not fill the window, cut if it is bigger.
    pub fn draw_rgb(&mut self, rgb: &[u8], w: u32, h: u32) -> Result<()> {
        let (ww, wh) = (self.width as usize, self.height as usize);
        let (w, h) = (w as usize, h as usize);
        anyhow::ensure!(rgb.len() >= w * h * 3, "picture too short");
        let format = self.geometry.format;
        let bpp = format.bytes();
        let mut rows = Vec::with_capacity(ww * wh * bpp);
        let (dx, dy) = (ww.saturating_sub(w) / 2, wh.saturating_sub(h) / 2);
        let (sx, sy) = (w.saturating_sub(ww) / 2, h.saturating_sub(wh) / 2);
        // Columns of the window the picture covers, and where they start in it.
        let count = (w - sx).min(ww - dx);
        for y in 0..wh {
            let src_y = (y + sy).checked_sub(dy).filter(|&v| v < h);
            let Some(src_y) = src_y else {
                rows.resize(rows.len() + ww * bpp, 0);
                continue;
            };
            rows.resize(rows.len() + dx * bpp, 0);
            let start = (src_y * w + sx) * 3;
            convert_row(&rgb[start..start + count * 3], format, &mut rows);
            rows.resize(rows.len() + (ww - dx - count) * bpp, 0);
        }
        self.write_rows(&rows)
    }

    /// `rows`: the whole window, converted, row after row.
    fn write_rows(&self, rows: &[u8]) -> Result<()> {
        let g = self.geometry;
        let row_bytes = self.width as usize * g.format.bytes();
        for (y, row) in rows.chunks_exact(row_bytes).enumerate() {
            let offset = (u64::from(g.y_offset) + y as u64) * u64::from(g.stride)
                + u64::from(g.x_offset) * g.format.bytes() as u64;
            self.file
                .write_all_at(row, offset)
                .context("write the framebuffer")?;
        }
        Ok(())
    }

    /// Black over the window.
    pub fn clear(&mut self) -> Result<()> {
        let rows =
            vec![0u8; self.width as usize * self.height as usize * self.geometry.format.bytes()];
        self.write_rows(&rows)
    }

    /// Black over the whole framebuffer: what an HDMI screen shows of it while
    /// nothing of ours is on that screen (between two pictures) is then black
    /// rather than the console text from before.
    pub fn clear_all(&mut self) -> Result<()> {
        let g = self.geometry;
        let row = vec![0u8; g.stride as usize];
        for y in 0..g.height {
            self.file
                .write_all_at(&row, u64::from(y) * u64::from(g.stride))
                .context("write the framebuffer")?;
        }
        Ok(())
    }

    /// The window as RGB again (tests and the frame check in the log).
    #[cfg(test)]
    pub fn read_rgb(&self) -> Vec<u8> {
        let g = self.geometry;
        let bpp = g.format.bytes();
        let mut out = Vec::new();
        let mut row = vec![0u8; self.width as usize * bpp];
        for y in 0..self.height {
            let offset = (u64::from(g.y_offset) + u64::from(y)) * u64::from(g.stride)
                + u64::from(g.x_offset) * bpp as u64;
            self.file.read_exact_at(&mut row, offset).unwrap();
            for p in row.chunks_exact(bpp) {
                out.extend_from_slice(&match g.format {
                    PixelFormat::Rgb565 => {
                        let v = u16::from_le_bytes([p[0], p[1]]);
                        [
                            ((v >> 11) << 3) as u8,
                            (((v >> 5) & 63) << 2) as u8,
                            ((v & 31) << 3) as u8,
                        ]
                    }
                    PixelFormat::Xrgb8888 => [p[2], p[1], p[0]],
                    PixelFormat::Xbgr8888 => [p[0], p[1], p[2]],
                });
            }
        }
        out
    }
}

/// The `bind` files of the framebuffer console under `vtconsole_class`
/// (`/sys/class/vtconsole`): `vtcon1` on the Pi, named "frame buffer device".
pub fn console_binds(vtconsole_class: &Path) -> Vec<PathBuf> {
    let mut binds: Vec<PathBuf> = fs::read_dir(vtconsole_class)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| fs::read_to_string(p.join("name")).is_ok_and(|n| n.contains("frame buffer")))
        .map(|p| p.join("bind"))
        .collect();
    binds.sort();
    binds
}

/// Stops (`false`) or restarts (`true`) the kernel console drawing into the
/// framebuffer. Bound again it redraws its whole screen.
pub fn set_console(vtconsole_class: &Path, bound: bool) -> Result<()> {
    for bind in console_binds(vtconsole_class) {
        let now = fs::read_to_string(&bind).unwrap_or_default();
        let wanted = if bound { "1" } else { "0" };
        if now.trim() != wanted {
            fs::write(&bind, wanted).with_context(|| format!("write {}", bind.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ungoggled-panel-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn connector(root: &Path, name: &str, status: &str, modes: &str) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("status"), format!("{status}\n")).unwrap();
        fs::write(dir.join("modes"), modes).unwrap();
    }

    #[test]
    fn modes_are_read_as_width_and_height() {
        assert_eq!(parse_mode("800x480\n"), Some((800, 480)));
        assert_eq!(parse_mode("1024x600"), Some((1024, 600)));
        assert_eq!(parse_mode("1920x1080i"), Some((1920, 1080)));
        assert_eq!(parse_mode(""), None);
        assert_eq!(parse_mode("0x480"), None);
        assert_eq!(parse_mode("800-480"), None);
    }

    #[test]
    fn the_connected_dsi_panel_is_found_at_its_first_mode() {
        let root = scratch("dsi");
        connector(
            &root,
            "card1-HDMI-A-1",
            "connected",
            "3840x2160\n1920x1080\n",
        );
        connector(&root, "card1-DSI-1", "connected", "800x480\n");
        connector(&root, "card1-Writeback-1", "unknown", "");
        fs::create_dir_all(root.join("card1")).unwrap();
        assert_eq!(
            find_dsi(&root),
            Some(Dsi {
                name: "card1-DSI-1".into(),
                width: 800,
                height: 480
            })
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn no_dsi_panel_or_a_disconnected_one_is_nothing() {
        let root = scratch("nodsi");
        assert_eq!(find_dsi(&root), None);
        connector(&root, "card1-HDMI-A-1", "connected", "1920x1080\n");
        assert_eq!(find_dsi(&root), None);
        connector(&root, "card1-DSI-1", "disconnected", "800x480\n");
        assert_eq!(find_dsi(&root), None);
        connector(&root, "card1-DSI-2", "connected", "");
        assert_eq!(find_dsi(&root), None, "connected but no mode yet");
        connector(&root, "card1-DSI-2", "connected", "1024x600\n");
        assert_eq!(
            find_dsi(&root).map(|d| (d.width, d.height)),
            Some((1024, 600))
        );
        assert_eq!(find_dsi(Path::new("/nonexistent/drm")), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn framebuffer_geometry_comes_from_sysfs_text() {
        let g = parse_geometry("1920,1080\n", "16\n", "3840\n", Some("0,0\n"), None).unwrap();
        assert_eq!(
            g,
            Geometry {
                width: 1920,
                height: 1080,
                stride: 3840,
                format: PixelFormat::Rgb565,
                x_offset: 0,
                y_offset: 0
            }
        );
        let g = parse_geometry("800,480", "32", "3200", None, Some(16)).unwrap();
        assert_eq!(g.format, PixelFormat::Xrgb8888);
        let g = parse_geometry("800,480", "32", "3200", Some("0,480"), Some(0)).unwrap();
        assert_eq!(g.format, PixelFormat::Xbgr8888);
        assert_eq!(g.y_offset, 480);
        assert_eq!(parse_geometry("800,480", "24", "2400", None, None), None);
        assert_eq!(
            parse_geometry("800,480", "16", "100", None, None),
            None,
            "stride too short"
        );
        assert_eq!(parse_geometry("800", "16", "1600", None, None), None);
    }

    #[test]
    fn the_red_offset_is_read_from_var_screeninfo() {
        let mut info = [0u8; 160];
        info[32..36].copy_from_slice(&16u32.to_ne_bytes());
        assert_eq!(red_offset(&info), Some(16));
        assert_eq!(red_offset(&info[..20]), None);
    }

    #[test]
    fn pixels_are_converted_to_565_and_32_bit() {
        let rgb = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 8, 4, 8];
        let mut out = Vec::new();
        convert_row(&rgb, PixelFormat::Rgb565, &mut out);
        let words: Vec<u16> = out
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(words, vec![0xf800, 0x07e0, 0x001f, 0xffff, 0x0821]);
        out.clear();
        convert_row(&rgb[..6], PixelFormat::Xrgb8888, &mut out);
        assert_eq!(out, vec![0, 0, 255, 255, 0, 255, 0, 255]);
        out.clear();
        convert_row(&rgb[..6], PixelFormat::Xbgr8888, &mut out);
        assert_eq!(out, vec![255, 0, 0, 255, 0, 255, 0, 255]);
    }

    fn fake_framebuffer(label: &str, g: Geometry) -> PathBuf {
        let dir = scratch(label);
        let dev = dir.join("fb0");
        fs::write(&dev, vec![0xaa; g.stride as usize * g.height as usize]).unwrap();
        dev
    }

    #[test]
    fn a_picture_lands_in_the_top_left_window_and_nowhere_else() {
        let g = Geometry {
            width: 8,
            height: 6,
            stride: 20, // a little padding after each row
            format: PixelFormat::Rgb565,
            x_offset: 0,
            y_offset: 0,
        };
        let dev = fake_framebuffer("window", g);
        let mut window = Window::open(&dev, g, 4, 3).unwrap();
        let picture: Vec<u8> = (0..4 * 3)
            .flat_map(|i| [i * 20, 255 - i * 20, 128])
            .collect();
        window.draw_rgb(&picture, 4, 3).unwrap();
        let back = window.read_rgb();
        for (a, b) in back.iter().zip(&picture) {
            assert!(a.abs_diff(*b) <= 7, "565 keeps the top bits: {a} vs {b}");
        }
        let raw = fs::read(&dev).unwrap();
        // Right of the window in the first row, and the row below, untouched.
        assert!(raw[8..20].iter().all(|&b| b == 0xaa));
        assert!(raw[3 * 20..].iter().all(|&b| b == 0xaa));
        window.clear().unwrap();
        assert!(window.read_rgb().iter().all(|&b| b == 0));
        window.clear_all().unwrap();
        assert!(fs::read(&dev).unwrap().iter().all(|&b| b == 0));
        fs::remove_dir_all(dev.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_smaller_picture_is_centred_and_a_bigger_one_cut() {
        let g = Geometry {
            width: 4,
            height: 4,
            stride: 16,
            format: PixelFormat::Xrgb8888,
            x_offset: 0,
            y_offset: 0,
        };
        let dev = fake_framebuffer("centre", g);
        let mut window = Window::open(&dev, g, 4, 4).unwrap();
        window
            .draw_rgb(&[255, 255, 255, 255, 255, 255], 2, 1)
            .unwrap();
        let back = window.read_rgb();
        let white: Vec<usize> = (0..16).filter(|i| back[i * 3] == 255).collect();
        assert_eq!(white, vec![5, 6], "row 1, columns 1 and 2");
        let big: Vec<u8> = (0..36).flat_map(|i| [i as u8, 0, 0]).collect();
        window.draw_rgb(&big, 6, 6).unwrap();
        let back = window.read_rgb();
        assert_eq!(back[0], 7, "the middle of 6x6: starts at (1,1) = pixel 7");
        // A window bigger than the framebuffer is cut to it.
        let small = Window::open(&dev, g, 800, 480).unwrap();
        assert_eq!((small.width, small.height), (4, 4));
        fs::remove_dir_all(dev.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_framebuffer_console_is_found_and_switched() {
        let root = scratch("vtcon");
        for (n, name) in [(0, "(S) dummy device"), (1, "(M) frame buffer device")] {
            let dir = root.join(format!("vtcon{n}"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("name"), format!("{name}\n")).unwrap();
            fs::write(dir.join("bind"), "1\n").unwrap();
        }
        assert_eq!(console_binds(&root), vec![root.join("vtcon1/bind")]);
        set_console(&root, false).unwrap();
        assert_eq!(fs::read_to_string(root.join("vtcon1/bind")).unwrap(), "0");
        assert_eq!(fs::read_to_string(root.join("vtcon0/bind")).unwrap(), "1\n");
        set_console(&root, true).unwrap();
        assert_eq!(fs::read_to_string(root.join("vtcon1/bind")).unwrap(), "1");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_framebuffer_is_found_by_its_drm_driver_name() {
        let root = scratch("graphics");
        let dev = scratch("dev");
        let fb = root.join("fb0");
        fs::create_dir_all(&fb).unwrap();
        for (f, v) in [
            ("name", "vc4drmfb\n"),
            ("virtual_size", "1920,1080\n"),
            ("bits_per_pixel", "16\n"),
            ("stride", "3840\n"),
            ("pan", "0,0\n"),
        ] {
            fs::write(fb.join(f), v).unwrap();
        }
        let (device, g) = find_framebuffer(&root, &dev).unwrap();
        assert_eq!(device, dev.join("fb0"));
        assert_eq!(
            (g.width, g.height, g.format),
            (1920, 1080, PixelFormat::Rgb565)
        );
        fs::write(fb.join("name"), "some other fb\n").unwrap();
        assert!(find_framebuffer(&root, &dev).is_none());
        fs::remove_dir_all(&root).unwrap();
        fs::remove_dir_all(&dev).unwrap();
    }
}
