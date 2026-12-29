//! The number on the icon of the app in the task bar of Windows: how many tasks wait for the human
//! (`honeypot_view::board::list::badge`), and nothing else. No mark at zero, none on the other
//! systems, none in quiet mode.

use std::time::{Duration, Instant};

use gpui_kit::Window;

use crate::quiet;

/// What the icon says now. One for each window: a window opened again has a new button.
#[derive(Default)]
pub struct Badge {
    said: Option<Say>,
    shown_at: Option<Instant>,
}

#[derive(Clone, PartialEq)]
struct Say {
    /// "3", "9+", and what a screen reader says of it. `None`: no mark.
    mark: Option<(String, String)>,
}

/// Windows forgets the mark when it makes a new button (Explorer that starts again, a window that
/// was hidden) and tells it to the message loop, which belongs to GPUI: put it again now and then.
const AGAIN: Duration = Duration::from_secs(30);

impl Badge {
    /// `waiting`: `None`, no mark. Called at each reading of the data.
    pub fn show(&mut self, waiting: Option<usize>, window: &Window) {
        if quiet::is_on() {
            return;
        }
        let say = Say {
            mark: waiting.map(|waiting| {
                let words = honeypot_view::board::list::badge_words(waiting);
                (honeypot_view::board::list::badge_text(waiting), words)
            }),
        };
        let now = Instant::now();
        if self.is_right(&say, now) {
            return;
        }
        let mark = say.mark.as_ref();
        let mark = mark.map(|(text, words)| (text.as_str(), words.as_str()));
        // Refused: tried again at the next reading.
        self.said = put(window, mark).then_some(say);
        self.shown_at = Some(now);
    }

    fn is_right(&self, say: &Say, now: Instant) -> bool {
        self.said.as_ref() == Some(say)
            && (say.mark.is_none()
                || self
                    .shown_at
                    .is_some_and(|at| now.duration_since(at) < AGAIN))
    }
}

#[cfg(not(windows))]
fn put(_: &Window, _: Option<(&str, &str)>) -> bool {
    true
}

#[cfg(windows)]
fn put(window: &Window, mark: Option<(&str, &str)>) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return false;
    };
    windows_icon::put(handle.hwnd.get(), mark).is_ok()
}

