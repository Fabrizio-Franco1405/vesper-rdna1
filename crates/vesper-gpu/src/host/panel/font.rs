//! Embedded Montserrat TrueType font engine (Windows GDI `AddFontMemResourceEx` +
//! 2× supersampled `GetGlyphOutlineW` glyph cache) with 5×7 bitmap fallback.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, AddFontMemResourceEx, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateFontW, DEFAULT_CHARSET,
    DEFAULT_PITCH, FF_DONTCARE, FIXED, FW_BOLD, FW_REGULAR, GDI_ERROR, GGO_GRAY8_BITMAP, GLYPHMETRICS,
    GetGlyphOutlineW, GetTextMetricsW, HDC, HFONT, MAT2, OUT_TT_ONLY_PRECIS, SelectObject, TEXTMETRICW,
};
use windows::core::PCWSTR;

use super::draw2d::Canvas;

static FONT_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Montserrat-Regular.ttf");
static FONT_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Montserrat-Medium.ttf");
static FONT_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Montserrat-SemiBold.ttf");
static FONT_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Montserrat-Bold.ttf");

/// Montserrat weight roles for the Vesper UI typography scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Weight {
    Regular,
    Medium,
    SemiBold,
    Bold,
}

impl Weight {
    fn gdi_family_and_weight(self) -> (&'static str, i32) {
        match self {
            Weight::Regular => ("Montserrat", FW_REGULAR.0 as i32),
            Weight::Medium => ("Montserrat Medium", FW_REGULAR.0 as i32),
            Weight::SemiBold => ("Montserrat SemiBold", FW_REGULAR.0 as i32),
            Weight::Bold => ("Montserrat", FW_BOLD.0 as i32),
        }
    }
}

struct CachedGlyph {
    w: u32,
    h: u32,
    /// Horizontal offset from pen x to left edge of bitmap.
    bearing_x: i32,
    /// Vertical offset from baseline upward to top edge of bitmap.
    bearing_y: i32,
    /// Horizontal pen advance in logical pixels.
    advance: f32,
    /// Coverage alpha 0..=255, row-major `w * h`.
    alpha: Vec<u8>,
}

struct FaceMetrics {
    hfont: isize,
    ascent: i32,
    cap_height: f32,
    digit_adv: f32,
}

struct FontEngine {
    hdc: isize,
    faces: HashMap<(Weight, u16), FaceMetrics>,
    glyphs: HashMap<(Weight, u16, char), CachedGlyph>,
}

// SAFETY: `FontEngine` is only accessed through its `Mutex`, and GDI memory DCs
// and HFONT handles are safe to use across threads when externally synchronized.
unsafe impl Send for FontEngine {}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn identity_mat2() -> MAT2 {
    MAT2 {
        eM11: FIXED { fract: 0, value: 1 },
        eM12: FIXED { fract: 0, value: 0 },
        eM21: FIXED { fract: 0, value: 0 },
        eM22: FIXED { fract: 0, value: 1 },
    }
}

impl FontEngine {
    fn init() -> Option<Self> {
        // Register all 4 embedded Montserrat weights privately in this process.
        for bytes in [FONT_REGULAR, FONT_MEDIUM, FONT_SEMIBOLD, FONT_BOLD] {
            let count = 0u32;
            // SAFETY: static TTF slice lives for `'static`; GDI copies font data internally.
            unsafe {
                AddFontMemResourceEx(bytes.as_ptr().cast(), bytes.len() as u32, None, &count);
            }
        }
        // SAFETY: creating an offscreen memory DC compatible with the screen.
        let hdc = unsafe { CreateCompatibleDC(None) };
        if hdc.is_invalid() {
            return None;
        }
        Some(Self {
            hdc: hdc.0 as isize,
            faces: HashMap::new(),
            glyphs: HashMap::new(),
        })
    }

