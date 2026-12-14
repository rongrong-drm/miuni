//! Candidate popup renderer.
//!
//! Two backends share the same layout:
//!
//! * a built-in 5x7 bitmap font for ASCII, with no dependencies;
//! * a system TrueType/OpenType/collection font for CJK candidates, loaded by
//!   [`FontRenderer::discover`] so Chinese, Japanese, Korean and other
//!   ideographs render as real glyphs instead of boxes.
//!
//! Both produce the same [`RenderedPopup`] (ARGB8888 pixels), so the Wayland
//! layer does not care which one was used.

pub const COLOR_BACKGROUND: u32 = 0xff20_242c;
pub const COLOR_BORDER: u32 = 0xff3a_404b;
pub const COLOR_SELECTED: u32 = 0xff3b_82f6;
pub const COLOR_TEXT: u32 = 0xfff3_f4f6;

/// Visual parameters of the candidate popup.
///
/// These are the values a configuration file or settings UI would expose.
#[derive(Clone, Copy, Debug)]
pub struct PopupStyle {
    /// Advance width of one bitmap glyph column, in pixels.
    pub char_width: i32,
    /// Row height, in pixels.
    pub line_height: i32,
    /// Maximum popup width, in pixels.
    pub max_width: i32,
    /// Inner padding, in pixels.
    pub padding: i32,
    pub background: u32,
    pub border: u32,
    pub selected: u32,
    pub text: u32,
}

impl Default for PopupStyle {
    fn default() -> Self {
        Self {
            char_width: 12,
            line_height: 22,
            max_width: 640,
            padding: 8,
            background: COLOR_BACKGROUND,
            border: COLOR_BORDER,
            selected: COLOR_SELECTED,
            text: COLOR_TEXT,
        }
    }
}

impl PopupStyle {
    pub const MIN_WIDTH: i32 = 120;
}

/// Which font a candidate row should use.
///
/// The same Unicode code point can have different regional glyph standards.
/// Mixed Chinese/Japanese input therefore needs a per-row font choice: Chinese
/// candidates use a Simplified Chinese face, Japanese candidates a Japanese
/// face, even when the code point is identical.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontRole {
    /// Chinese, and the fallback for Latin and other text.
    #[default]
    Chinese,
    /// Japanese.
    Japanese,
}

pub fn render_candidates(candidates: &[String], selected: usize) -> Option<RenderedPopup> {
    render_candidates_styled(candidates, selected, &PopupStyle::default())
}

#[derive(Clone, Debug)]
pub struct RenderedPopup {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
}

impl RenderedPopup {
    pub fn argb8888_bytes(&self) -> Vec<u8> {
        self.pixels
            .iter()
            .flat_map(|pixel| pixel.to_ne_bytes())
            .collect()
    }
}

pub fn render_candidates_styled(
    candidates: &[String],
    selected: usize,
    style: &PopupStyle,
) -> Option<RenderedPopup> {
    if candidates.is_empty() {
        return None;
    }

    let lines: Vec<String> = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| format!("{}. {}", index + 1, candidate))
        .collect();
    let max_chars = lines
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0);
    let width = (max_chars as i32 * style.char_width + style.padding * 3)
        .clamp(PopupStyle::MIN_WIDTH, style.max_width);
    let line_height = style.line_height;
    let height = lines.len() as i32 * line_height + style.padding * 2;
    let mut pixels = vec![style.background; (width * height) as usize];

    fill_rect(
        &mut pixels,
        width,
        height,
        0,
        0,
        width,
        height,
        style.border,
    );
    fill_rect(
        &mut pixels,
        width,
        height,
        1,
        1,
        width - 2,
        height - 2,
        style.background,
    );

    for (index, line) in lines.iter().enumerate() {
        let y = style.padding + index as i32 * line_height;
        if index == selected {
            fill_rect(
                &mut pixels,
                width,
                height,
                4,
                y - 3,
                width - 8,
                line_height,
                style.selected,
            );
        }

        let max_width_chars = ((width - style.padding * 2) / style.char_width).max(1) as usize;
        let truncated: String = line.chars().take(max_width_chars).collect();
        draw_text(
            &mut pixels,
            width,
            height,
            style.padding,
            y,
            &truncated,
            style.text,
            style.char_width,
        );
    }

    Some(RenderedPopup {
        width,
        height,
        pixels,
    })
}