#[cfg(windows)]
mod windows_icon {
    use honeypot_view::palette::{ACCENT, Color, ON_ACCENT};
    use honeypot_view::theme::active;
    use windows::Win32::Foundation::{COLORREF, HWND, RECT};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, DestroyIcon, HICON, ICONINFO,
    };
    use windows::core::{HSTRING, PCWSTR, Result, w};

    /// Windows draws it at 16 px, times the scale of the screen.
    const SIZE: i32 = 32;

    /// `hwnd` is the window of the caller, open during the call.
    pub fn put(hwnd: isize, mark: Option<(&str, &str)>) -> Result<()> {
        let hwnd = HWND(hwnd as _);
        // SAFETY: called on the UI thread, where GPUI started COM. Windows copies the icon and the
        // words before it returns, so the icon is destroyed after.
        unsafe {
            let bar: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
            bar.HrInit()?;
            let Some((text, words)) = mark else {
                return bar.SetOverlayIcon(hwnd, HICON::default(), PCWSTR::null());
            };
            let icon = icon(&pixels(text)?)?;
            let done = bar.SetOverlayIcon(hwnd, icon, &HSTRING::from(words));
            let _ = DestroyIcon(icon);
            done
        }
    }

    /// The disc and its text, `0xAARRGGBB`, line after line from the top.
    pub fn pixels(text: &str) -> Result<Vec<u32>> {
        let written = written(text)?;
        let (disc, ink) = (hex(ACCENT), hex(ON_ACCENT));
        let radius = SIZE as f32 / 2.;
        let pixels = written.iter().enumerate().map(|(at, written)| {
            let at = at as i32;
            let (x, y) = ((at % SIZE) as f32 + 0.5, (at / SIZE) as f32 + 0.5);
            let inside = (radius - (x - radius).hypot(y - radius) + 0.5).clamp(0., 1.);
            // White on black: how much of the pixel the text covers.
            let cover = (written & 0xFF) as f32 / 255.;
            let mixed = [16, 8, 0].into_iter().fold(0, |color, shift| {
                let part = |hex: u32| ((hex >> shift) & 0xFF) as f32;
                let mix = part(disc) + (part(ink) - part(disc)) * cover;
                color | (mix.round() as u32) << shift
            });
            ((inside * 255.).round() as u32) << 24 | mixed
        });
        Ok(pixels.collect())
    }

    fn hex(color: Color) -> u32 {
        active().color(color)
    }

    /// The text in white on black, in the middle of the square.
    fn written(text: &str) -> Result<Vec<u32>> {
        let count = (SIZE * SIZE) as usize;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                // From the top.
                biHeight: -SIZE,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let height = if text.chars().count() > 1 { -20 } else { -26 };
        let mut letters: Vec<u16> = text.encode_utf16().collect();
        let mut square = RECT {
            left: 0,
            top: 0,
            right: SIZE,
            bottom: SIZE,
        };
        // SAFETY: Windows makes a bitmap of SIZE x SIZE pixels of 4 bytes, all zero, and gives its
        // address; it is read before the bitmap is destroyed, and everything made here is freed.
        unsafe {
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let font = CreateFontW(
                height,
                0,
                0,
                0,
                FW_BOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let old_bitmap = SelectObject(dc, bitmap.into());
            let old_font = SelectObject(dc, font.into());
            SetTextColor(dc, COLORREF(0x00FF_FFFF));
            SetBkMode(dc, TRANSPARENT);
            let middle = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
            DrawTextW(dc, &mut letters, &mut square, middle);
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(bits.cast::<u32>(), count).to_vec();
            SelectObject(dc, old_font);
            SelectObject(dc, old_bitmap);
            let _ = DeleteObject(font.into());
            let _ = DeleteDC(dc);
            let _ = DeleteObject(bitmap.into());
            Ok(pixels)
        }
    }

    fn icon(pixels: &[u32]) -> Result<HICON> {
        // The mask is not read when the colors carry their own transparency, but it must exist.
        let mask = vec![0u8; (SIZE * SIZE / 8) as usize];
        // SAFETY: both bitmaps copy their pixels, of the size they are given, and the icon copies
        // the bitmaps.
        unsafe {
            let color = CreateBitmap(SIZE, SIZE, 1, 32, Some(pixels.as_ptr().cast()));
            let mask = CreateBitmap(SIZE, SIZE, 1, 1, Some(mask.as_ptr().cast()));
            let icon = CreateIconIndirect(&ICONINFO {
                fIcon: true.into(),
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask,
                hbmColor: color,
            });
            let _ = DeleteObject(color.into());
            let _ = DeleteObject(mask.into());
            icon
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_mark_is_a_disc_with_its_number() {
            for text in ["3", "9+"] {
                let pixels = pixels(text).unwrap();
                assert_eq!(pixels.len(), 32 * 32);
                assert_eq!(pixels[0] >> 24, 0, "the corners are see-through");
                assert_eq!(pixels[32 * 16 + 2], 0xFF00_0000 | hex(ACCENT), "the disc");
                let ink = 0xFF00_0000 | hex(ON_ACCENT);
                assert!(pixels.contains(&ink), "the number of {text}");
                let icon = icon(&pixels).unwrap();
                // SAFETY: the icon was just made and is used nowhere else.
                unsafe { DestroyIcon(icon) }.unwrap();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_that_is_right_is_put_again_only_now_and_then() {
        let say = |text: &str| Say {
            mark: Some((text.to_owned(), String::new())),
        };
        let now = Instant::now();
        assert!(!Badge::default().is_right(&say("3"), now));
        let badge = Badge {
            said: Some(say("3")),
            shown_at: Some(now),
        };
        assert!((0..120).all(|i| badge.is_right(&say("3"), now + Duration::from_millis(i * 250))));
        assert!(!badge.is_right(&say("4"), now), "the number changed");
        assert!(
            !badge.is_right(&say("3"), now + AGAIN),
            "Windows may have forgotten it"
        );
        let none = Badge {
            said: Some(Say { mark: None }),
            shown_at: Some(now),
        };
        assert!(none.is_right(&Say { mark: None }, now + AGAIN * 2));
    }
}
