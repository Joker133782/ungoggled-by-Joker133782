//! The picture for `tv_qr`: how to join the Pi's Wi-Fi and where the stream is,
//! as QR codes, drawn at 1920x1080 (`tv_qr::REFERENCE`).
//!
//! It wears the console's look (the colours of `web/src/style.css`, the
//! radio-wave rings of `Background.tsx`, the goggles mark of the app icon) so
//! the TV and the phone read as one product. Everything is sized to be read
//! from a few metres: a QR module is at least 5 pixels at 1080p for every
//! network name and password up to the longest WPA allows
//! (`a_long_network_still_gets_big_modules`); only a password so long that it
//! needs three lines in the narrow strip takes the code down to 4.
//!
//! `Beside`: the live picture sits left (`BESIDE_VIDEO`, 16:9), a title above
//! it and a hint below, the two steps stacked in a strip at the right. Until
//! the goggles send a picture, a calm placeholder holds the video's place.
//! `Full`: the two steps side by side, big. Without the Pi's own Wi-Fi (it has
//! joined another network) only the stream's address is shown.
use crate::tv_qr::{Mode, REFERENCE, Rect, Spec};
use ab_glyph::{Font, FontRef, ScaleFont, point};
use image::{Rgba, RgbaImage};
use qrcode::QrCode;
use std::io::Cursor;

/// Where the live picture goes in the 1920x1080 picture of `Mode::Beside`
/// (x, y, width, height). The drawing keeps this area free; the display puts
/// the video on it. The render loop scales it to the real screen.
///
/// 16:9 (1344 = 84 x 16, 756 = 84 x 9), the same 48 pixel margin left, top
/// and bottom of the frame as the rest of the picture, centred vertically,
/// which leaves a 440 pixel strip at the right for the codes: 70 % of the
/// screen's width for the flight, codes still a hand wide on a 50" TV.
pub const BESIDE_VIDEO: Rect = (48, 162, 1344, 756);

/// The margin around everything.
const MARGIN: f32 = 48.0;
/// Between the video and the strip of codes.
const GUTTER: f32 = 40.0;
/// Smallest QR module the picture draws (pixels at 1080p); below it a phone
/// across a room no longer reads the code.
const MIN_MODULE: u32 = 4;

const FONT_BOLD: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf";
const FONT_REGULAR: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";
/// The app icon (`web/public/icons`), the brand mark in the title.
const MARK: &[u8] = include_bytes!("../web/public/icons/icon-512.png");

type Rgb = [u8; 3];
// `web/src/style.css` `:root`.
const BG: Rgb = [12, 15, 20];
const PANEL: Rgb = [17, 21, 29];
const BORDER: Rgb = [31, 39, 51];
const TEXT: Rgb = [230, 235, 242];
const DIM: Rgb = [154, 163, 178];
const FAINT: Rgb = [107, 117, 133];
const ACCENT: Rgb = [79, 209, 197];
const WHITE: Rgb = [255, 255, 255];
/// The dark modules: the console's `--bg`, black enough for every reader.
const INK: Rgb = BG;

const TITLE: &str = "Watch the flight live";
const SUBTITLE: &str = "Scan with your phone's camera";
const FOOTER: &str = "No app needed: the phone's browser is enough";

/// The picture as a PNG for `mode` (`Beside` or `Full`); `None` when it cannot
/// be drawn (no font on the system, nothing to show).
pub fn render(spec: &Spec, mode: Mode) -> Option<Vec<u8>> {
    let bold_bytes = std::fs::read(FONT_BOLD).ok()?;
    // Every image that has the bold face has the regular one (fonts-dejavu-core);
    // should it be missing, the bold one stands in.
    let regular_bytes = std::fs::read(FONT_REGULAR).unwrap_or_else(|_| bold_bytes.clone());
    let fonts = Fonts {
        bold: FontRef::try_from_slice(&bold_bytes).ok()?,
        regular: FontRef::try_from_slice(&regular_bytes).ok()?,
    };
    let steps = steps(spec)?;
    let mut canvas = RgbaImage::from_pixel(REFERENCE.0, REFERENCE.1, rgba(BG));
    background(&mut canvas);
    let drawn = match mode {
        Mode::Off => return None,
        Mode::Beside => beside(&mut canvas, &fonts, &steps),
        Mode::Full => full(&mut canvas, &fonts, &steps),
    };
    if !drawn {
        return None;
    }
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(canvas)
        .write_to(&mut out, image::ImageFormat::Png)
        .ok()?;
    Some(out.into_inner())
}

/// One numbered step: a heading, a code, a big line and a small one.
struct Step {
    number: Option<u8>,
    heading: &'static str,
    /// `None`: a Wi-Fi whose password the Pi does not know; a code without it
    /// would read as an open network.
    code: Option<QrCode>,
    primary: String,
    secondary: Vec<Seg>,
}

/// A piece of a line in one face and colour.
struct Seg {
    text: String,
    bold: bool,
    colour: Rgb,
}

