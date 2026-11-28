//! The first-start screen on the TV: until somebody has set a control
//! password, the idle screen is replaced by "join this Wi-Fi" and "open this
//! address", each with a QR code a phone camera reads, so a new Pi needs no
//! typing and no manual. Once the password is set (the console asks for one on
//! the first visit) the idle screen comes back by itself. The picture is drawn
//! by `assets::render_first_start`; this module decides when it is due and what
//! it says.
use crate::system_password::FACTORY_PASSWORD;
use serde_json::Value;

/// The address of the Pi's own Wi-Fi when its configuration does not say.
pub const DEFAULT_AP_ADDRESS: &str = "192.168.50.1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstStart {
    pub ssid: String,
    /// The Wi-Fi password, only while it is the published factory one (a
    /// password somebody chose is not shown on a screen, nor put in a QR code).
    pub password: Option<String>,
    /// The access point has no password at all (an open network).
    pub open: bool,
    /// Where the console is, as a phone should open it (plain `http://`, which
    /// the Pi redirects to its secure address).
    pub url: String,
}

/// The screen's content when it is due: no control password yet, and the Pi
/// is the access point (`wifi::share()` says `"mode":"ap"`; while it has
/// joined another network its own Wi-Fi is down and a join screen would
/// mislead). `None` otherwise.
pub fn due(
    auth_configured: bool,
    share: &Value,
    ap_address: Option<&str>,
    http_port: u16,
) -> Option<FirstStart> {
    if auth_configured || share["mode"].as_str() != Some("ap") {
        return None;
    }
    let ssid = share["ssid"].as_str().filter(|s| !s.is_empty())?.to_owned();
    let password = share["password"]
        .as_str()
        .filter(|p| *p == FACTORY_PASSWORD)
        .map(str::to_owned);
    let open = share["security"].as_str() == Some("nopass");
    let host = ap_address.unwrap_or(DEFAULT_AP_ADDRESS);
    let url = if http_port == 80 {
        format!("http://{host}")
    } else {
        format!("http://{host}:{http_port}")
    };
    Some(FirstStart {
        ssid,
        password,
        open,
        url,
    })
}

/// The text of a Wi-Fi QR code (`WIFI:S:<ssid>;T:WPA;P:<password>;;`, what a
/// phone camera offers to join), the characters the format reserves escaped
/// (the same as `web/src/wifi-qr.ts`). No password: an open network.
pub fn wifi_qr_text(ssid: &str, password: Option<&str>) -> String {
    let esc = |s: &str| {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            if matches!(c, '\\' | ';' | ',' | ':' | '"') {
                out.push('\\');
            }
            out.push(c);
        }
        out
    };
    match password {
        Some(p) => format!("WIFI:S:{};T:WPA;P:{};;", esc(ssid), esc(p)),
        None => format!("WIFI:S:{};T:nopass;;", esc(ssid)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ap(ssid: &str, password: &str) -> Value {
        json!({"mode":"ap","ssid":ssid,"security":"WPA","password":password})
    }

    #[test]
    fn it_is_due_only_without_a_password_and_on_the_pis_own_wifi() {
        let share = ap("ungoggled", "ungoggled");
        let screen = due(false, &share, None, 80).unwrap();
        assert_eq!(screen.ssid, "ungoggled");
        assert_eq!(screen.password.as_deref(), Some("ungoggled"));
        assert_eq!(screen.url, "http://192.168.50.1");
        // A password is set: the idle screen is back.
        assert_eq!(due(true, &share, None, 80), None);
        // Joined another network (its own Wi-Fi is down), or no access point.
        for other in [
            json!({"mode":"client","ssid":"Home"}),
            json!({"mode":"none"}),
            json!({"mode":"ap","ssid":null,"password":"x"}),
            json!({"mode":"ap","ssid":"","password":"x"}),
        ] {
            assert_eq!(due(false, &other, None, 80), None, "{other}");
        }
    }

    #[test]
    fn a_chosen_wifi_password_is_never_shown() {
        let screen = due(false, &ap("MyPi", "correct horse"), None, 80).unwrap();
        assert_eq!(screen.ssid, "MyPi");
        assert_eq!(screen.password, None);
        // A chosen password gives no Wi-Fi code at all: a code without it would
        // read as an open network.
        assert!(
            !due(false, &ap("MyPi", "correct horse"), None, 80)
                .unwrap()
                .open
        );
        let open = json!({"mode":"ap","ssid":"MyPi","security":"nopass","password":null});
        let screen = due(false, &open, None, 80).unwrap();
        assert_eq!((screen.password, screen.open), (None, true));
    }

    #[test]
    fn the_address_follows_the_configuration_and_the_port() {
        let share = ap("ungoggled", "ungoggled");
        assert_eq!(
            due(false, &share, Some("10.0.0.1"), 8080).unwrap().url,
            "http://10.0.0.1:8080"
        );
    }

    #[test]
    fn the_wifi_qr_text_escapes_what_the_format_reserves() {
        assert_eq!(
            wifi_qr_text("ungoggled", Some("ungoggled")),
            "WIFI:S:ungoggled;T:WPA;P:ungoggled;;"
        );
        assert_eq!(
            wifi_qr_text("a;b:c", Some(r#"p\w"d,"#)),
            r#"WIFI:S:a\;b\:c;T:WPA;P:p\\w\"d\,;;"#
        );
        assert_eq!(wifi_qr_text("Open", None), "WIFI:S:Open;T:nopass;;");
    }
}