/// A rasterizing font used for CJK candidate text.
pub struct FontRenderer {
    font: fontdue::Font,
    collection_index: u32,
    path: std::path::PathBuf,
}

impl std::fmt::Debug for FontRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontRenderer")
            .field("path", &self.path)
            .field("collection_index", &self.collection_index)
            .finish_non_exhaustive()
    }
}

/// Fonts shipped with Miuni. `miuni-ui` embeds them so the candidate popup
/// never depends on a system font lookup. Explicit paths and env overrides
/// still win; the system list below is only a fallback.
const BUNDLED_MISANS: &[u8] = include_bytes!("../../../data/fonts/MiSans-Medium.ttf");
const BUNDLED_NOTO_CJK: &[u8] = include_bytes!("../../../data/fonts/NotoSansCJKjp-Regular.otf");
const BUNDLED_MISANS_PATH: &str = "<built-in>/MiSans-Medium.ttf";
const BUNDLED_NOTO_CJK_PATH: &str = "<built-in>/NotoSansCJKjp-Regular.otf";

const CHINESE_FONTS: &[&str] = &[
    "/usr/share/fonts/TTF/MiSans-Medium.ttf",
    "/usr/share/fonts/TTF/MiSans-Regular.ttf",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/wqy-zenhei/wqy-zenhei.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    "/System/Library/Fonts/PingFang.ttc",
];

const JAPANESE_FONTS: &[&str] = &[
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJKjp-Regular.otf",
    "/usr/share/fonts/opentype/noto/NotoSansCJKjp-Regular.otf",
    "/usr/share/fonts/truetype/noto/NotoSansCJKjp-Regular.otf",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Medium.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJKjp-Medium.otf",
];

impl FontRenderer {
    /// Load one font file, preferring the Simplified Chinese face in a `.ttc`.
    pub fn load(path: impl AsRef<std::path::Path>) -> Option<Self> {
        Self::load_preferred(path, &[2, 0, 1, 3, 4, 5])
    }

    /// Load one font file with the face order appropriate for `role`.
    ///
    /// Noto Sans CJK ships one collection with five regional faces. Their order
    /// is JP (0), KR (1), SC (2), TC (3), HK (4); loading SC for Chinese and JP
    /// for Japanese is what makes identical code points look different.
    pub fn load_for(path: impl AsRef<std::path::Path>, role: FontRole) -> Option<Self> {
        let preferred: &[u32] = match role {
            FontRole::Chinese => &[2, 0, 1, 3, 4, 5],
            FontRole::Japanese => &[0, 2, 1, 3, 4, 5],
        };
        Self::load_preferred(path, preferred)
    }