fn seg(text: impl Into<String>, bold: bool, colour: Rgb) -> Seg {
    Seg {
        text: text.into(),
        bold,
        colour,
    }
}

fn code(text: &str) -> Option<QrCode> {
    QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).ok()
}

fn steps(spec: &Spec) -> Option<Vec<Step>> {
    let address = spec
        .watch_url
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .to_owned();
    let watch = code(&spec.watch_url)?;
    let Some(wifi) = &spec.wifi else {
        return Some(vec![Step {
            number: None,
            heading: "Open the live picture",
            code: Some(watch),
            primary: address,
            secondary: vec![seg("Use the same Wi-Fi as this screen", false, DIM)],
        }]);
    };
    let (wifi_code, secondary) = match (&wifi.password, wifi.open) {
        (Some(p), _) => (
            code(&crate::first_start::wifi_qr_text(&wifi.ssid, Some(p))),
            vec![seg("Password: ", false, DIM), seg(p.clone(), true, TEXT)],
        ),
        (None, true) => (
            code(&crate::first_start::wifi_qr_text(&wifi.ssid, None)),
            vec![seg("No password", false, DIM)],
        ),
        (None, false) => (
            None,
            vec![seg("Ask the pilot for the password", false, DIM)],
        ),
    };
    Some(vec![
        Step {
            number: Some(1),
            heading: "Join the Wi-Fi",
            code: wifi_code,
            primary: wifi.ssid.clone(),
            secondary,
        },
        Step {
            number: Some(2),
            heading: "Open the live picture",
            code: Some(watch),
            primary: address,
            secondary: vec![seg("or type it into the browser", false, DIM)],
        },
    ])
}

/// The sizes of one layout's step cards, in pixels.
#[derive(Clone, Copy)]
struct Sizes {
    pad: f32,
    badge: f32,
    heading: f32,
    qr: f32,
    primary: f32,
    secondary: f32,
    radius: f32,
}

/// Beside: the title above the video, the hint below it, the steps in the strip.
fn beside(canvas: &mut RgbaImage, fonts: &Fonts, steps: &[Step]) -> bool {
    let (vx, vy, vw, vh) = BESIDE_VIDEO;
    let (vx, vy, vw, vh) = (vx as f32, vy as f32, vw as f32, vh as f32);
    placeholder(canvas, fonts, (vx, vy, vw, vh));
    // The title, left above the video, the mark beside it.
    let mark = 72.0;
    draw_mark(canvas, MARGIN, MARGIN, mark as u32, 1.0);
    let text_x = MARGIN + mark + 22.0;
    draw_run(
        canvas,
        &fonts.bold,
        42.0,
        TITLE,
        text_x,
        MARGIN + 38.0,
        TEXT,
    );
    draw_run(
        canvas,
        &fonts.regular,
        25.0,
        SUBTITLE,
        text_x,
        MARGIN + 70.0,
        DIM,
    );
    // The hint, left below the video, in the middle of the band.
    let band = vy + vh;
    let footer_size = 25.0;
    dot(
        canvas,
        MARGIN + 6.0,
        band + (1080.0 - band) / 2.0 + footer_size * 0.06,
        6.0,
    );
    draw_run(
        canvas,
        &fonts.regular,
        footer_size,
        FOOTER,
        MARGIN + 22.0,
        band + (1080.0 - band) / 2.0 + footer_size * 0.36,
        DIM,
    );
    // The strip.
    let x = vx + vw + GUTTER;
    let w = 1920.0 - MARGIN - x;
    let (top, bottom) = (MARGIN, 1080.0 - MARGIN);
    if steps.len() == 1 {
        let sizes = Sizes {
            pad: 28.0,
            badge: 0.0,
            heading: 32.0,
            qr: 344.0,
            primary: 34.0,
            secondary: 24.0,
            radius: 24.0,
        };
        let h = card_height(fonts, &steps[0], w, sizes);
        return step_card(
            canvas,
            fonts,
            (x, top + (bottom - top - h) / 2.0, w, h),
            &steps[0],
            sizes,
        );
    }
    let sizes = Sizes {
        pad: 22.0,
        badge: 42.0,
        heading: 30.0,
        qr: 290.0,
        primary: 34.0,
        secondary: 24.0,
        radius: 24.0,
    };
    let gap = 24.0;
    let h = (bottom - top - gap) / 2.0;
    steps.iter().enumerate().all(|(i, step)| {
        step_card(
            canvas,
            fonts,
            (x, top + i as f32 * (h + gap), w, h),
            step,
            sizes,
        )
    })
}