    fn ensure_face(&mut self, weight: Weight, size_px: u16) -> Option<(HFONT, i32, f32, f32)> {
        if let Some(m) = self.faces.get(&(weight, size_px)) {
            return Some((HFONT(m.hfont as *mut _), m.ascent, m.cap_height, m.digit_adv));
        }
        // Rasterize at 2× supersampled size so curves and diagonals stay silky-smooth.
        let ss_h = -i32::from(size_px.max(6)) * 2;
        let (family, gdi_weight) = weight.gdi_family_and_weight();
        let face_w = to_wide_null(family);
        // SAFETY: valid font creation parameters with null-terminated family name.
        let hfont = unsafe {
            CreateFontW(
                ss_h,
                0,
                0,
                0,
                gdi_weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_TT_ONLY_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                PCWSTR(face_w.as_ptr()),
            )
        };
        if hfont.is_invalid() {
            return None;
        }
        let hdc = HDC(self.hdc as *mut _);
        let mut tm = TEXTMETRICW::default();
        // SAFETY: valid DC and HFONT selected for metric query.
        unsafe {
            SelectObject(hdc, hfont.into());
            let _ = GetTextMetricsW(hdc, &mut tm);
        }
        let ascent = ((tm.tmAscent + 1) / 2).max(1);
        let mat = identity_mat2();
        // Measure actual capital 'H' height for exact mathematical vertical centering.
        let mut h_gm = GLYPHMETRICS::default();
        // SAFETY: metric-only GetGlyphOutlineW call for 'H'.
        let h_res = unsafe { GetGlyphOutlineW(hdc, 'H' as u32, GGO_GRAY8_BITMAP, &mut h_gm, 0, None, &mat) };
        let cap_height = if h_res != GDI_ERROR as u32 && h_gm.gmptGlyphOrigin.y > 0 {
            h_gm.gmptGlyphOrigin.y as f32 * 0.5
        } else {
            f32::from(size_px) * 0.72
        };
        // Compute max advance of digits 0..=9 for jitter-free tabular telemetry figures.
        let mut max_digit = 0.0f32;
        for ch in '0'..='9' {
            let mut gm = GLYPHMETRICS::default();
            // SAFETY: metric-only GetGlyphOutlineW call (null buffer, size 0).
            let r = unsafe { GetGlyphOutlineW(hdc, ch as u32, GGO_GRAY8_BITMAP, &mut gm, 0, None, &mat) };
            if r != GDI_ERROR as u32 {
                max_digit = max_digit.max(gm.gmCellIncX as f32 * 0.5);
            }
        }
        if max_digit < 1.0 {
            max_digit = f32::from(size_px) * 0.6;
        }
        self.faces.insert(
            (weight, size_px),
            FaceMetrics {
                hfont: hfont.0 as isize,
                ascent,
                cap_height,
                digit_adv: max_digit.ceil(),
            },
        );
        Some((hfont, ascent, cap_height, max_digit.ceil()))
    }