    fn load_preferred(path: impl AsRef<std::path::Path>, preferred: &[u32]) -> Option<Self> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).ok()?;
        let indices: &[u32] = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ttc"))
        {
            preferred
        } else {
            &[0]
        };
        Self::from_bytes(&bytes, indices, path)
    }

    fn from_bytes(
        bytes: &[u8],
        indices: &[u32],
        path: impl AsRef<std::path::Path>,
    ) -> Option<Self> {
        for &collection_index in indices {
            let settings = fontdue::FontSettings {
                collection_index,
                scale: 40.0,
                ..fontdue::FontSettings::default()
            };
            if let Ok(font) = fontdue::Font::from_bytes(bytes, settings) {
                return Some(Self {
                    font,
                    collection_index,
                    path: path.as_ref().to_path_buf(),
                });
            }
        }
        None
    }

    /// Load the font embedded in the binary for `role`.
    ///
    /// Chinese uses MiSans Medium; Japanese uses the bundled Noto Sans CJK JP
    /// single-face OTF.
    pub fn load_bundled(role: FontRole) -> Option<Self> {
        match role {
            FontRole::Chinese => Self::from_bytes(
                BUNDLED_MISANS,
                &[0],
                std::path::Path::new(BUNDLED_MISANS_PATH),
            ),
            FontRole::Japanese => Self::from_bytes(
                BUNDLED_NOTO_CJK,
                &[0],
                std::path::Path::new(BUNDLED_NOTO_CJK_PATH),
            ),
        }
    }

    /// True when this renderer came from the fonts compiled into the binary.
    pub fn is_bundled(&self) -> bool {
        self.path.starts_with("<built-in>")
    }

    /// Try an explicit path, then the role-specific environment variable, then
    /// the font bundled into the binary, then common Linux fonts as a fallback.
    ///
    /// `MIUNI_FONT` remains the Chinese/fallback override; `MIUNI_JA_FONT` is
    /// the Japanese override. Explicit configuration paths win over both.
    pub fn discover_for(explicit: Option<&str>, role: FontRole) -> Option<Self> {
        if let Some(path) = explicit.filter(|path| !path.trim().is_empty()) {
            if let Some(renderer) = Self::load_for(path, role) {
                return Some(renderer);
            }
        }
        let env_names: &[&str] = match role {
            FontRole::Chinese => &["MIUNI_ZH_FONT", "MIUNI_FONT"],
            FontRole::Japanese => &["MIUNI_JA_FONT"],
        };
        for name in env_names {
            if let Ok(path) = std::env::var(name) {
                if let Some(renderer) = Self::load_for(path, role) {
                    return Some(renderer);
                }
            }
        }

        if let Some(renderer) = Self::load_bundled(role) {
            return Some(renderer);
        }

        let candidates = match role {
            FontRole::Chinese => CHINESE_FONTS,
            FontRole::Japanese => JAPANESE_FONTS,
        };
        candidates
            .iter()
            .find_map(|path| Self::load_for(path, role))
    }

    /// Discover the Chinese/fallback font, kept for existing callers.
    pub fn discover(explicit: Option<&str>) -> Option<Self> {
        Self::discover_for(explicit, FontRole::Chinese)
    }

    pub fn collection_index(&self) -> u32 {
        self.collection_index
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    fn advance(&self, ch: char, px: f32) -> f32 {
        self.font.metrics(ch, px).advance_width
    }

    fn text_width(&self, text: &str, px: f32) -> i32 {
        text.chars()
            .map(|ch| self.advance(ch, px))
            .sum::<f32>()
            .ceil() as i32
    }
}

/// Fonts used by one candidate popup.
///
/// Chinese and Japanese each have a preferred face. If one is unavailable the
/// other is used as a fallback, so missing fonts never hide the popup.
#[derive(Debug, Default)]
pub struct FontSet {
    primary: Option<FontRenderer>,
    japanese: Option<FontRenderer>,
}

impl FontSet {
    /// Discover both fonts. Empty paths fall back to auto-detection.
    pub fn discover(chinese_path: Option<&str>, japanese_path: Option<&str>) -> Self {
        Self {
            primary: FontRenderer::discover_for(chinese_path, FontRole::Chinese),
            japanese: FontRenderer::discover_for(japanese_path, FontRole::Japanese),
        }
    }

    /// The Chinese/fallback font, if one was found.
    pub fn primary(&self) -> Option<&FontRenderer> {
        self.primary.as_ref()
    }

    /// The Japanese font, if one was found.
    pub fn japanese(&self) -> Option<&FontRenderer> {
        self.japanese.as_ref()
    }

    /// Resolve a role, falling back to the other font when necessary.
    pub fn renderer(&self, role: FontRole) -> Option<&FontRenderer> {
        match role {
            FontRole::Chinese => self.primary.as_ref().or(self.japanese.as_ref()),
            FontRole::Japanese => self.japanese.as_ref().or(self.primary.as_ref()),
        }
    }
}

/// Render candidates with a real font, for CJK text.
pub fn render_candidates_with_font(
    candidates: &[String],
    selected: usize,
    style: &PopupStyle,
    renderer: &FontRenderer,
) -> Option<RenderedPopup> {
    let renderers = vec![renderer; candidates.len()];
    render_candidates_with_renderers(candidates, &renderers, selected, style)
}

/// Render each candidate with the font for its language.
///
/// `roles` is indexed like `candidates`; missing entries use
/// [`FontRole::Chinese`]. Returns `None` when neither font is available.
pub fn render_candidates_with_font_set(
    candidates: &[String],
    roles: &[FontRole],
    selected: usize,
    style: &PopupStyle,
    fonts: &FontSet,
) -> Option<RenderedPopup> {
    if candidates.is_empty() {
        return None;
    }
    let mut renderers = Vec::with_capacity(candidates.len());
    for index in 0..candidates.len() {
        let role = roles.get(index).copied().unwrap_or_default();
        renderers.push(fonts.renderer(role)?);
    }
    render_candidates_with_renderers(candidates, &renderers, selected, style)
}

