use serde::{Deserialize, Serialize};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::error::OsError;
use tao::event_loop::EventLoopWindowTarget;
#[cfg(target_os = "windows")]
use tao::platform::windows::WindowExtWindows;
use tao::window::{Icon, Window, WindowBuilder};

pub const MIN_WINDOW_WIDTH: u32 = 480;
pub const MAX_WINDOW_WIDTH: u32 = 7680;
pub const MIN_WINDOW_HEIGHT: u32 = 360;
pub const MAX_WINDOW_HEIGHT: u32 = 4320;
pub const MIN_WINDOW_POS: i32 = -16000;
pub const MAX_WINDOW_POS: i32 = 16000;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowGeometry {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub maximized: bool,
}

impl WindowGeometry {
    pub fn clamp(&mut self) {
        self.width = self
            .width
            .map(|w| w.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH));
        self.height = self
            .height
            .map(|h| h.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT));
        self.x = self.x.map(|x| x.clamp(MIN_WINDOW_POS, MAX_WINDOW_POS));
        self.y = self.y.map(|y| y.clamp(MIN_WINDOW_POS, MAX_WINDOW_POS));
    }
}

pub fn is_position_on_any_monitor<T>(
    event_loop: &EventLoopWindowTarget<T>,
    pos: PhysicalPosition<i32>,
) -> bool {
    event_loop.available_monitors().any(|m| {
        let mp = m.position();
        let ms = m.size();
        pos.x >= mp.x - 16
            && pos.x < mp.x + ms.width as i32 - 80
            && pos.y >= mp.y - 16
            && pos.y < mp.y + ms.height as i32 - 60
    })
}

pub fn icon_from_rgba64(bytes: &[u8]) -> Option<Icon> {
    if bytes.len() != 64 * 64 * 4 {
        return None;
    }
    Icon::from_rgba(bytes.to_vec(), 64, 64).ok()
}

#[derive(Debug, Clone)]
pub struct ZeroFlashWindowOptions<'a> {
    pub title: &'a str,
    pub default_size: (u32, u32),
    pub geometry: &'a WindowGeometry,
    pub always_on_top: bool,
    pub icon_rgba64: Option<&'a [u8]>,
}

pub fn build_zero_flash_window<T>(
    event_loop: &EventLoopWindowTarget<T>,
    opts: &ZeroFlashWindowOptions<'_>,
) -> Result<Window, OsError> {
    let mut geom = opts.geometry.clone();
    geom.clamp();

    let def_w = opts
        .default_size
        .0
        .clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH);
    let def_h = opts
        .default_size
        .1
        .clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT);
    let init_w = geom.width.unwrap_or(def_w) as f64;
    let init_h = geom.height.unwrap_or(def_h) as f64;

    let mut builder = WindowBuilder::new()
        .with_visible(false)
        .with_title(opts.title)
        .with_inner_size(LogicalSize::new(init_w, init_h))
        .with_maximized(geom.maximized)
        .with_always_on_top(opts.always_on_top);

    if let (Some(x), Some(y)) = (geom.x, geom.y) {
        let pos = PhysicalPosition::new(x, y);
        if is_position_on_any_monitor(event_loop, pos) {
            builder = builder.with_position(pos);
        }
    }

    if let Some(bytes) = opts.icon_rgba64 {
        if let Some(icon) = icon_from_rgba64(bytes) {
            builder = builder.with_window_icon(Some(icon));
        }
    }

    builder.build(event_loop)
}

pub fn window_hwnd(window: &Window) -> isize {
    #[cfg(target_os = "windows")]
    {
        window.hwnd()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
        0
    }
}

pub fn toggle_always_on_top(window: &Window, current: &mut bool) -> bool {
    *current = !*current;
    window.set_always_on_top(*current);
    *current
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_window_geometry_clamp_bounds() {
        let mut geom = WindowGeometry {
            width: Some(120),
            height: Some(99_999),
            x: Some(-50_000),
            y: Some(50_000),
            maximized: true,
        };
        geom.clamp();
        assert_eq!(geom.width, Some(480));
        assert_eq!(geom.height, Some(4320));
        assert_eq!(geom.x, Some(-16000));
        assert_eq!(geom.y, Some(16000));
        assert!(geom.maximized);

        let mut upper_w_lower_h = WindowGeometry {
            width: Some(100_000),
            height: Some(10),
            x: Some(100),
            y: Some(-200),
            maximized: false,
        };
        upper_w_lower_h.clamp();
        assert_eq!(upper_w_lower_h.width, Some(7680));
        assert_eq!(upper_w_lower_h.height, Some(360));
        assert_eq!(upper_w_lower_h.x, Some(100));
        assert_eq!(upper_w_lower_h.y, Some(-200));
    }

    #[test]
    fn test_icon_from_rgba64_validates_exact_byte_length() {
        assert!(icon_from_rgba64(&[]).is_none());
        assert!(icon_from_rgba64(&vec![0u8; 64 * 64 * 4 - 1]).is_none());
        assert!(icon_from_rgba64(&vec![0u8; 64 * 64 * 4 + 1]).is_none());
        assert!(icon_from_rgba64(&vec![255u8; 64 * 64 * 4]).is_some());
    }
}
