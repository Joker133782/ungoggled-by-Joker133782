//! QR codes for spectators on the TV, switched on by hand in the Spectator
//! stream panel (`/api/stream/tv-qr`) and off again the same way (a restart
//! of the service also ends it: nothing is remembered).
//!
//! Two layouts. `Beside`: the live picture shrinks to the left and the codes
//! stand in the freed strip. The picture is drawn on the screen's primary
//! plane (`tv_picture`), the decoder's overlay plane is moved and scaled by
//! the display chip (`kmssink render-rectangle`), so it costs the Pi nothing
//! extra. `Full`: the codes fill the screen and the decoder stops showing; the
//! stream, the recording and the phones' view of the flight go on as before.
//! This module holds the shared types and the arithmetic; the picture itself
//! is drawn by `tv_picture`, the rest by the render loop in `video.rs`.
use crate::first_start::DEFAULT_AP_ADDRESS;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Off,
    Beside,
    Full,
}

/// How to join the Pi's own Wi-Fi.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wifi {
    pub ssid: String,
    /// `None` for an open network.
    pub password: Option<String>,
    pub open: bool,
}

/// What the picture says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    /// Absent when the Pi has joined another network: the spectators are on
    /// it already, so only the stream's address is shown.
    pub wifi: Option<Wifi>,
    /// Where the spectator page is, as a phone opens it (plain `http://`).
    pub watch_url: String,
}

/// A rectangle: x, y, width, height in pixels.
pub type Rect = (u32, u32, u32, u32);

/// What the render loop is told: the layout and the picture file to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub mode: Mode,
    pub picture: PathBuf,
}

/// The size every picture is drawn at; the display scales it to the screen.
pub const REFERENCE: (u32, u32) = (1920, 1080);

/// Where `reference` (a rectangle of the 1920x1080 picture) lies on a screen of
/// `width` x `height` pixels, the picture being scaled to fit and centred the
/// way `assets::pixels` does it.
pub fn screen_rect(reference: Rect, width: u32, height: u32) -> Rect {
    let scale =
        (f64::from(width) / f64::from(REFERENCE.0)).min(f64::from(height) / f64::from(REFERENCE.1));
    let offset_x = (f64::from(width) - f64::from(REFERENCE.0) * scale) / 2.0;
    let offset_y = (f64::from(height) - f64::from(REFERENCE.1) * scale) / 2.0;
    let at = |v: u32, offset: f64| (offset + f64::from(v) * scale).round().max(0.0) as u32;
    let by = |v: u32| (f64::from(v) * scale).round().max(1.0) as u32;
    (
        at(reference.0, offset_x),
        at(reference.1, offset_y),
        by(reference.2),
        by(reference.3),
    )
}

/// What the picture has to say, from what the Pi knows about its network:
/// `share` is `wifi::share()`, `client` is `wifi::client_status()`.
/// `None` when it has no address to give.
pub fn spec(
    share: &Value,
    ap_address: Option<&str>,
    client: &Value,
    http_port: u16,
) -> Option<Spec> {
    let host_url = |host: &str| {
        if http_port == 80 {
            format!("http://{host}/watch.html")
        } else {
            format!("http://{host}:{http_port}/watch.html")
        }
    };
    if client["active"].as_bool() == Some(true) {
        let ip = client["ip"].as_str()?;
        return Some(Spec {
            wifi: None,
            watch_url: host_url(ip.split('/').next().unwrap_or(ip)),
        });
    }
    if share["mode"].as_str() != Some("ap") {
        return None;
    }
    let ssid = share["ssid"].as_str().filter(|s| !s.is_empty())?.to_owned();
    let password = share["password"]
        .as_str()
        .filter(|p| !p.is_empty())
        .map(str::to_owned);
    let open = password.is_none() && share["security"].as_str() == Some("nopass");
    Some(Spec {
        wifi: Some(Wifi {
            ssid,
            password,
            open,
        }),
        watch_url: host_url(ap_address.unwrap_or(DEFAULT_AP_ADDRESS)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_rectangle_of_the_picture_lands_on_the_screen() {
        let video = (48, 180, 1216, 720);
        // The screen the picture was drawn for: unchanged.
        assert_eq!(screen_rect(video, 1920, 1080), video);
        // A 720p screen: everything scales by two thirds.
        assert_eq!(screen_rect(video, 1280, 720), (32, 120, 811, 480));
        // 4K: twice as big.
        assert_eq!(screen_rect(video, 3840, 2160), (96, 360, 2432, 1440));
        // A screen that is not 16:9 keeps the picture's shape and centres it.
        assert_eq!(
            screen_rect((0, 0, 1920, 1080), 1280, 1024),
            (0, 152, 1280, 720)
        );
    }

    #[test]
    fn the_address_follows_the_network() {
        let ap = json!({"mode":"ap","ssid":"ungoggled","security":"WPA","password":"secret"});
        let none = json!({"active":false});
        let spec = spec(&ap, None, &none, 80).unwrap();
        assert_eq!(spec.watch_url, "http://192.168.50.1/watch.html");
        let wifi = spec.wifi.unwrap();
        assert_eq!(wifi.ssid, "ungoggled");
        assert_eq!(wifi.password.as_deref(), Some("secret"));
        assert!(!wifi.open);
        assert_eq!(
            super::spec(&ap, Some("10.0.0.1"), &none, 8080)
                .unwrap()
                .watch_url,
            "http://10.0.0.1:8080/watch.html"
        );
        // An open network.
        let open = json!({"mode":"ap","ssid":"Open","security":"nopass","password":null});
        let wifi = super::spec(&open, None, &none, 80).unwrap().wifi.unwrap();
        assert_eq!((wifi.password, wifi.open), (None, true));
        // Joined another network: no Wi-Fi to join, the address there.
        let joined = json!({"active":true,"ssid":"Home","ip":"192.168.1.20/24"});
        let spec = super::spec(&json!({"mode":"client","ssid":"Home"}), None, &joined, 80).unwrap();
        assert_eq!(spec.wifi, None);
        assert_eq!(spec.watch_url, "http://192.168.1.20/watch.html");
        // Joined, but no address yet; no access point at all: nothing to say.
        let waiting = json!({"active":true,"ssid":"Home","ip":null});
        assert_eq!(
            super::spec(&json!({"mode":"client"}), None, &waiting, 80),
            None
        );
        assert_eq!(super::spec(&json!({"mode":"none"}), None, &none, 80), None);
    }
}