    fn get_glyph(&mut self, weight: Weight, size_px: u16, ch: char) -> Option<&CachedGlyph> {
        let key = (weight, size_px, ch);
        if self.glyphs.contains_key(&key) {
            return self.glyphs.get(&key);
        }
        let (hfont, _, _, _) = self.ensure_face(weight, size_px)?;
        let hdc = HDC(self.hdc as *mut _);
        let mat = identity_mat2();
        let mut gm = GLYPHMETRICS::default();
        // SAFETY: select cached font and query glyph bitmap byte size.
        let needed = unsafe {
            SelectObject(hdc, hfont.into());
            GetGlyphOutlineW(hdc, ch as u32, GGO_GRAY8_BITMAP, &mut gm, 0, None, &mat)
        };
        if needed == GDI_ERROR as u32 {
            return None;
        }
        let advance = gm.gmCellIncX as f32 * 0.5;
        if needed == 0 || gm.gmBlackBoxX == 0 || gm.gmBlackBoxY == 0 {
            self.glyphs.insert(
                key,
                CachedGlyph {
                    w: 0,
                    h: 0,
                    bearing_x: 0,
                    bearing_y: 0,
                    advance,
                    alpha: Vec::new(),
                },
            );
            return self.glyphs.get(&key);
        }
        let mut raw = vec![0u8; needed as usize];
        // SAFETY: `raw` is sized to `needed` bytes returned by the prior size query.
        let res = unsafe {
            GetGlyphOutlineW(
                hdc,
                ch as u32,
                GGO_GRAY8_BITMAP,
                &mut gm,
                needed,
                Some(raw.as_mut_ptr().cast()),
                &mat,
            )
        };
        if res == GDI_ERROR as u32 {
            return None;
        }
        let src_w = gm.gmBlackBoxX as usize;
        let src_h = gm.gmBlackBoxY as usize;
        let stride = (src_w + 3) & !3;

        // 2×2 box downsample from supersampled 0..=64 grayscale to crisp 0..=255 alpha.
        let pad_x = (gm.gmptGlyphOrigin.x.rem_euclid(2)) as usize;
        let bx_2x = gm.gmptGlyphOrigin.x - pad_x as i32;
        let pad_top = (2 - gm.gmptGlyphOrigin.y.rem_euclid(2)) % 2;
        let by_2x = gm.gmptGlyphOrigin.y + pad_top;
        let dst_w = (src_w + pad_x).div_ceil(2);
        let dst_h = (src_h + pad_top as usize).div_ceil(2);
        let mut alpha = vec![0u8; dst_w * dst_h];

        for dy in 0..dst_h {
            for dx in 0..dst_w {
                let mut sum = 0u32;
                for sy_off in 0..2 {
                    let sy = (dy * 2 + sy_off) as isize - pad_top as isize;
                    if sy < 0 || sy >= src_h as isize {
                        continue;
                    }
                    let row = sy as usize * stride;
                    for sx_off in 0..2 {
                        let sx = (dx * 2 + sx_off) as isize - pad_x as isize;
                        if sx >= 0 && sx < src_w as isize {
                            let idx = row + sx as usize;
                            if idx < raw.len() {
                                sum += u32::from(raw[idx].min(64));
                            }
                        }
                    }
                }
                // `sum` is in 0..=256; apply gentle stem boost for crisp dark-UI legibility.
                let lin = (sum as f32 / 256.0).clamp(0.0, 1.0);
                let boosted = lin.powf(0.86);
                alpha[dy * dst_w + dx] = (boosted * 255.0).round() as u8;
            }
        }

        self.glyphs.insert(
            key,
            CachedGlyph {
                w: dst_w as u32,
                h: dst_h as u32,
                bearing_x: bx_2x / 2,
                bearing_y: by_2x / 2,
                advance,
                alpha,
            },
        );
        self.glyphs.get(&key)
    }
}

fn engine() -> Option<&'static Mutex<FontEngine>> {
    static ENGINE: OnceLock<Option<Mutex<FontEngine>>> = OnceLock::new();
    ENGINE.get_or_init(|| FontEngine::init().map(Mutex::new)).as_ref()
}

/// Measure width in logical pixels for a Montserrat string.
#[allow(dead_code)]
pub(super) fn measure(weight: Weight, size_px: u16, tracking: f32, tabular: bool, text: &str) -> f32 {
    let Some(lock) = engine() else {
        return text_width(text, 1) as f32;
    };
    let Ok(mut eng) = lock.lock() else {
        return text_width(text, 1) as f32;
    };
    let Some((_, _, _, digit_adv)) = eng.ensure_face(weight, size_px) else {
        return text_width(text, 1) as f32;
    };
    let mut pen = 0.0f32;
    let mut first = true;
    for ch in text.chars() {
        if !first {
            pen += tracking;
        }
        first = false;
        if tabular && ch.is_ascii_digit() {
            pen += digit_adv;
        } else if let Some(g) = eng.get_glyph(weight, size_px, ch) {
            pen += g.advance;
        }
    }
    pen
}

