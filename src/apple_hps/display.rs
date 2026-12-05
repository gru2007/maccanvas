// Apple SetDisplayConfiguration (0x1d), after iShareScreen's virtual-display
// builder and protocol notes (AGPL-3.0-or-later).
//
// This is the High Performance "dedicated display" Apple's Screen Sharing app
// uses: the Mac renders a virtual display at the viewer's resolution (Retina
// or 1x) instead of streaming, and scaling, its physical panel.
use serde::{Deserialize, Serialize};

use crate::{
    error::{Error, Result},
    geometry::Extent,
};

const MESSAGE: u8 = 0x1d;
const DESCRIPTOR: usize = 0x9c;
const MODE: usize = 0x1c;
/// Whether MacCanvas may ask the Mac for a virtual display (0x1d). Disabled:
/// on macOS 27.2.1 the request hung WindowServer, which then logged out every
/// user on the Mac. Keep it off until the message is verified against a
/// capture of Apple's own client on a machine nobody else is using.
pub const VIRTUAL_DISPLAYS_ENABLED: bool = false;
/// screensharingd caps a virtual display's backing store at 3840x2160.
pub const MAXIMUM: (u32, u32) = (3840, 2160);

/// Which Mac display an HEVC session streams.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HevcDisplay {
    /// The Mac's physical display, unchanged (mirrors what is on its screen).
    #[default]
    Physical,
    /// A virtual display sized to this Windows monitor.
    MatchMonitor,
    Virtual1080,
    Virtual1440,
    Virtual1600,
    Virtual2160,
}

impl HevcDisplay {
    pub const ALL: [Self; 6] = [
        Self::Physical,
        Self::MatchMonitor,
        Self::Virtual1080,
        Self::Virtual1440,
        Self::Virtual1600,
        Self::Virtual2160,
    ];

    pub fn from_index(index: i32) -> Result<Self> {
        usize::try_from(index)
            .ok()
            .and_then(|index| Self::ALL.get(index).copied())
            .ok_or_else(|| Error::Configuration("Choose a supported Mac display option".into()))
    }

    pub fn index(self) -> i32 {
        Self::ALL
            .iter()
            .position(|&display| display == self)
            .expect("display is listed") as i32
    }

    pub fn is_virtual(self) -> bool {
        self != Self::Physical
    }

    /// The pixel size the Mac should render, given this PC's monitor.
    pub fn pixels(self, monitor: Option<Extent>) -> Option<Extent> {
        let (width, height) = match self {
            Self::Physical => return None,
            Self::MatchMonitor => monitor
                .map(|monitor| (monitor.width, monitor.height))
                .unwrap_or((1920, 1080)),
            Self::Virtual1080 => (1920, 1080),
            Self::Virtual1440 => (2560, 1440),
            Self::Virtual1600 => (2560, 1600),
            Self::Virtual2160 => (3840, 2160),
        };
        fit(width, height)
    }
}

/// The pixel size of the monitor showing MacCanvas (the foreground window),
/// or the primary monitor.
#[cfg(windows)]
pub fn monitor() -> Option<Extent> {
    use windows::Win32::{
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
        },
        UI::WindowsAndMessaging::GetForegroundWindow,
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: plain Win32 queries; `info` is a correctly sized MONITORINFO.
    let found = unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(monitor, &mut info).as_bool()
    };
    let width = u32::try_from(info.rcMonitor.right - info.rcMonitor.left).ok()?;
    let height = u32::try_from(info.rcMonitor.bottom - info.rcMonitor.top).ok()?;
    found.then(|| Extent::new(width, height).ok()).flatten()
}

#[cfg(not(windows))]
pub fn monitor() -> Option<Extent> {
    None
}

/// Clamps to the server cap while keeping the aspect ratio and even sizes.
fn fit(width: u32, height: u32) -> Option<Extent> {
    if width < 640 || height < 480 {
        return Extent::new(width.max(640), height.max(480)).ok();
    }
    let scale = (f64::from(MAXIMUM.0) / f64::from(width))
        .min(f64::from(MAXIMUM.1) / f64::from(height))
        .min(1.0);
    let even = |value: f64| ((value / 2.0).floor() as u32) * 2;
    Extent::new(
        even(f64::from(width) * scale),
        even(f64::from(height) * scale),
    )
    .ok()
}