/// Full screen: the title centred at the top, the steps side by side, the hint below.
fn full(canvas: &mut RgbaImage, fonts: &Fonts, steps: &[Step]) -> bool {
    let mark = 80.0;
    let title_size = 60.0;
    let title_w = text_width(&fonts.bold, title_size, TITLE);
    let group = mark + 26.0 + title_w;
    let left = (1920.0 - group) / 2.0;
    draw_mark(canvas, left, MARGIN, mark as u32, 1.0);
    draw_run(
        canvas,
        &fonts.bold,
        title_size,
        TITLE,
        left + mark + 26.0,
        MARGIN + mark / 2.0 + title_size * 0.36,
        TEXT,
    );
    draw_centred(canvas, &fonts.regular, 30.0, SUBTITLE, 960.0, 178.0, DIM);
    let footer_size = 26.0;
    let footer_w = text_width(&fonts.regular, footer_size, FOOTER) + 22.0;
    let footer_y = 1080.0 - MARGIN - 4.0;
    dot(
        canvas,
        960.0 - footer_w / 2.0 + 6.0,
        footer_y - footer_size * 0.3,
        6.0,
    );
    draw_run(
        canvas,
        &fonts.regular,
        footer_size,
        FOOTER,
        960.0 - footer_w / 2.0 + 22.0,
        footer_y,
        DIM,
    );
    let (top, bottom) = (214.0, 1080.0 - MARGIN - 52.0);
    if steps.len() == 1 {
        let sizes = Sizes {
            pad: 36.0,
            badge: 0.0,
            heading: 44.0,
            qr: 470.0,
            primary: 54.0,
            secondary: 32.0,
            radius: 32.0,
        };
        let w = 900.0;
        let h = card_height(fonts, &steps[0], w, sizes).min(bottom - top);
        return step_card(
            canvas,
            fonts,
            ((1920.0 - w) / 2.0, top + (bottom - top - h) / 2.0, w, h),
            &steps[0],
            sizes,
        );
    }
    let sizes = Sizes {
        pad: 36.0,
        badge: 60.0,
        heading: 42.0,
        qr: 430.0,
        primary: 50.0,
        secondary: 32.0,
        radius: 32.0,
    };
    let gap = 48.0;
    let w = 780.0;
    let left = (1920.0 - 2.0 * w - gap) / 2.0;
    let h = steps
        .iter()
        .map(|s| card_height(fonts, s, w, sizes))
        .fold(0.0, f32::max)
        .min(bottom - top);
    let y = top + (bottom - top - h) / 2.0;
    steps.iter().enumerate().all(|(i, step)| {
        step_card(
            canvas,
            fonts,
            (left + i as f32 * (w + gap), y, w, h),
            step,
            sizes,
        )
    })
}

/// The placeholder in the video's place: seen only until the live picture
/// covers it.
fn placeholder(canvas: &mut RgbaImage, fonts: &Fonts, (x, y, w, h): (f32, f32, f32, f32)) {
    let radius = 24.0;
    fill_round(canvas, (x, y, w, h), radius, PANEL, 0.9);
    stroke_round(canvas, (x, y, w, h), radius, 2.0, BORDER, 1.0);
    let mark = 104.0;
    let cx = x + w / 2.0;
    let cy = y + h / 2.0;
    draw_mark(canvas, cx - mark / 2.0, cy - mark + 4.0, mark as u32, 0.45);
    draw_centred(
        canvas,
        &fonts.regular,
        30.0,
        "Waiting for the goggles' picture",
        cx,
        cy + 66.0,
        FAINT,
    );
}

/// The height a step card wants at width `w`.
fn card_height(fonts: &Fonts, step: &Step, w: f32, s: Sizes) -> f32 {
    let lines = wrap(fonts, &step.secondary, s.secondary, w - 2.0 * s.pad)
        .1
        .len() as f32;
    2.0 * s.pad
        + s.badge.max(s.heading * 1.2)
        + s.pad * 0.8
        + s.qr
        + s.pad
        + line_height(&fonts.bold, s.primary)
        + 8.0
        + lines * line_height(&fonts.regular, s.secondary)
}