/// Draw anti-aliased Montserrat text aligned by exact vertical optical center (`center_y`),
/// using the measured cap-height of `'H'` so mixed font sizes on the same row align perfectly.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_text_mid(
    c: &mut Canvas,
    x: f32,
    center_y: f32,
    weight: Weight,
    size_px: u16,
    tracking: f32,
    tabular: bool,
    color: [u8; 3],
    alpha: f32,
    text: &str,
) -> f32 {
    if alpha <= 0.002 || text.is_empty() {
        return x;
    }
    let Some(lock) = engine() else {
        return c.text(x.round() as u32, (center_y - 3.5).max(0.0).round() as u32, 1, color, text) as f32;
    };
    let Ok(mut eng) = lock.lock() else {
        return c.text(x.round() as u32, (center_y - 3.5).max(0.0).round() as u32, 1, color, text) as f32;
    };
    let Some((_, _, cap_h, digit_adv)) = eng.ensure_face(weight, size_px) else {
        return c.text(x.round() as u32, (center_y - 3.5).max(0.0).round() as u32, 1, color, text) as f32;
    };
    let baseline = center_y + cap_h * 0.5;
    draw_text_at_baseline(c, &mut eng, x, baseline, weight, size_px, tracking, tabular, digit_adv, color, alpha, text)
}

#[allow(clippy::too_many_arguments)]
fn draw_text_at_baseline(
    c: &mut Canvas,
    eng: &mut FontEngine,
    x: f32,
    baseline: f32,
    weight: Weight,
    size_px: u16,
    tracking: f32,
    tabular: bool,
    digit_adv: f32,
    color: [u8; 3],
    alpha: f32,
    text: &str,
) -> f32 {
    let mut pen = x;
    let mut first = true;
    for ch in text.chars() {
        if !first {
            pen += tracking;
        }
        first = false;
        let Some(g) = eng.get_glyph(weight, size_px, ch) else {
            continue;
        };
        let (cell_adv, x_center_off) = if tabular && ch.is_ascii_digit() {
            (digit_adv, (digit_adv - g.advance) * 0.5)
        } else {
            (g.advance, 0.0)
        };
        if g.w > 0 && g.h > 0 {
            let gx0 = (pen + x_center_off).round() as i32 + g.bearing_x;
            let gy0 = baseline.round() as i32 - g.bearing_y;
            let gw = g.w as usize;
            let gh = g.h as usize;
            for row in 0..gh {
                let py = gy0 + row as i32;
                if py < 0 || py >= c.h as i32 {
                    continue;
                }
                let row_off = row * gw;
                for col in 0..gw {
                    let cov = g.alpha[row_off + col];
                    if cov == 0 {
                        continue;
                    }
                    let px = gx0 + col as i32;
                    let a = (f32::from(cov) / 255.0) * alpha;
                    c.blend_px(px, py, color, a);
                }
            }
        }
        pen += cell_adv;
    }
    pen
}

// ---------------------------------------------------------------------------
// Legacy 5×7 printable ASCII bitmap fallback (also exercised by unit tests)
// ---------------------------------------------------------------------------

pub(super) const GLYPH: (u32, u32) = (5, 7);

