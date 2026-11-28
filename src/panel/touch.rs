//! The panel's touch controller: found by what it can do in
//! `/proc/bus/input/devices`, never by its number (which changes with the
//! boot). The display server reads it (libinput, `xorg.rs`); the browser gets
//! its touches from there.
use std::{fs, path::Path};

const ABS_X: usize = 0x00;
const ABS_Y: usize = 0x01;
const ABS_MT_POSITION_X: usize = 0x35;
const ABS_MT_POSITION_Y: usize = 0x36;

/// A device of `/proc/bus/input/devices`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    /// `event0` etc.
    pub handler: String,
    /// Reports the multi-touch slots (else single touch: ABS_X/ABS_Y).
    pub multitouch: bool,
}

/// `bits` (a `B: ABS=...` value: hex words, the highest first) has bit `n`.
pub fn has_bit(bits: &str, n: usize) -> bool {
    let words: Vec<u64> = bits
        .split_whitespace()
        .rev()
        .filter_map(|w| u64::from_str_radix(w, 16).ok())
        .collect();
    let per = usize::BITS as usize; // the kernel prints `long`s
    words
        .get(n / per)
        .is_some_and(|w| (w >> (n % per)) & 1 == 1)
}

/// The touch screen among the devices listed in `/proc/bus/input/devices`: a
/// direct-input device (`INPUT_PROP_DIRECT`) with absolute X and Y.
pub fn find_touchscreen(devices: &str) -> Option<Found> {
    devices.split("\n\n").find_map(|block| {
        let mut name = None;
        let mut handler = None;
        let (mut prop, mut abs) = ("", "");
        for line in block.lines() {
            if let Some(v) = line.strip_prefix("N: Name=") {
                name = Some(v.trim_matches('"').to_owned());
            } else if let Some(v) = line.strip_prefix("H: Handlers=") {
                handler = v
                    .split_whitespace()
                    .find(|h| h.starts_with("event"))
                    .map(str::to_owned);
            } else if let Some(v) = line.strip_prefix("B: PROP=") {
                prop = v;
            } else if let Some(v) = line.strip_prefix("B: ABS=") {
                abs = v;
            }
        }
        let direct = has_bit(prop, 1);
        let multitouch = has_bit(abs, ABS_MT_POSITION_X) && has_bit(abs, ABS_MT_POSITION_Y);
        let single = has_bit(abs, ABS_X) && has_bit(abs, ABS_Y);
        (direct && (multitouch || single)).then_some(())?;
        Some(Found {
            name: name.unwrap_or_default(),
            handler: handler?,
            multitouch,
        })
    })
}

/// The touch screen now (`proc_devices`: `/proc/bus/input/devices`).
pub fn find(proc_devices: &Path) -> Option<Found> {
    find_touchscreen(&fs::read_to_string(proc_devices).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real panel's entry (Waveshare 4.3", edt-ft5x06), as read on the test Pi.
    const FT5X06: &str = "I: Bus=0018 Vendor=0000 Product=0000 Version=0000
N: Name=\"10-0038 generic ft5x06 (79)\"
P: Phys=
S: Sysfs=/devices/platform/soc/fe205000.i2c/i2c-22/i2c-10/10-0038/input/input0
U: Uniq=
H: Handlers=mouse0 event0
B: PROP=2
B: EV=b
B: KEY=400 0 0 0 0 0
B: ABS=260800000000003

I: Bus=001e Vendor=0000 Product=0000 Version=0001
N: Name=\"vc4-hdmi-0\"
P: Phys=vc4-hdmi-0/input0
H: Handlers=kbd event1
B: PROP=20
B: EV=100017
B: REL=3

";

    #[test]
    fn the_touch_screen_is_found_by_what_it_can_do() {
        assert_eq!(
            find_touchscreen(FT5X06),
            Some(Found {
                name: "10-0038 generic ft5x06 (79)".into(),
                handler: "event0".into(),
                multitouch: true
            })
        );
        // The HDMI remote-control inputs are no touch screens.
        let without = FT5X06.split("\n\n").nth(1).unwrap();
        assert_eq!(find_touchscreen(without), None);
        assert_eq!(find_touchscreen(""), None);
        // A touchpad is not direct input, even with the same axes.
        assert_eq!(
            find_touchscreen(&FT5X06.replace("B: PROP=2", "B: PROP=1")),
            None
        );
    }

    #[test]
    fn bitmaps_are_read_lowest_word_last() {
        assert!(has_bit("260800000000003", 0));
        assert!(has_bit("260800000000003", 0x35));
        assert!(has_bit("260800000000003", 0x39));
        assert!(!has_bit("260800000000003", 0x34));
        assert!(has_bit("1 0", 64));
        assert!(!has_bit("", 0));
    }
}