/// A step card at `rect`, its content centred in it; `false` when its code
/// cannot be drawn big enough.
fn step_card(
    canvas: &mut RgbaImage,
    fonts: &Fonts,
    rect: (f32, f32, f32, f32),
    step: &Step,
    s: Sizes,
) -> bool {
    let (x, y, w, h) = rect;
    fill_round(canvas, rect, s.radius, PANEL, 0.94);
    stroke_round(canvas, rect, s.radius, 2.0, ACCENT, 0.28);
    let inner = w - 2.0 * s.pad;
    let cx = x + w / 2.0;
    let (secondary_size, lines) = wrap(fonts, &step.secondary, s.secondary, inner);
    let head = s.badge.max(s.heading * 1.2);
    let text_h = line_height(&fonts.bold, s.primary)
        + 8.0
        + lines.len() as f32 * line_height(&fonts.regular, secondary_size);
    // The code gives way when the card is short (a password over three lines).
    let qr =
        s.qr.min(h - 2.0 * s.pad - head - s.pad * 0.8 - s.pad - text_h)
            .floor();
    let content = head + s.pad * 0.8 + qr + s.pad + text_h;
    let mut top = y + (h - content) / 2.0;
    // The heading, with its number in a badge, centred as one group.
    let heading_size = fit(&fonts.bold, s.heading, step.heading, inner - s.badge - 16.0);
    let heading_w = text_width(&fonts.bold, heading_size, step.heading);
    let mid = top + head / 2.0;
    if let Some(n) = step.number {
        let group = s.badge + 16.0 + heading_w;
        let left = cx - group / 2.0;
        let badge = (left, mid - s.badge / 2.0, s.badge, s.badge);
        fill_round(canvas, badge, s.badge / 2.0, ACCENT, 0.16);
        stroke_round(canvas, badge, s.badge / 2.0, 2.0, ACCENT, 0.7);
        let digit = s.badge * 0.5;
        draw_centred(
            canvas,
            &fonts.bold,
            digit,
            &n.to_string(),
            left + s.badge / 2.0,
            mid + digit * 0.36,
            ACCENT,
        );
        draw_run(
            canvas,
            &fonts.bold,
            heading_size,
            step.heading,
            left + s.badge + 16.0,
            mid + heading_size * 0.36,
            TEXT,
        );
    } else {
        draw_centred(
            canvas,
            &fonts.bold,
            heading_size,
            step.heading,
            cx,
            mid + heading_size * 0.36,
            TEXT,
        );
    }
    top += head + s.pad * 0.8;
    // The code on its white card.
    let card = (cx - qr / 2.0, top, qr, qr);
    match &step.code {
        Some(code) => {
            if !draw_code(canvas, code, card) {
                return false;
            }
        }
        None => {
            stroke_round(canvas, card, 20.0, 2.0, BORDER, 1.0);
            draw_centred(
                canvas,
                &fonts.regular,
                s.secondary,
                "Join it by its name",
                cx,
                top + qr / 2.0 + s.secondary * 0.36,
                FAINT,
            );
        }
    }
    top += qr + s.pad;
    // The name or the address, big; a long one shrinks to fit.
    let primary = fit(&fonts.bold, s.primary, &step.primary, inner);
    let ascent = fonts.bold.as_scaled(primary).ascent();
    draw_centred(
        canvas,
        &fonts.bold,
        primary,
        &step.primary,
        cx,
        top + ascent,
        TEXT,
    );
    top += line_height(&fonts.bold, s.primary) + 8.0;
    for line in &lines {
        let width: f32 = line
            .iter()
            .map(|g| text_width(fonts.of(g.bold), secondary_size, &g.text))
            .sum();
        let mut pen = cx - width / 2.0;
        let baseline = top + fonts.regular.as_scaled(secondary_size).ascent();
        for g in line {
            pen = draw_run(
                canvas,
                fonts.of(g.bold),
                secondary_size,
                &g.text,
                pen,
                baseline,
                g.colour,
            );
        }
        top += line_height(&fonts.regular, secondary_size);
    }
    true
}

/// The module size a code gets on a white card `side` pixels wide (the card
/// is the quiet zone: four modules on each side).
fn module_for(code: &QrCode, side: f32) -> u32 {
    (side.max(0.0) as u32) / (code.width() as u32 + 8)
}

/// `code` centred on a white rounded card at `rect` (square), every module a
/// whole number of pixels; `false` when the modules would be too small.
fn draw_code(canvas: &mut RgbaImage, code: &QrCode, rect: (f32, f32, f32, f32)) -> bool {
    let module = module_for(code, rect.2);
    if module < MIN_MODULE {
        return false;
    }
    // The corners stay well inside the four-module quiet zone.
    let radius = (module as f32 * 2.0).min(24.0);
    fill_round(canvas, rect, radius, WHITE, 1.0);
    let n = code.width() as u32;
    let drawn = module * n;
    let left = (rect.0 + (rect.2 - drawn as f32) / 2.0).round() as u32;
    let top = (rect.1 + (rect.3 - drawn as f32) / 2.0).round() as u32;
    for (i, colour) in code.to_colors().into_iter().enumerate() {
        if colour == qrcode::Color::Dark {
            let (mx, my) = (i as u32 % n, i as u32 / n);
            for py in top + my * module..top + (my + 1) * module {
                for px in left + mx * module..left + (mx + 1) * module {
                    if px < canvas.width() && py < canvas.height() {
                        canvas.put_pixel(px, py, rgba(INK));
                    }
                }
            }
        }
    }
    true
}