fn render_candidates_with_renderers(
    candidates: &[String],
    renderers: &[&FontRenderer],
    selected: usize,
    style: &PopupStyle,
) -> Option<RenderedPopup> {
    if candidates.is_empty() || renderers.len() != candidates.len() {
        return None;
    }

    let lines: Vec<String> = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| format!("{}. {}", index + 1, candidate))
        .collect();
    let px = (style.line_height - 4).max(10) as f32;
    let max_text_width = (style.max_width - style.padding * 2 - 4).max(1);
    let widest = lines
        .iter()
        .zip(renderers)
        .map(|(line, renderer)| renderer.text_width(line, px).min(max_text_width))
        .max()
        .unwrap_or(0);
    let width = (widest + style.padding * 2 + 4).clamp(PopupStyle::MIN_WIDTH, style.max_width);
    let line_height = style.line_height;
    let height = lines.len() as i32 * line_height + style.padding * 2;
    let mut pixels = vec![style.background; (width * height) as usize];

    fill_rect(
        &mut pixels,
        width,
        height,
        0,
        0,
        width,
        height,
        style.border,
    );
    fill_rect(
        &mut pixels,
        width,
        height,
        1,
        1,
        width - 2,
        height - 2,
        style.background,
    );

    // A shared baseline keeps rows aligned when the two fonts have different
    // ascents.
    let ascent = renderers
        .iter()
        .map(|renderer| {
            renderer
                .font
                .horizontal_line_metrics(px)
                .map(|metrics| metrics.ascent)
                .unwrap_or(px * 0.8)
        })
        .fold(0.0_f32, f32::max);

    for (index, line) in lines.iter().enumerate() {
        let renderer = renderers[index];
        let y = style.padding + index as i32 * line_height;
        if index == selected {
            fill_rect(
                &mut pixels,
                width,
                height,
                4,
                y - 3,
                width - 8,
                line_height,
                style.selected,
            );
        }

        let available = width - style.padding * 2;
        let mut text = String::new();
        let mut used = 0;
        for ch in line.chars() {
            let advance = renderer.advance(ch, px).ceil() as i32;
            if used + advance > available && !text.is_empty() {
                break;
            }
            text.push(ch);
            used += advance;
        }

        let baseline = y + ascent.round() as i32;
        let mut pen_x = style.padding;
        for ch in text.chars() {
            let (metrics, bitmap) = renderer.font.rasterize(ch, px);
            let gx = pen_x + metrics.xmin;
            let gy = baseline - metrics.ymin - metrics.height as i32;
            for row in 0..metrics.height {
                for column in 0..metrics.width {
                    let coverage = bitmap[row * metrics.width + column];
                    if coverage != 0 {
                        blend_pixel(
                            &mut pixels,
                            width,
                            height,
                            gx + column as i32,
                            gy + row as i32,
                            style.text,
                            coverage,
                        );
                    }
                }
            }
            pen_x += metrics.advance_width.ceil() as i32;
        }
    }

    Some(RenderedPopup {
        width,
        height,
        pixels,
    })
}

fn blend_pixel(
    pixels: &mut [u32],
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    foreground: u32,
    coverage: u8,
) {
    if x < 0 || y < 0 || x >= width || y >= height {
        return;
    }
    let alpha = coverage as f32 / 255.0 * ((foreground >> 24) & 0xff) as f32 / 255.0;
    let index = (y * width + x) as usize;
    let background = pixels[index];
    let blend = |shift: u32| {
        let fg = ((foreground >> shift) & 0xff) as f32;
        let bg = ((background >> shift) & 0xff) as f32;
        (fg * alpha + bg * (1.0 - alpha)).round() as u32
    };
    pixels[index] = (background & 0xff00_0000) | (blend(16) << 16) | (blend(8) << 8) | blend(0);
}