/// A complete SetDisplayConfiguration for one dynamic virtual display.
/// `pixels` is the backing size; with `retina` the Mac draws its interface at
/// 2x, so the logical (point) size is half of it.
pub(super) fn configuration(pixels: Extent, retina: bool, hdr: bool) -> Result<Vec<u8>> {
    if pixels.width > MAXIMUM.0 || pixels.height > MAXIMUM.1 {
        return Err(Error::Configuration(
            "The Mac's virtual display is limited to 3840x2160".into(),
        ));
    }
    let scale = if retina { 2 } else { 1 };
    let points = (
        (pixels.width / scale).max(1),
        (pixels.height / scale).max(1),
    );
    // The native client advertises several modes; the first is current.
    let mut modes = vec![(pixels.width, pixels.height, points.0, points.1)];
    for (width, height) in [(1920, 1080), (2560, 1440), (3840, 2160)] {
        let mode = (width, height, width / scale, height / scale);
        if !modes.contains(&mode) && width <= MAXIMUM.0 && height <= MAXIMUM.1 {
            modes.push(mode);
        }
    }
    let size = DESCRIPTOR + MODE * modes.len();
    let mut descriptor = vec![0; size];
    descriptor[..2].copy_from_slice(&(size as u16).to_be_bytes());
    let name = b"MacCanvas Virtual Display";
    descriptor[2..2 + name.len()].copy_from_slice(name);
    descriptor[0x7a..0x7e].copy_from_slice(&1_u32.to_be_bytes()); // dynamic resolution
    descriptor[0x7e..0x82].copy_from_slice(&4_u32.to_be_bytes()); // virtual display
    // A ~110 DPI panel keeps macOS's default text size sensible.
    let millimetres = |pixels: u32| (f64::from(pixels) / f64::from(scale) * 0.2309) as f32;
    descriptor[0x82..0x86].copy_from_slice(&millimetres(pixels.width).to_be_bytes());
    descriptor[0x86..0x8a].copy_from_slice(&millimetres(pixels.height).to_be_bytes());
    descriptor[0x8a..0x8e].copy_from_slice(&MAXIMUM.0.to_be_bytes());
    descriptor[0x8e..0x92].copy_from_slice(&MAXIMUM.1.to_be_bytes());
    // current/preferred mode 0; +0x96 carries 7 like the native client.
    descriptor[0x96..0x9a].copy_from_slice(&7_u32.to_be_bytes());
    descriptor[0x9a..0x9c].copy_from_slice(&(modes.len() as u16).to_be_bytes());
    for (index, (width, height, scaled_width, scaled_height)) in modes.into_iter().enumerate() {
        let entry = &mut descriptor[DESCRIPTOR + MODE * index..DESCRIPTOR + MODE * (index + 1)];
        entry[..4].copy_from_slice(&width.to_be_bytes());
        entry[4..8].copy_from_slice(&height.to_be_bytes());
        entry[8..12].copy_from_slice(&scaled_width.to_be_bytes());
        entry[12..16].copy_from_slice(&scaled_height.to_be_bytes());
        entry[16..24].copy_from_slice(&60.0_f64.to_be_bytes());
        entry[24..28].copy_from_slice(&u32::from(hdr).to_be_bytes());
    }
    let mut message = vec![MESSAGE, 0];
    message.extend_from_slice(&((8 + size) as u16).to_be_bytes());
    message.extend_from_slice(&1_u16.to_be_bytes()); // version
    message.extend_from_slice(&1_u16.to_be_bytes()); // one display
    message.extend_from_slice(&0_u32.to_be_bytes()); // flags
    message.extend_from_slice(&descriptor);
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extent(width: u32, height: u32) -> Extent {
        Extent::new(width, height).unwrap()
    }

    #[test]
    fn matches_the_documented_wire_layout() {
        let message = configuration(extent(3840, 2160), true, false).unwrap();
        // One descriptor with modes 3840x2160@2x, 1920x1080@2x, 2560x1440@2x.
        assert_eq!(message.len(), 12 + 0x9c + 3 * 0x1c);
        assert_eq!(&message[..4], &[0x1d, 0, 0, (message.len() - 4) as u8]);
        assert_eq!(&message[4..12], &[0, 1, 0, 1, 0, 0, 0, 0]);
        let descriptor = &message[12..];
        assert_eq!(
            usize::from(u16::from_be_bytes([descriptor[0], descriptor[1]])),
            descriptor.len()
        );
        assert_eq!(&descriptor[0x7a..0x82], &[0, 0, 0, 1, 0, 0, 0, 4]);
        assert_eq!(&descriptor[0x92..0x96], &[0, 0, 0, 0]);
        assert_eq!(&descriptor[0x9a..0x9c], &[0, 3]);
        let mode = &descriptor[0x9c..0x9c + 0x1c];
        let word = |offset: usize| u32::from_be_bytes(mode[offset..offset + 4].try_into().unwrap());
        assert_eq!(
            (word(0), word(4), word(8), word(12)),
            (3840, 2160, 1920, 1080)
        );
        assert_eq!(&mode[16..24], &60.0_f64.to_be_bytes());
        assert_eq!(word(24), 0);
    }

    #[test]
    fn flat_displays_use_the_same_point_and_pixel_size() {
        let message = configuration(extent(1920, 1080), false, true).unwrap();
        let mode = &message[12 + 0x9c..12 + 0x9c + 0x1c];
        assert_eq!(
            &mode[..16],
            &[0, 0, 7, 128, 0, 0, 4, 56, 0, 0, 7, 128, 0, 0, 4, 56]
        );
        assert_eq!(&mode[24..28], &[0, 0, 0, 1]);
        assert!(configuration(extent(5120, 2880), false, false).is_err());
    }

    #[test]
    fn display_sizes_respect_the_server_cap() {
        assert_eq!(HevcDisplay::Physical.pixels(None), None);
        assert_eq!(
            HevcDisplay::Virtual1440.pixels(None),
            Some(extent(2560, 1440))
        );
        assert_eq!(
            HevcDisplay::MatchMonitor.pixels(None),
            Some(extent(1920, 1080))
        );
        assert_eq!(
            HevcDisplay::MatchMonitor.pixels(Some(extent(5120, 2880))),
            Some(extent(3840, 2160))
        );
        assert_eq!(
            HevcDisplay::MatchMonitor.pixels(Some(extent(3440, 1440))),
            Some(extent(3440, 1440))
        );
        assert_eq!(
            HevcDisplay::MatchMonitor.pixels(Some(extent(5120, 1440))),
            Some(extent(3840, 1080))
        );
        for display in HevcDisplay::ALL {
            assert_eq!(HevcDisplay::from_index(display.index()).unwrap(), display);
        }
    }
}
