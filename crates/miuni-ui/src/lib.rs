//! Candidate popup renderer.
//!
//! The popup is drawn as a Material 3 surface: a rounded, anti-aliased panel
//! in the theme's `surface-container` colour, a tonal pill behind the selected
//! row and `on-surface` typography. The light palette accents the selection
//! with `#66CCFF`. [`ColorScheme::detect`] follows the desktop's light/dark
//! preference and [`PopupPalette::material`] exposes the colour roles.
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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

pub const COLOR_BACKGROUND: u32 = 0xfff5_fafd;
pub const COLOR_BORDER: u32 = 0xffc3_dbe8;
pub const COLOR_SELECTED: u32 = 0xff66_ccff;
pub const COLOR_TEXT: u32 = 0xff0b_1a22;

/// Material 3 colour roles for the two appearance modes.
///
/// Light mode uses Miuni's `#66CCFF` accent for the selected pill and cool
/// surface/typography tones that match it. Dark mode keeps the baseline
/// Material 3 dark surface tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupPalette {
    pub background: u32,
    pub border: u32,
    pub selected: u32,
    pub selected_text: u32,
    pub text: u32,
    pub number: u32,
}

impl PopupPalette {
    pub fn material(scheme: ColorScheme) -> Self {
        match scheme {
            ColorScheme::Light => Self {
                background: COLOR_BACKGROUND,
                border: COLOR_BORDER,
                selected: COLOR_SELECTED,
                selected_text: 0xff00_344a,
                text: COLOR_TEXT,
                number: 0xff4a_5f6b,
            },
            ColorScheme::Dark => Self {
                background: 0xff21_1f26,
                border: 0xff49_454f,
                selected: 0xff4a_4458,
                selected_text: 0xffe8_def8,
                text: 0xffe6_e1e5,
                number: 0xffca_c4d0,
            },
        }
    }
}

/// Which Material 3 appearance the popup should use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorScheme {
    Light,
    Dark,
}

impl ColorScheme {
    /// Parse a forced scheme name, as used by `popup.theme`.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    /// Follow the desktop appearance.
    ///
    /// The order is deliberate: environment overrides, then the GNOME
    /// `color-scheme` setting, then the GTK `settings.ini` preference, then the
    /// freedesktop portal. The first conclusive answer wins; when nothing is
    /// readable the Material light palette is used.
    pub fn detect() -> Self {
        if let Ok(value) = std::env::var("MIUNI_POPUP_THEME") {
            if let Some(scheme) = Self::parse(&value) {
                return scheme;
            }
        }
        if let Ok(theme) = std::env::var("GTK_THEME") {
            let theme = theme.to_ascii_lowercase();
            if theme.contains("dark") {
                return Self::Dark;
            }
            if theme.contains("light") {
                return Self::Light;
            }
        }
        Self::gsettings()
            .or_else(Self::gtk_settings_ini)
            .or_else(Self::portal)
            .unwrap_or(Self::Light)
    }

    fn gsettings() -> Option<Self> {
        let (success, text) = command_output(
            "gsettings",
            &["get", "org.gnome.desktop.interface", "color-scheme"],
        )?;
        if !success {
            return None;
        }
        if text.contains("prefer-dark") {
            Some(Self::Dark)
        } else if text.contains("prefer-light") {
            Some(Self::Light)
        } else {
            None
        }
    }

    fn gtk_settings_ini() -> Option<Self> {
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
            })?;
        for version in ["gtk-4.0", "gtk-3.0"] {
            let path = config_home.join(version).join("settings.ini");
            let Ok(text) = std::fs::read_to_string(path) else {
                continue;
            };
            for line in text.lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                if key.trim() != "gtk-application-prefer-dark-theme" {
                    continue;
                }
                match value.trim().to_ascii_lowercase().as_str() {
                    "1" | "true" => return Some(Self::Dark),
                    "0" | "false" => return Some(Self::Light),
                    _ => {}
                }
            }
        }
        None
    }

    fn portal() -> Option<Self> {
        let (success, text) = command_output(
            "gdbus",
            &[
                "call",
                "--session",
                "--dest",
                "org.freedesktop.portal.Desktop",
                "--object-path",
                "/org/freedesktop/portal/desktop",
                "--method",
                "org.freedesktop.portal.Settings.Read",
                "org.freedesktop.appearance",
                "color-scheme",
            ],
        )?;
        if !success {
            return None;
        }
        if text.contains("uint32 1") {
            Some(Self::Dark)
        } else if text.contains("uint32 2") {
            Some(Self::Light)
        } else {
            None
        }
    }
}