#[allow(clippy::too_many_arguments)]
fn fill_rect(
    pixels: &mut [u32],
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    rect_width: i32,
    rect_height: i32,
    color: u32,
) {
    let x_end = (x + rect_width).min(width);
    let y_end = (y + rect_height).min(height);
    for py in y.max(0)..y_end {
        for px in x.max(0)..x_end {
            pixels[(py * width + px) as usize] = color;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    pixels: &mut [u32],
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    text: &str,
    color: u32,
    char_width: i32,
) {
    for (index, ch) in text.chars().enumerate() {
        let glyph = glyph(ch);
        let glyph_x = x + index as i32 * char_width;
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..5 {
                if bits & (1 << (4 - column)) != 0 {
                    fill_rect(
                        pixels,
                        width,
                        height,
                        glyph_x + column * 2,
                        y + row as i32 * 2,
                        2,
                        2,
                        color,
                    );
                }
            }
        }
    }
}

fn glyph(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0x0e, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'B' => [0x1e, 0x11, 0x11, 0x1e, 0x11, 0x11, 0x1e],
        'C' => [0x0e, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0e],
        'D' => [0x1e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1e],
        'E' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x1f],
        'F' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x10],
        'G' => [0x0e, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0e],
        'H' => [0x11, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'I' => [0x0e, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0e],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0c],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1f],
        'M' => [0x11, 0x1b, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'P' => [0x1e, 0x11, 0x11, 0x1e, 0x10, 0x10, 0x10],
        'Q' => [0x0e, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0d],
        'R' => [0x1e, 0x11, 0x11, 0x1e, 0x14, 0x12, 0x11],
        'S' => [0x0f, 0x10, 0x10, 0x0e, 0x01, 0x01, 0x1e],
        'T' => [0x1f, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0a, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0a],
        'X' => [0x11, 0x11, 0x0a, 0x04, 0x0a, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0a, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1f],
        '0' => [0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e],
        '1' => [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e],
        '2' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
        '3' => [0x1e, 0x01, 0x01, 0x0e, 0x01, 0x01, 0x1e],
        '4' => [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
        '5' => [0x1f, 0x10, 0x10, 0x1e, 0x01, 0x01, 0x1e],
        '6' => [0x0e, 0x10, 0x10, 0x1e, 0x11, 0x11, 0x0e],
        '7' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
        '9' => [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x01, 0x0e],
        '.' => [0, 0, 0, 0, 0, 0x0c, 0x0c],
        ',' => [0, 0, 0, 0, 0x0c, 0x0c, 0x08],
        ':' => [0, 0x0c, 0x0c, 0, 0x0c, 0x0c, 0],
        ';' => [0, 0x0c, 0x0c, 0, 0x0c, 0x0c, 0x08],
        '-' => [0, 0, 0, 0x1f, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 0x1f],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '\\' => [0x10, 0x08, 0x08, 0x04, 0x02, 0x02, 0x01],
        '\'' => [0x04, 0x04, 0x08, 0, 0, 0, 0],
        '"' => [0x0a, 0x0a, 0x0a, 0, 0, 0, 0],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '+' => [0, 0x04, 0x04, 0x1f, 0x04, 0x04, 0],
        '?' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0, 0x04],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0, 0x04],
        ' ' => [0; 7],
        _ => [0x1f, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1f],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_candidates() {
        let rendered = render_candidates(&["hello".into(), "help".into()], 0).unwrap();
        assert!(rendered.width >= 120);
        assert!(rendered.height >= 60);
        assert!(rendered.pixels.contains(&COLOR_SELECTED));
    }

    #[test]
    fn empty_candidates_have_no_popup() {
        assert!(render_candidates(&[], 0).is_none());
    }

    #[test]
    fn argb_bytes_match_pixel_count() {
        let rendered = render_candidates(&["rust".into()], 0).unwrap();
        assert_eq!(rendered.argb8888_bytes().len(), rendered.pixels.len() * 4);
    }

    #[test]
    fn bundled_fonts_are_the_default() {
        let chinese = FontRenderer::discover_for(None, FontRole::Chinese).expect("bundled MiSans");
        assert!(chinese.is_bundled());
        assert_eq!(chinese.collection_index(), 0);
        assert!(chinese.path().ends_with("MiSans-Medium.ttf"));

        let japanese =
            FontRenderer::discover_for(None, FontRole::Japanese).expect("bundled Noto CJK JP");
        assert!(japanese.is_bundled());
        assert_eq!(japanese.collection_index(), 0, "JP face in the collection");
        assert!(japanese.path().ends_with("NotoSansCJKjp-Regular.otf"));
    }

    #[test]
    fn bundled_fonts_render_regional_glyphs() {
        let fonts = FontSet::discover(None, None);
        assert!(fonts.primary().expect("built-in zh").is_bundled());
        assert!(fonts.japanese().expect("built-in ja").is_bundled());

        let candidates = vec!["直".to_owned()];
        let style = PopupStyle::default();
        let chinese =
            render_candidates_with_font_set(&candidates, &[FontRole::Chinese], 0, &style, &fonts)
                .expect("Chinese render");
        let japanese =
            render_candidates_with_font_set(&candidates, &[FontRole::Japanese], 0, &style, &fonts)
                .expect("Japanese render");
        assert_ne!(chinese.pixels, japanese.pixels);
    }

    #[test]
    fn noto_cjk_collection_loads_when_present() {
        let path = "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc";
        if !std::path::Path::new(path).exists() {
            return;
        }
        let renderer = FontRenderer::load(path).expect("Noto CJK collection");
        assert_eq!(renderer.collection_index(), 2, "simplified Chinese face");

        let japanese = FontRenderer::load_for(path, FontRole::Japanese).expect("Japanese CJK face");
        assert_eq!(japanese.collection_index(), 0, "Japanese face");
    }

    #[test]
    fn font_set_uses_a_face_per_language() {
        let path = "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc";
        if !std::path::Path::new(path).exists() {
            return;
        }
        let fonts = FontSet::discover(Some(path), Some(path));
        assert_eq!(
            fonts.primary().expect("Chinese font").collection_index(),
            2,
            "Chinese uses the SC face"
        );
        assert_eq!(
            fonts.japanese().expect("Japanese font").collection_index(),
            0,
            "Japanese uses the JP face"
        );

        let candidates = vec!["直".to_owned(), "直".to_owned()];
        let roles = [FontRole::Chinese, FontRole::Japanese];
        let rendered =
            render_candidates_with_font_set(&candidates, &roles, 0, &PopupStyle::default(), &fonts)
                .expect("per-language render");
        assert!(rendered.width >= PopupStyle::MIN_WIDTH);
    }

    #[test]
    fn chinese_and_japanese_faces_render_different_glyphs() {
        let path = "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc";
        if !std::path::Path::new(path).exists() {
            return;
        }
        let fonts = FontSet::discover(Some(path), Some(path));
        let style = PopupStyle::default();
        let candidates = vec!["直".to_owned()];
        let chinese =
            render_candidates_with_font_set(&candidates, &[FontRole::Chinese], 0, &style, &fonts)
                .expect("Chinese render");
        let japanese =
            render_candidates_with_font_set(&candidates, &[FontRole::Japanese], 0, &style, &fonts)
                .expect("Japanese render");
        assert_ne!(
            chinese.pixels, japanese.pixels,
            "SC and JP faces should produce different glyphs"
        );
    }

    #[test]
    fn font_set_falls_back_to_the_available_font() {
        let Some(renderer) = FontRenderer::discover(None) else {
            return;
        };
        // Reuse the same file for both explicit paths so the test does not
        // depend on MiSans being installed.
        let path = renderer.path().to_string_lossy().into_owned();
        let fonts = FontSet::discover(Some(&path), Some(&path));
        assert!(fonts.renderer(FontRole::Chinese).is_some());
        assert!(fonts.renderer(FontRole::Japanese).is_some());
    }

    #[test]
    fn font_renderer_draws_cjk_when_a_font_is_available() {
        let Some(renderer) = FontRenderer::discover(None) else {
            // A headless CI image may have no CJK font; the bitmap fallback is
            // still valid, so skip instead of failing.
            return;
        };
        let style = PopupStyle::default();
        let rendered =
            render_candidates_with_font(&["你好".into(), "你好世界".into()], 0, &style, &renderer)
                .expect("rendered");
        let unusual = rendered
            .pixels
            .iter()
            .filter(|pixel| **pixel != style.background && **pixel != style.selected)
            .count();
        assert!(unusual > 50, "expected real glyph pixels, got {unusual}");
    }
}