/// The console's background: `--bg`, two soft teal glows and the radio-wave
/// rings from the top-right corner (`Background.tsx`, its 1600x1000 view box
/// scaled by 1.2 to cover 1920x1080).
fn background(canvas: &mut RgbaImage) {
    const K: f32 = 1.2;
    let (rx, ry) = (1470.0 * K, 70.0 * K);
    let (mx, my) = (1250.0 * K, 480.0 * K);
    let (bx, by) = (60.0 * K, 1040.0 * K);
    for (x, y, p) in canvas.enumerate_pixels_mut() {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        let mut c = [f32::from(p[0]), f32::from(p[1]), f32::from(p[2])];
        let mut mix = |colour: Rgb, a: f32| {
            for i in 0..3 {
                c[i] += (f32::from(colour[i]) - c[i]) * a;
            }
        };
        let d = (fx - rx).hypot(fy - ry);
        mix(ACCENT, 0.10 * (1.0 - d / (520.0 * K)).max(0.0));
        let dm = (fx - mx).hypot(fy - my);
        mix(ACCENT, 0.09 * (1.0 - dm / (380.0 * K)).max(0.0));
        // Rings every 82 units from 110, fading outwards; every fourth dashed.
        let ring = |d: f32, first: f32, step: f32, count: f32| -> Option<(f32, f32, f32)> {
            let i = ((d - first * K) / (step * K)).round();
            if !(0.0..count).contains(&i) {
                return None;
            }
            let r = (first + i * step) * K;
            let cover = (1.0 - (d - r).abs() / 0.8).clamp(0.0, 1.0);
            (cover > 0.0).then_some((i, r, cover))
        };
        if let Some((i, r, cover)) = ring(d, 110.0, 82.0, 16.0) {
            let opacity = 0.172 * (1.0 - i / 16.0).powf(1.6) + 0.01;
            let dashed = i as u32 % 4 == 3;
            let along = (fy - ry).atan2(fx - rx) * r;
            if !dashed || along.rem_euclid(9.0 * K) < 2.0 * K {
                mix(ACCENT, opacity * cover * 1.3);
            }
        }
        if let Some((i, _, cover)) = ring(dm, 70.0, 60.0, 7.0) {
            mix(ACCENT, (0.15 - i * 0.017) * cover);
        }
        let db = (fx - bx).hypot(fy - by);
        if let Some((i, _, cover)) = ring(db, 90.0, 70.0, 6.0) {
            mix(ACCENT, (0.08 - i * 0.0115) * cover * 1.3);
        }
        *p = Rgba([c[0] as u8, c[1] as u8, c[2] as u8, 255]);
    }
}

/// The app icon, `size` pixels square, at (`x`, `y`), `alpha` opaque.
fn draw_mark(canvas: &mut RgbaImage, x: f32, y: f32, size: u32, alpha: f32) {
    let Ok(icon) = image::load_from_memory(MARK) else {
        return;
    };
    let icon = icon
        .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    for (ix, iy, p) in icon.enumerate_pixels() {
        let a = f32::from(p[3]) / 255.0 * alpha;
        blend(
            canvas,
            x as i32 + ix as i32,
            y as i32 + iy as i32,
            [p[0], p[1], p[2]],
            a,
        );
    }
}

/// A small teal dot, the console's status-line bullet.
fn dot(canvas: &mut RgbaImage, cx: f32, cy: f32, r: f32) {
    fill_round(canvas, (cx - r, cy - r, 2.0 * r, 2.0 * r), r, ACCENT, 0.9);
}

fn rgba(c: Rgb) -> Rgba<u8> {
    Rgba([c[0], c[1], c[2], 255])
}

/// `colour` over the pixel at (`x`, `y`) with opacity `a`.
fn blend(canvas: &mut RgbaImage, x: i32, y: i32, colour: Rgb, a: f32) {
    if a <= 0.0 || x < 0 || y < 0 || x as u32 >= canvas.width() || y as u32 >= canvas.height() {
        return;
    }
    let a = a.min(1.0);
    let p = canvas.get_pixel_mut(x as u32, y as u32);
    for i in 0..3 {
        p[i] = (f32::from(p[i]) + (f32::from(colour[i]) - f32::from(p[i])) * a).round() as u8;
    }
    p[3] = 255;
}

/// The signed distance from (`px`, `py`) to a rounded rectangle (negative inside).
fn round_distance(px: f32, py: f32, (x, y, w, h): (f32, f32, f32, f32), radius: f32) -> f32 {
    let radius = radius.min(w / 2.0).min(h / 2.0);
    let qx = (px - (x + w / 2.0)).abs() - (w / 2.0 - radius);
    let qy = (py - (y + h / 2.0)).abs() - (h / 2.0 - radius);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
}

/// Calls `paint` with the coverage of every pixel `distance` keeps above zero
/// in `rect` (anti-aliased edges).
fn shade(
    canvas: &mut RgbaImage,
    rect: (f32, f32, f32, f32),
    colour: Rgb,
    alpha: f32,
    cover: impl Fn(f32, f32) -> f32,
) {
    let (x, y, w, h) = rect;
    let (x0, y0) = (x.floor() as i32 - 1, y.floor() as i32 - 1);
    let (x1, y1) = ((x + w).ceil() as i32 + 1, (y + h).ceil() as i32 + 1);
    for py in y0..y1 {
        for px in x0..x1 {
            let c = cover(px as f32 + 0.5, py as f32 + 0.5);
            if c > 0.0 {
                blend(canvas, px, py, colour, alpha * c);
            }
        }
    }
}