/// Run a short-lived command and return `(success, stdout)`.
///
/// Detection happens on the UI thread when a text field is activated, so a
/// stuck D-Bus or dconf daemon must not freeze the input method: the child is
/// killed after [`THEME_COMMAND_TIMEOUT`].
fn command_output(program: &str, args: &[&str]) -> Option<(bool, String)> {
    use std::io::Read as _;
    use std::process::Stdio;

    let mut child = std::process::Command::new(program)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(status) => {
                let mut text = String::new();
                if let Some(mut stdout) = child.stdout.take() {
                    let _ = stdout.read_to_string(&mut text);
                }
                return Some((status.success(), text));
            }
            None if started.elapsed() > THEME_COMMAND_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
}

const THEME_COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(200);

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
    /// Corner radius of the panel and the selected row, in pixels.
    pub corner_radius: i32,
    /// Font size in buffer pixels.
    pub font_px: i32,
    /// Buffer pixels per logical pixel (1 for a standard display).
    pub scale: i32,
    pub background: u32,
    pub border: u32,
    pub selected: u32,
    pub selected_text: u32,
    pub text: u32,
    pub number: u32,
}

impl Default for PopupStyle {
    fn default() -> Self {
        let palette = PopupPalette::material(ColorScheme::Light);
        Self {
            char_width: 12,
            line_height: 22,
            max_width: 640,
            padding: 8,
            corner_radius: 16,
            font_px: 18,
            scale: 1,
            background: palette.background,
            border: palette.border,
            selected: palette.selected,
            selected_text: palette.selected_text,
            text: palette.text,
            number: palette.number,
        }
    }
}

impl PopupStyle {
    pub const MIN_WIDTH: i32 = 120;

    /// Minimum width in buffer pixels for this scale.
    pub fn min_width(&self) -> i32 {
        Self::MIN_WIDTH.saturating_mul(self.scale.max(1))
    }

    /// Resize the geometry for a HiDPI buffer.
    ///
    /// The returned style is used to rasterize a buffer that is later
    /// presented with `wl_surface.set_buffer_scale(scale)`, so the logical size
    /// stays the same while glyphs are rendered at the display's native
    /// resolution.
    pub fn scaled(&self, scale: i32) -> Self {
        let scale = scale.max(1);
        Self {
            char_width: self.char_width.saturating_mul(scale),
            line_height: self.line_height.saturating_mul(scale),
            max_width: self.max_width.saturating_mul(scale),
            padding: self.padding.saturating_mul(scale),
            corner_radius: self.corner_radius.saturating_mul(scale),
            font_px: self.font_px.saturating_mul(scale),
            scale,
            ..*self
        }
    }

    /// Resize the geometry for a fractional HiDPI buffer.
    ///
    /// Used by the X11/XWayland candidate window, whose pixel size follows the
    /// XWayland output scale (for example 1.5 on a 150% display). X11 has no
    /// `buffer_scale`, so the rendered metrics themselves are rounded to the
    /// nearest physical pixel.
    pub fn scaled_by(&self, factor: f64) -> Self {
        let factor = if factor.is_finite() && factor >= 1.0 {
            factor.min(8.0)
        } else {
            1.0
        };
        let metric = |value: i32| -> i32 { ((value as f64 * factor).round() as i32).max(1) };
        Self {
            char_width: metric(self.char_width),
            line_height: metric(self.line_height),
            max_width: metric(self.max_width),
            padding: ((self.padding as f64 * factor).round() as i32).max(0),
            corner_radius: ((self.corner_radius as f64 * factor).round() as i32).max(0),
            font_px: metric(self.font_px),
            scale: ((self.scale as f64 * factor).round() as i32).max(1),
            ..*self
        }
    }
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
    render_candidates_styled_with_preedit(None, candidates, selected, style)
}