/// Seven rows of five dots, the leftmost the highest bit.
#[rustfmt::skip]
pub(super) const fn glyph(c: u8) -> [u8; 7] {
    match c {
        b'0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        b'1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        b'2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        b'3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        b'4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        b'5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        b'6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        b'7' => [0b11111, 0b00001, 0b00010, 0b00010, 0b00100, 0b00100, 0b00100],
        b'8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        b'9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        b'A' => [0b00100, 0b01010, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001],
        b'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        b'C' => [0b01111, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b01111],
        b'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        b'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        b'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        b'G' => [0b01111, 0b10000, 0b10000, 0b10011, 0b10001, 0b10001, 0b01111],
        b'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        b'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        b'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100],
        b'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        b'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        b'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        b'N' => [0b10001, 0b11001, 0b11001, 0b10101, 0b10011, 0b10011, 0b10001],
        b'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        b'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        b'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        b'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        b'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        b'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        b'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        b'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        b'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        b'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        b'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        b'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        b'a' => [0b00000, 0b00000, 0b01110, 0b00001, 0b01111, 0b10001, 0b01111],
        b'b' => [0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b11110],
        b'c' => [0b00000, 0b00000, 0b01110, 0b10000, 0b10000, 0b10000, 0b01110],
        b'd' => [0b00001, 0b00001, 0b01111, 0b10001, 0b10001, 0b10001, 0b01111],
        b'e' => [0b00000, 0b00000, 0b01110, 0b10001, 0b11111, 0b10000, 0b01110],
        b'f' => [0b00110, 0b01001, 0b01000, 0b11100, 0b01000, 0b01000, 0b01000],
        b'g' => [0b00000, 0b00000, 0b01111, 0b10001, 0b01111, 0b00001, 0b01110],
        b'h' => [0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001],
        b'i' => [0b00100, 0b00000, 0b01100, 0b00100, 0b00100, 0b00100, 0b01110],
        b'j' => [0b00010, 0b00000, 0b00110, 0b00010, 0b00010, 0b10010, 0b01100],
        b'k' => [0b10000, 0b10000, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010],
        b'l' => [0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        b'm' => [0b00000, 0b00000, 0b11010, 0b10101, 0b10101, 0b10001, 0b10001],
        b'n' => [0b00000, 0b00000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001],
        b'o' => [0b00000, 0b00000, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110],
        b'p' => [0b00000, 0b00000, 0b11110, 0b10001, 0b11110, 0b10000, 0b10000],
        b'q' => [0b00000, 0b00000, 0b01111, 0b10001, 0b01111, 0b00001, 0b00001],
        b'r' => [0b00000, 0b00000, 0b10110, 0b11001, 0b10000, 0b10000, 0b10000],
        b's' => [0b00000, 0b00000, 0b01111, 0b10000, 0b01110, 0b00001, 0b11110],
        b't' => [0b01000, 0b01000, 0b11100, 0b01000, 0b01000, 0b01001, 0b00110],
        b'u' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b10011, 0b01101],
        b'v' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        b'w' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10101, 0b10101, 0b01010],
        b'x' => [0b00000, 0b00000, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001],
        b'y' => [0b00000, 0b00000, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110],
        b'z' => [0b00000, 0b00000, 0b11111, 0b00010, 0b00100, 0b01000, 0b11111],
        b'&' => [0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101],
        b'.' => [0, 0, 0, 0, 0, 0b01100, 0b01100],
        b',' => [0, 0, 0, 0, 0b00110, 0b00100, 0b01000],
        b'/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        b'-' => [0, 0, 0, 0b11111, 0, 0, 0],
        b'+' => [0, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0],
        b'|' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        b'%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
        b':' => [0, 0b00100, 0b00100, 0, 0b00100, 0b00100, 0],
        b'(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        b')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        b'[' => [0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110],
        b']' => [0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110],
        b'~' => [0b00000, 0b01101, 0b10010, 0b00000, 0b00000, 0b00000, 0b00000],
        b'!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        b'<' => [0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010],
        b'>' => [0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000],
        b'=' => [0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000],
        b'_' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111],
        b'*' => [0b00000, 0b10101, 0b01110, 0b11111, 0b01110, 0b10101, 0b00000],
        b' ' => [0; 7],
        _ => [0b11111, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11111],
    }
}

/// Width in logical pixels for a fallback 5×7 bitmap string.
pub(super) fn text_width(text: &str, px: u32) -> u32 {
    let n = text.len() as u32;
    if n == 0 {
        0
    } else {
        n * (GLYPH.0 + 1) * px - px
    }
}