fn fill_round(
    canvas: &mut RgbaImage,
    rect: (f32, f32, f32, f32),
    radius: f32,
    colour: Rgb,
    alpha: f32,
) {
    shade(canvas, rect, colour, alpha, |px, py| {
        (0.5 - round_distance(px, py, rect, radius)).clamp(0.0, 1.0)
    });
}

/// A border `width` pixels wide just inside the rounded rectangle.
fn stroke_round(
    canvas: &mut RgbaImage,
    rect: (f32, f32, f32, f32),
    radius: f32,
    width: f32,
    colour: Rgb,
    alpha: f32,
) {
    shade(canvas, rect, colour, alpha, |px, py| {
        let d = round_distance(px, py, rect, radius);
        (0.5 - d)
            .clamp(0.0, 1.0)
            .min((d + width + 0.5).clamp(0.0, 1.0))
    });
}

struct Fonts<'a> {
    bold: FontRef<'a>,
    regular: FontRef<'a>,
}

impl Fonts<'_> {
    fn of(&self, bold: bool) -> &FontRef<'_> {
        if bold { &self.bold } else { &self.regular }
    }
}

fn line_height(font: &FontRef, size: f32) -> f32 {
    let scaled = font.as_scaled(size);
    scaled.ascent() - scaled.descent()
}

fn text_width(font: &FontRef, size: f32, text: &str) -> f32 {
    let scaled = font.as_scaled(size);
    text.chars()
        .map(|c| scaled.h_advance(font.glyph_id(c)))
        .sum()
}

/// The size, `size` or smaller down to 60 % of it, at which `text` fits `width`.
fn fit(font: &FontRef, size: f32, text: &str, width: f32) -> f32 {
    let mut s = size;
    while s > size * 0.6 && text_width(font, s, text) > width {
        s -= 1.0;
    }
    s
}

/// `segs` as lines no wider than `width`: shrunk down to 90 % first, then
/// broken (after a space when the line has one), three lines at most, the
/// rest cut with an ellipsis. Returns the size used and the lines.
fn wrap(fonts: &Fonts, segs: &[Seg], size: f32, width: f32) -> (f32, Vec<Vec<Seg>>) {
    let total = |s: f32| -> f32 {
        segs.iter()
            .map(|g| text_width(fonts.of(g.bold), s, &g.text))
            .sum()
    };
    let mut s = size;
    while s > size * 0.9 && total(s) > width {
        s -= 1.0;
    }
    let one = || {
        segs.iter()
            .map(|g| seg(g.text.clone(), g.bold, g.colour))
            .collect()
    };
    if total(s) <= width {
        return (s, vec![one()]);
    }
    // Character by character, remembering the face of each.
    let chars: Vec<(char, bool, Rgb)> = segs
        .iter()
        .flat_map(|g| g.text.chars().map(move |c| (c, g.bold, g.colour)))
        .collect();
    let advance = |&(c, bold, _): &(char, bool, Rgb)| {
        let f = fonts.of(bold);
        f.as_scaled(s).h_advance(f.glyph_id(c))
    };
    let mut lines: Vec<Vec<(char, bool, Rgb)>> = Vec::new();
    let mut line: Vec<(char, bool, Rgb)> = Vec::new();
    let mut w = 0.0;
    for ch in chars {
        let a = advance(&ch);
        if w + a > width && !line.is_empty() {
            let rest = match line.iter().rposition(|c| c.0 == ' ') {
                Some(i) if i + 1 < line.len() => line.split_off(i + 1),
                _ => Vec::new(),
            };
            lines.push(std::mem::replace(&mut line, rest));
            w = line.iter().map(advance).sum();
        }
        line.push(ch);
        w += a;
    }
    lines.push(line);
    if lines.len() > 3 {
        lines.truncate(3);
        let last = &mut lines[2];
        let ellipsis = ('\u{2026}', last.last().is_some_and(|c| c.1), DIM);
        while !last.is_empty() && last.iter().map(advance).sum::<f32>() + advance(&ellipsis) > width
        {
            last.pop();
        }
        last.push(ellipsis);
    }
    let lines = lines
        .into_iter()
        .map(|l| {
            let mut out: Vec<Seg> = Vec::new();
            for (c, bold, colour) in l {
                match out.last_mut() {
                    Some(g) if g.bold == bold && g.colour == colour => g.text.push(c),
                    _ => out.push(seg(c.to_string(), bold, colour)),
                }
            }
            out
        })
        .collect();
    (s, lines)
}

/// `text` from `x` on, baseline at `y`; returns where the pen ends.
fn draw_run(
    canvas: &mut RgbaImage,
    font: &FontRef,
    size: f32,
    text: &str,
    x: f32,
    y: f32,
    colour: Rgb,
) -> f32 {
    let scaled = font.as_scaled(size);
    let mut pen = x;
    for c in text.chars() {
        let id = font.glyph_id(c);
        let glyph = id.with_scale_and_position(size, point(pen, y));
        if let Some(outline) = font.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            outline.draw(|gx, gy, coverage| {
                blend(
                    canvas,
                    bounds.min.x as i32 + gx as i32,
                    bounds.min.y as i32 + gy as i32,
                    colour,
                    coverage,
                );
            });
        }
        pen += scaled.h_advance(id);
    }
    pen
}