/// Bitmap-font fallback with an optional preedit line above the candidates.
/// The preedit row is unnumbered and never selected.
pub fn render_candidates_styled_with_preedit(
    preedit: Option<&str>,
    candidates: &[String],
    selected: usize,
    style: &PopupStyle,
) -> Option<RenderedPopup> {
    if candidates.is_empty() {
        return None;
    }

    let preedit = preedit.filter(|text| !text.is_empty());
    let preedit_rows = usize::from(preedit.is_some());
    let mut lines: Vec<String> = Vec::with_capacity(candidates.len() + preedit_rows);
    if let Some(preedit) = preedit {
        lines.push(preedit.to_owned());
    }
    lines.extend(
        candidates
            .iter()
            .enumerate()
            .map(|(index, candidate)| format!("{}. {}", index + 1, candidate)),
    );
    let max_chars = lines
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0);
    let width = (max_chars as i32 * style.char_width + style.padding * 3)
        .clamp(style.min_width(), style.max_width);
    let line_height = style.line_height;
    let height = lines.len() as i32 * line_height + style.padding * 2;
    let mut pixels = vec![0u32; (width * height) as usize];

    paint_panel(&mut pixels, width, height, style);

    for (line_index, line) in lines.iter().enumerate() {
        let y = style.padding + line_index as i32 * line_height;
        let candidate_index = line_index.checked_sub(preedit_rows);
        let selected_row = candidate_index == Some(selected);
        if selected_row {
            paint_selection(&mut pixels, width, height, y, style);
        }

        let max_width_chars = ((width - style.padding * 2) / style.char_width).max(1) as usize;
        let truncated: String = line.chars().take(max_width_chars).collect();
        let (prefix, candidate) = match candidate_index {
            Some(index) => split_line(&truncated, index),
            None => ("", truncated.as_str()),
        };
        let (prefix_color, text_color) = row_colors(selected_row, style);
        let mut pen_x = style.padding;
        draw_bitmap_text(
            &mut pixels,
            width,
            height,
            pen_x,
            y,
            prefix,
            prefix_color,
            style.char_width,
            style.scale,
        );
        pen_x += prefix.chars().count() as i32 * style.char_width;
        draw_bitmap_text(
            &mut pixels,
            width,
            height,
            pen_x,
            y,
            candidate,
            text_color,
            style.char_width,
            style.scale,
        );
    }

    Some(RenderedPopup {
        width,
        height,
        pixels,
    })
}

/// A rasterizing font used for CJK candidate text.
///
/// Missing code points fall back to the installed Lorchin Sans (落尘无衬)
/// P0/P2 fonts before the primary face's `.notdef` is used.
pub struct FontRenderer {
    font: FontSource,
    fallbacks: Vec<Arc<FontSource>>,
    collection_index: u32,
    path: PathBuf,
    bundled: bool,
    cache: Mutex<GlyphCache>,
}

impl std::fmt::Debug for FontRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontRenderer")
            .field("path", &self.path)
            .field("collection_index", &self.collection_index)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
enum FontBytes {
    Mapped(Arc<memmap2::Mmap>),
    Owned(Arc<[u8]>),
}

impl FontBytes {
    fn load(path: &Path) -> Option<Self> {
        let file = std::fs::File::open(path).ok()?;
        // The font files installed with Miuni are read-only package data. A
        // read-only mapping lets the kernel page in only the tables/glyphs
        // actually touched instead of copying 58 MB into private heap.
        match unsafe { memmap2::Mmap::map(&file) } {
            Ok(mapped) => Some(Self::Mapped(Arc::new(mapped))),
            Err(_) => std::fs::read(path)
                .ok()
                .map(|bytes| Self::Owned(bytes.into())),
        }
    }

    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Mapped(mapped) => mapped.as_ref(),
            Self::Owned(bytes) => bytes.as_ref(),
        }
    }
}

#[derive(Clone)]
struct FontSource {
    bytes: FontBytes,
    index: u32,
}

impl FontSource {
    fn from_path(path: &Path, index: u32) -> Option<Self> {
        let source = Self {
            bytes: FontBytes::load(path)?,
            index,
        };
        FontRef::try_from_slice_and_index(source.bytes.as_slice(), index).ok()?;
        Some(source)
    }