fn draw_centred(
    canvas: &mut RgbaImage,
    font: &FontRef,
    size: f32,
    text: &str,
    centre_x: f32,
    y: f32,
    colour: Rgb,
) {
    let w = text_width(font, size, text);
    draw_run(canvas, font, size, text, centre_x - w / 2.0, y, colour);
}

/// What the touch panel shows while the web interface is not on it yet (or
/// cannot be): the console's background with a teal glow, the goggles mark,
/// a title and one dim line under it, `width` x `height` (the panel's mode).
/// Without the font only the background and the mark are drawn.
pub fn panel_splash(width: u32, height: u32, title: &str, detail: &str) -> RgbaImage {
    let mut canvas = RgbaImage::from_pixel(width.max(1), height.max(1), rgba(BG));
    let (w, h) = (width as f32, height as f32);
    let (gx, gy, reach) = (w * 0.92, h * 0.08, w.max(h) * 0.75);
    for (x, y, p) in canvas.enumerate_pixels_mut() {
        let d = (x as f32 - gx).hypot(y as f32 - gy);
        let a = 0.12 * (1.0 - d / reach).max(0.0);
        for i in 0..3 {
            p[i] = (f32::from(p[i]) + (f32::from(ACCENT[i]) - f32::from(p[i])) * a) as u8;
        }
    }
    let unit = w.min(h * 5.0 / 3.0);
    let mark = (unit * 0.16).round() as u32;
    draw_mark(
        &mut canvas,
        (w - mark as f32) / 2.0,
        h * 0.42 - mark as f32,
        mark,
        1.0,
    );
    let Ok(bold_bytes) = std::fs::read(FONT_BOLD) else {
        return canvas;
    };
    let regular_bytes = std::fs::read(FONT_REGULAR).unwrap_or_else(|_| bold_bytes.clone());
    let (Ok(bold), Ok(regular)) = (
        FontRef::try_from_slice(&bold_bytes),
        FontRef::try_from_slice(&regular_bytes),
    ) else {
        return canvas;
    };
    let room = w - 2.0 * unit * 0.06;
    let size = fit(&bold, unit * 0.05, title, room);
    draw_centred(&mut canvas, &bold, size, title, w / 2.0, h * 0.56, TEXT);
    let size = fit(&regular, unit * 0.032, detail, room);
    draw_centred(&mut canvas, &regular, size, detail, w / 2.0, h * 0.65, DIM);
    // The console's status-line bullet, under the text.
    dot(&mut canvas, w / 2.0, h * 0.76, (unit * 0.007).max(3.0));
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tv_qr::Wifi;

    #[test]
    fn the_panel_splash_is_the_panel_size_and_not_blank() {
        let picture = panel_splash(800, 480, "Starting the web interface…", "One moment");
        assert_eq!(picture.dimensions(), (800, 480));
        // The mark is drawn whether or not the font is there.
        assert!(picture.pixels().any(|p| p[1] > 150), "something bright");
        assert_eq!(panel_splash(1024, 600, "a", "b").dimensions(), (1024, 600));
    }

    fn ap(ssid: &str, password: Option<&str>) -> Spec {
        Spec {
            wifi: Some(Wifi {
                ssid: ssid.into(),
                password: password.map(str::to_owned),
                open: password.is_none(),
            }),
            watch_url: "http://192.168.50.1/watch.html".into(),
        }
    }

    fn joined() -> Spec {
        Spec {
            wifi: None,
            watch_url: "http://192.168.178.42/watch.html".into(),
        }
    }

    /// The picture, or `None` on a system without the font (then nothing is
    /// drawn at all, which is checked too).
    fn picture(spec: &Spec, mode: Mode) -> Option<RgbaImage> {
        let Some(png) = render(spec, mode) else {
            assert!(!std::path::Path::new(FONT_BOLD).exists());
            return None;
        };
        let image = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), REFERENCE);
        Some(image)
    }

    fn white(image: &RgbaImage, x0: u32, x1: u32) -> usize {
        image
            .enumerate_pixels()
            .filter(|(x, _, p)| (x0..x1).contains(x) && p.0[..3] == [255, 255, 255])
            .count()
    }

    #[test]
    fn the_video_area_is_16_by_9_and_leaves_a_strip() {
        let (x, y, w, h) = BESIDE_VIDEO;
        assert_eq!(w * 9, h * 16);
        assert_eq!(y * 2 + h, REFERENCE.1, "centred vertically");
        assert!(1920 - (x + w) >= 400, "room for the codes");
    }

    #[test]
    fn both_layouts_draw_the_codes_and_keep_the_video_area_free() {
        let spec = ap("ungoggled", Some("ungoggled"));
        if let Some(image) = picture(&spec, Mode::Beside) {
            let (x, y, w, h) = BESIDE_VIDEO;
            // Nothing bright inside the video's place: only the calm placeholder.
            for py in y..y + h {
                for px in x..x + w {
                    let p = image.get_pixel(px, py).0;
                    assert!(p[..3].iter().all(|&v| v < 160), "{px},{py}: {p:?}");
                }
            }
            // Both codes in the strip at the right, none at the left.
            assert_eq!(white(&image, 0, x + w), 0);
            assert!(white(&image, x + w, 1920) > 2 * 150 * 150);
        }
        if let Some(image) = picture(&spec, Mode::Full) {
            assert!(white(&image, 0, 960) > 250 * 250);
            assert!(white(&image, 960, 1920) > 250 * 250);
        }
        assert_eq!(render(&spec, Mode::Off), None);
    }

    #[test]
    fn a_joined_network_shows_only_the_address() {
        if let Some(image) = picture(&joined(), Mode::Full) {
            // One code, centred: as much white left of the middle as right of it.
            let (l, r) = (white(&image, 0, 960), white(&image, 960, 1920));
            assert!(l > 150 * 300 && l.abs_diff(r) < l / 20, "{l} {r}");
        }
        if let Some(image) = picture(&joined(), Mode::Beside) {
            let (x, _, w, _) = BESIDE_VIDEO;
            assert!(white(&image, x + w, 1920) > 220 * 220);
        }
    }

    #[test]
    fn a_long_network_still_gets_big_modules() {
        // The longest a Wi-Fi can be: a 32 character name, a 63 character password.
        let ssid = "A very long network name 5GHz 24";
        let password = "0123456789".repeat(7)[..63].to_owned();
        let wifi = code(&crate::first_start::wifi_qr_text(ssid, Some(&password))).unwrap();
        let watch = code("http://192.168.50.1:8080/watch.html").unwrap();
        for c in [&wifi, &watch] {
            // The code card of Beside with the password on one or two lines.
            assert!(module_for(c, 265.0) >= 5, "{}", c.width());
        }
        // Still drawn (smaller) with a password over three lines and with
        // characters the code has to escape.
        for spec in [
            ap(ssid, Some(&password)),
            ap(
                "A;very:long,network\\name 5GHz!!",
                Some(&"p;a:s,s\\".repeat(8)[..63]),
            ),
        ] {
            picture(&spec, Mode::Beside);
            picture(&spec, Mode::Full);
        }
    }

    #[test]
    fn long_lines_shrink_and_wrap() {
        let Ok(bytes) = std::fs::read(FONT_BOLD) else {
            return;
        };
        let fonts = Fonts {
            bold: FontRef::try_from_slice(&bytes).unwrap(),
            regular: FontRef::try_from_slice(&bytes).unwrap(),
        };
        let short = [seg("Password: ", false, DIM), seg("secret", true, TEXT)];
        let (size, lines) = wrap(&fonts, &short, 24.0, 400.0);
        assert_eq!((size, lines.len()), (24.0, 1));
        let long = [
            seg("Password: ", false, DIM),
            seg("x".repeat(63), true, TEXT),
        ];
        let (size, lines) = wrap(&fonts, &long, 24.0, 300.0);
        assert!(size >= 21.0 && (2..=3).contains(&lines.len()));
        // The label stays whole on the first line.
        assert_eq!(lines[0][0].text, "Password: ");
        for line in &lines {
            let w: f32 = line
                .iter()
                .map(|g| text_width(&fonts.bold, size, &g.text))
                .sum();
            assert!(w <= 300.0, "{w}");
        }
        assert!(fit(&fonts.bold, 50.0, &"W".repeat(60), 400.0) >= 30.0);
    }

    /// `UNGOGGLED_TV_QR_DIR=/some/dir cargo test tv_picture -- --ignored`
    /// writes every case as a PNG to look at and to decode.
    #[test]
    #[ignore]
    fn write_the_pictures() {
        let Ok(dir) = std::env::var("UNGOGGLED_TV_QR_DIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut hidden = ap("ungoggled", None);
        if let Some(w) = hidden.wifi.as_mut() {
            w.open = false;
        }
        let cases = [
            ("default", ap("ungoggled", Some("ungoggled"))),
            (
                "long",
                ap(
                    "A very long network name 5GHz",
                    Some("correct-horse-battery-staple-42"),
                ),
            ),
            (
                "longest",
                ap(
                    "A;very:long,network\\name 5GHz!!",
                    Some(&"p;a:s,s\\".repeat(8)[..63]),
                ),
            ),
            ("open", ap("Flying field", None)),
            ("hidden", hidden),
            ("joined", joined()),
        ];
        for (name, spec) in &cases {
            for (mode, label) in [(Mode::Beside, "beside"), (Mode::Full, "full")] {
                let png = render(spec, mode).expect(name);
                std::fs::write(dir.join(format!("{name}-{label}.png")), png).unwrap();
            }
        }
    }
}