    fn with_font<R>(&self, read: impl for<'a> FnOnce(&FontRef<'a>) -> R) -> R {
        let font = FontRef::try_from_slice_and_index(self.bytes.as_slice(), self.index)
            .expect("font was validated when loaded");
        read(&font)
    }

    fn has_glyph(&self, ch: char) -> bool {
        self.with_font(|font| font.glyph_id(ch).0 != 0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct GlyphMetrics {
    xmin: i32,
    top: i32,
    width: usize,
    height: usize,
    advance_width: f32,
}

struct RasterGlyph {
    metrics: GlyphMetrics,
    bitmap: Box<[u8]>,
}

#[derive(Default)]
struct GlyphCache {
    glyphs: HashMap<(char, u32), Arc<RasterGlyph>>,
    advances: HashMap<(char, u32), f32>,
    sources: HashMap<char, usize>,
}

const GLYPH_CACHE_LIMIT: usize = 4096;
const METRIC_CACHE_LIMIT: usize = 8192;

fn scale_for<F: Font>(font: &F, px: f32) -> PxScale {
    let height = font.height_unscaled();
    let units = font
        .units_per_em()
        .filter(|units| *units > 0.0)
        .unwrap_or(height);
    if height > 0.0 && units > 0.0 {
        // fontdue historically took pixels-per-em; ab_glyph scales relative
        // to the face's ascent-descent height. This conversion keeps the
        // visible glyph size identical to the old renderer.
        PxScale::from(px * height / units)
    } else {
        PxScale::from(px)
    }
}

/// Fonts installed with Miuni. They are read from the package data directory
/// at runtime (see [`miuni_data::font_path`]) instead of being compiled into
/// the binary. Explicit paths and env overrides still win; the system list
/// below is only a fallback.
const BUNDLED_MISANS_FILE: &str = "MiSans-Medium.ttf";
const BUNDLED_NOTO_CJK_FILE: &str = "NotoSansCJKjp-Regular.otf";
const BUNDLED_LORCHIN_P0_FILE: &str = "LorchinSansP0_merge_glyphs.ttf";
const BUNDLED_LORCHIN_P2_FILE: &str = "LorchinSansP2_merge_glyphs.ttf";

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
        Self::load_preferred_with_source(path, preferred, false)
    }

    fn load_preferred_with_source(
        path: impl AsRef<std::path::Path>,
        preferred: &[u32],
        bundled: bool,
    ) -> Option<Self> {
        let path = path.as_ref();
        let bytes = FontBytes::load(path)?;
        let indices: &[u32] = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ttc"))
        {
            preferred
        } else {
            &[0]
        };
        for &collection_index in indices {
            let source = FontSource {
                bytes: bytes.clone(),
                index: collection_index,
            };
            if FontRef::try_from_slice_and_index(source.bytes.as_slice(), collection_index).is_ok()
            {
                return Some(Self {
                    font: source,
                    fallbacks: Self::bundled_fallbacks().to_vec(),
                    collection_index,
                    path: path.to_path_buf(),
                    bundled,
                    cache: Mutex::new(GlyphCache::default()),
                });
            }
        }
        None
    }

    fn bundled_fallbacks() -> &'static [Arc<FontSource>] {
        static FALLBACKS: OnceLock<Vec<Arc<FontSource>>> = OnceLock::new();
        FALLBACKS.get_or_init(|| {
            [BUNDLED_LORCHIN_P0_FILE, BUNDLED_LORCHIN_P2_FILE]
                .into_iter()
                .filter_map(|file| {
                    let path = miuni_data::font_path(file).ok()?;
                    FontSource::from_path(&path, 0).map(Arc::new)
                })
                .collect()
        })
    }

    /// Load the default font installed for `role`.
    ///
    /// Chinese uses MiSans Medium; Japanese uses the Noto Sans CJK JP
    /// single-face OTF. The file is located in the package font directory
    /// (`/usr/share/fonts/miuni` or a development checkout's `data/fonts`).
    pub fn load_bundled(role: FontRole) -> Option<Self> {
        let file = match role {
            FontRole::Chinese => BUNDLED_MISANS_FILE,
            FontRole::Japanese => BUNDLED_NOTO_CJK_FILE,
        };
        let path = miuni_data::font_path(file).ok()?;
        Self::load_preferred_with_source(path, &[0], true)
    }

    /// True when this renderer came from the font directory installed with
    /// Miuni rather than an explicit override or another system font.
    pub fn is_bundled(&self) -> bool {
        self.bundled
    }

    /// Try an explicit path, then the role-specific environment variable, then
    /// the installed default font, then common Linux fonts as a fallback.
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

    fn cache(&self) -> std::sync::MutexGuard<'_, GlyphCache> {
        self.cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn source_index(&self, ch: char) -> usize {
        if let Some(&index) = self.cache().sources.get(&ch) {
            return index;
        }
        let index = if self.font.has_glyph(ch) {
            0
        } else {
            self.fallbacks
                .iter()
                .position(|fallback| fallback.has_glyph(ch))
                .map_or(0, |index| index + 1)
        };
        let mut cache = self.cache();
        if cache.sources.len() >= METRIC_CACHE_LIMIT {
            cache.sources.clear();
        }
        cache.sources.insert(ch, index);
        index
    }

    fn source(&self, index: usize) -> &FontSource {
        if index == 0 {
            &self.font
        } else {
            &self.fallbacks[index - 1]
        }
    }

    fn source_for(&self, ch: char) -> &FontSource {
        self.source(self.source_index(ch))
    }

    #[cfg(test)]
    fn primary_has_glyph(&self, ch: char) -> bool {
        self.font.has_glyph(ch)
    }

    #[cfg(test)]
    fn has_glyph(&self, ch: char) -> bool {
        self.font.has_glyph(ch) || self.fallbacks.iter().any(|fallback| fallback.has_glyph(ch))
    }

    fn glyph(&self, ch: char, px: f32) -> Arc<RasterGlyph> {
        let key = (ch, px.to_bits());
        if let Some(glyph) = self.cache().glyphs.get(&key) {
            return glyph.clone();
        }
        let source = self.source_for(ch);
        let raster = source.with_font(|font| {
            let scale = scale_for(font, px);
            let scaled = font.as_scaled(scale);
            let glyph_id = font.glyph_id(ch);
            let advance_width = scaled.h_advance(glyph_id);
            let Some(outlined) = font.outline_glyph(glyph_id.with_scale(scale)) else {
                return RasterGlyph {
                    metrics: GlyphMetrics {
                        advance_width,
                        ..GlyphMetrics::default()
                    },
                    bitmap: Box::new([]),
                };
            };
            let bounds = outlined.px_bounds();
            let width = bounds.width().max(0.0) as usize;
            let height = bounds.height().max(0.0) as usize;
            let mut bitmap = vec![0u8; width.saturating_mul(height)];
            outlined.draw(|x, y, coverage| {
                let x = x as usize;
                let y = y as usize;
                if x < width && y < height {
                    bitmap[y * width + x] = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            });
            RasterGlyph {
                metrics: GlyphMetrics {
                    xmin: bounds.min.x.round() as i32,
                    top: bounds.min.y.round() as i32,
                    width,
                    height,
                    advance_width,
                },
                bitmap: bitmap.into_boxed_slice(),
            }
        });
        let glyph = Arc::new(raster);
        let mut cache = self.cache();
        if cache.glyphs.len() >= GLYPH_CACHE_LIMIT {
            cache.glyphs.clear();
        }
        cache.glyphs.insert(key, glyph.clone());
        glyph
    }

    fn advance(&self, ch: char, px: f32) -> f32 {
        let key = (ch, px.to_bits());
        if let Some(advance) = self.cache().advances.get(&key) {
            return *advance;
        }
        let source = self.source_for(ch);
        let advance = source.with_font(|font| {
            let scaled = font.as_scaled(scale_for(font, px));
            scaled.h_advance(font.glyph_id(ch))
        });
        let mut cache = self.cache();
        if cache.advances.len() >= METRIC_CACHE_LIMIT {
            cache.advances.clear();
        }
        cache.advances.insert(key, advance);
        advance
    }

    fn ascent(&self, px: f32) -> f32 {
        self.font
            .with_font(|font| font.as_scaled(scale_for(font, px)).ascent())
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
    render_candidates_with_renderers(candidates, &renderers, None, selected, style)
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
    render_candidates_with_font_set_preedit(None, candidates, roles, selected, style, fonts)
}

/// Render candidates with a real font and an optional server-drawn preedit
/// line above them (used by the X11/XWayland candidate window for styles
/// where the client expects the input method to display the preedit).
pub fn render_candidates_with_font_set_preedit(
    preedit: Option<&str>,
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
    let preedit = preedit.filter(|text| !text.is_empty());
    let preedit = match preedit {
        Some(text) => Some((text, fonts.renderer(FontRole::Chinese)?)),
        None => None,
    };
    render_candidates_with_renderers(candidates, &renderers, preedit, selected, style)
}

fn render_candidates_with_renderers(
    candidates: &[String],
    renderers: &[&FontRenderer],
    preedit: Option<(&str, &FontRenderer)>,
    selected: usize,
    style: &PopupStyle,
) -> Option<RenderedPopup> {
    if candidates.is_empty() || renderers.len() != candidates.len() {
        return None;
    }
    let preedit_rows = usize::from(preedit.is_some());
    let mut lines: Vec<String> = Vec::with_capacity(candidates.len() + preedit_rows);
    let mut line_renderers: Vec<&FontRenderer> =
        Vec::with_capacity(candidates.len() + preedit_rows);
    if let Some((text, renderer)) = preedit {
        lines.push(text.to_owned());
        line_renderers.push(renderer);
    }
    for (index, candidate) in candidates.iter().enumerate() {
        lines.push(format!("{}. {}", index + 1, candidate));
        line_renderers.push(renderers[index]);
    }
    let px = style.font_px.max(10) as f32;
    let max_text_width = (style.max_width - style.padding * 2 - 4).max(1);
    let widest = lines
        .iter()
        .zip(&line_renderers)
        .map(|(line, renderer)| renderer.text_width(line, px).min(max_text_width))
        .max()
        .unwrap_or(0);
    let width = (widest + style.padding * 2 + 4).clamp(style.min_width(), style.max_width);
    let line_height = style.line_height;
    let height = lines.len() as i32 * line_height + style.padding * 2;
    let mut pixels = vec![0u32; (width * height) as usize];

    paint_panel(&mut pixels, width, height, style);

    // A shared baseline keeps rows aligned when the two fonts have different
    // ascents.
    let ascent = line_renderers
        .iter()
        .map(|renderer| renderer.ascent(px))
        .fold(0.0_f32, f32::max);

    for (line_index, line) in lines.iter().enumerate() {
        let renderer = line_renderers[line_index];
        let y = style.padding + line_index as i32 * line_height;
        let candidate_index = line_index.checked_sub(preedit_rows);
        let selected_row = candidate_index == Some(selected);
        if selected_row {
            paint_selection(&mut pixels, width, height, y, style);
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

        let (prefix, candidate) = match candidate_index {
            Some(index) => split_line(&text, index),
            None => ("", text.as_str()),
        };
        let (prefix_color, text_color) = row_colors(selected_row, style);
        let baseline = y + ascent.round() as i32;
        let mut pen_x = style.padding;
        pen_x += draw_font_text(
            &mut pixels,
            width,
            height,
            renderer,
            px,
            pen_x,
            baseline,
            prefix,
            prefix_color,
        );
        draw_font_text(
            &mut pixels,
            width,
            height,
            renderer,
            px,
            pen_x,
            baseline,
            candidate,
            text_color,
        );
    }

    Some(RenderedPopup {
        width,
        height,
        pixels,
    })
}

/// Paint the rounded Material 3 surface: a hairline outline around the
/// theme's surface-container colour. Outside the rounded corners the pixels
/// stay fully transparent so the compositor blends the popup with the
/// application behind it.
fn paint_panel(pixels: &mut [u32], width: i32, height: i32, style: &PopupStyle) {
    let radius = style.corner_radius.clamp(0, width.min(height).max(0) / 2);
    fill_round_rect(
        pixels,
        width,
        height,
        0,
        0,
        width,
        height,
        radius,
        style.border,
    );
    if width > 2 && height > 2 {
        fill_round_rect(
            pixels,
            width,
            height,
            1,
            1,
            width - 2,
            height - 2,
            (radius - 1).max(0),
            style.background,
        );
    }
}

/// Paint the selected row as an inset Material 3 tonal pill.
fn paint_selection(pixels: &mut [u32], width: i32, height: i32, row_y: i32, style: &PopupStyle) {
    let inset = 3;
    let row_height = (style.line_height - 2).max(1);
    let radius = style.corner_radius.clamp(0, row_height / 2);
    fill_round_rect(
        pixels,
        width,
        height,
        inset,
        row_y + 1,
        width - inset * 2,
        row_height,
        radius,
        style.selected,
    );
}

/// Split a rendered line into its numbered prefix (`1. `) and the candidate.
fn split_line(line: &str, index: usize) -> (&str, &str) {
    let prefix = format!("{}. ", index + 1);
    let length = prefix.len().min(line.len());
    (&line[..length], &line[length..])
}

fn row_colors(selected: bool, style: &PopupStyle) -> (u32, u32) {
    if selected {
        (style.selected_text, style.selected_text)
    } else {
        (style.number, style.text)
    }
}

/// Rasterize a text run with a real font, returning the advance width used.
#[allow(clippy::too_many_arguments)]
fn draw_font_text(
    pixels: &mut [u32],
    width: i32,
    height: i32,
    renderer: &FontRenderer,
    px: f32,
    start_x: i32,
    baseline: i32,
    text: &str,
    color: u32,
) -> i32 {
    let mut pen_x = start_x;
    for ch in text.chars() {
        let glyph = renderer.glyph(ch, px);
        let metrics = glyph.metrics;
        let gx = pen_x + metrics.xmin;
        let gy = baseline + metrics.top;
        for row in 0..metrics.height {
            for column in 0..metrics.width {
                let coverage = glyph.bitmap[row * metrics.width + column];
                if coverage != 0 {
                    blend_pixel(
                        pixels,
                        width,
                        height,
                        gx + column as i32,
                        gy + row as i32,
                        color,
                        coverage,
                    );
                }
            }
        }
        pen_x += metrics.advance_width.ceil() as i32;
    }
    pen_x - start_x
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
    let source_alpha = coverage as f32 / 255.0 * ((foreground >> 24) & 0xff) as f32 / 255.0;
    if source_alpha <= 0.0 {
        return;
    }
    let index = (y * width + x) as usize;
    let background = pixels[index];
    let background_alpha = ((background >> 24) & 0xff) as f32 / 255.0;
    let out_alpha = source_alpha + background_alpha * (1.0 - source_alpha);
    if out_alpha <= 0.0 {
        return;
    }
    let blend = |shift: u32| {
        let fg = ((foreground >> shift) & 0xff) as f32;
        let bg = ((background >> shift) & 0xff) as f32;
        ((fg * source_alpha + bg * background_alpha * (1.0 - source_alpha)) / out_alpha)
            .round()
            .clamp(0.0, 255.0) as u32
    };
    let alpha = (out_alpha * 255.0).round().clamp(0.0, 255.0) as u32;
    pixels[index] = (alpha << 24) | (blend(16) << 16) | (blend(8) << 8) | blend(0);
}

/// Fill an anti-aliased rounded rectangle with source-over compositing.
#[allow(clippy::too_many_arguments)]
fn fill_round_rect(
    pixels: &mut [u32],
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    rect_width: i32,
    rect_height: i32,
    radius: i32,
    color: u32,
) {
    if rect_width <= 0 || rect_height <= 0 {
        return;
    }
    let radius = radius.clamp(0, rect_width.min(rect_height) / 2) as f32;
    let x_end = (x + rect_width).min(width);
    let y_end = (y + rect_height).min(height);
    let left = x as f32;
    let top = y as f32;
    let w = rect_width as f32;
    let h = rect_height as f32;
    for py in y.max(0)..y_end {
        for px in x.max(0)..x_end {
            let coverage =
                rounded_rect_coverage(px as f32 + 0.5, py as f32 + 0.5, left, top, w, h, radius);
            if coverage > 0.0 {
                blend_pixel(
                    pixels,
                    width,
                    height,
                    px,
                    py,
                    color,
                    (coverage * 255.0).round() as u8,
                );
            }
        }
    }
}

/// Signed-distance coverage in `0..=1` for a rounded rectangle.
fn rounded_rect_coverage(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, radius: f32) -> f32 {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let qx = (px - cx).abs() - (w * 0.5 - radius);
    let qy = (py - cy).abs() - (h * 0.5 - radius);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let distance = outside + qx.max(qy).min(0.0) - radius;
    (0.5 - distance).clamp(0.0, 1.0)
}

#[allow(clippy::too_many_arguments)]
fn draw_bitmap_text(
    pixels: &mut [u32],
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    text: &str,
    color: u32,
    char_width: i32,
    scale: i32,
) {
    let cell = (2 * scale.max(1)).max(1);
    for (index, ch) in text.chars().enumerate() {
        let glyph = glyph(ch);
        let glyph_x = x + index as i32 * char_width;
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..5 {
                if bits & (1 << (4 - column)) != 0 {
                    fill_round_rect(
                        pixels,
                        width,
                        height,
                        glyph_x + column * cell,
                        y + row as i32 * cell,
                        cell,
                        cell,
                        0,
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
    fn material_palettes_follow_the_scheme() {
        let light = PopupPalette::material(ColorScheme::Light);
        let dark = PopupPalette::material(ColorScheme::Dark);
        assert_ne!(light.background, dark.background);
        assert_ne!(light.text, dark.text);
        assert_eq!(ColorScheme::parse("dark"), Some(ColorScheme::Dark));
        assert_eq!(ColorScheme::parse("light"), Some(ColorScheme::Light));
        assert_eq!(ColorScheme::parse("auto"), None);
    }

    #[test]
    fn hidpi_style_scales_the_buffer() {
        let base = PopupStyle::default();
        let doubled = base.scaled(2);
        assert_eq!(doubled.scale, 2);
        assert_eq!(doubled.line_height, base.line_height * 2);
        assert_eq!(doubled.font_px, base.font_px * 2);
        assert_eq!(doubled.min_width(), base.min_width() * 2);

        let candidates = vec!["hello".to_owned()];
        let normal = render_candidates_styled(&candidates, 0, &base).unwrap();
        let hidpi = render_candidates_styled(&candidates, 0, &doubled).unwrap();
        assert_eq!(hidpi.width, normal.width * 2);
        assert_eq!(hidpi.height, normal.height * 2);
    }

    #[test]
    fn fractional_style_scales_for_xwayland_popups() {
        let base = PopupStyle::default();
        let scaled = base.scaled_by(1.5);
        assert_eq!(scaled.line_height, 33);
        assert_eq!(scaled.padding, 12);
        assert_eq!(scaled.corner_radius, 24);
        assert_eq!(scaled.font_px, 27);
        assert_eq!(base.scaled_by(0.0).line_height, base.line_height);
    }

    #[test]
    fn preedit_row_is_rendered_above_candidates() {
        let style = PopupStyle::default();
        let candidates = vec!["你".to_owned(), "呢".to_owned()];
        let plain = render_candidates_styled(&candidates, 0, &style).unwrap();
        let with_preedit =
            render_candidates_styled_with_preedit(Some("ni"), &candidates, 0, &style).unwrap();
        assert_eq!(with_preedit.height, plain.height + style.line_height);
        assert_ne!(with_preedit.pixels, plain.pixels);

        let fonts = FontSet::discover(None, None);
        let roles = [FontRole::Chinese; 2];
        if let Some(plain) = render_candidates_with_font_set(&candidates, &roles, 0, &style, &fonts)
        {
            let with_preedit = render_candidates_with_font_set_preedit(
                Some("ni"),
                &candidates,
                &roles,
                0,
                &style,
                &fonts,
            )
            .unwrap();
            assert_eq!(with_preedit.height, plain.height + style.line_height);
            assert_ne!(with_preedit.pixels, plain.pixels);
        }
    }

    #[test]
    fn rounded_corners_are_transparent() {
        let rendered = render_candidates(&["hello".into()], 0).unwrap();
        let width = rendered.width;
        let height = rendered.height;
        assert_eq!(rendered.pixels.first().copied(), Some(0));
        assert_eq!(
            rendered.pixels.get((height * width - 1) as usize).copied(),
            Some(0)
        );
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
    fn bundled_fonts_fallback_to_lorchin_for_missing_glyphs() {
        let chinese = FontRenderer::discover_for(None, FontRole::Chinese).expect("bundled MiSans");
        // MiSans lacks extension B (and the newest basic-block tail); Lorchin
        // Sans P0/P2 cover them.
        let missing = "𠀀";
        assert!(!chinese.primary_has_glyph('𠀀'));
        assert!(chinese.has_glyph('𠀀'));
        assert!(chinese.has_glyph('鿰'));

        let style = PopupStyle::default();
        let rendered = render_candidates_with_font(&[format!("{missing}鿰")], 0, &style, &chinese)
            .expect("rendered");
        let ink = rendered
            .pixels
            .iter()
            .filter(|pixel| **pixel != style.background && **pixel != style.selected)
            .count();
        assert!(ink > 50, "expected fallback glyph pixels, got {ink}");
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
