use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    os::fd::AsFd,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, UNIX_EPOCH},
};

use miuni_config::Config;
use miuni_core::{
    ContentPurpose, LanguageId, Modifier, Modifiers, ShiftTapMode, SlotAction, SlotBindings,
    SlotSet, SlotTrigger,
};
use miuni_dict::{Dictionary, UserDictStore};
use miuni_engine::Coordinator;
use miuni_english::{COMMON_WORDS, EnglishModule};
use miuni_lattice::{DecodedPath, DecoderConfig};
use miuni_module::ImeModule;
use miuni_pinyin::{DoublePinyinSchemeKind, PinyinMode, PinyinModule};
use miuni_protocol::{
    input_method_v2::{
        zwp_input_method_keyboard_grab_v2, zwp_input_method_manager_v2, zwp_input_method_v2,
        zwp_input_popup_surface_v2,
    },
    virtual_keyboard_v1::{zwp_virtual_keyboard_manager_v1, zwp_virtual_keyboard_v1},
};
use miuni_romaji::{RomajiModule, RomajiStandard};
use miuni_ui::{ColorScheme, FontRole, PopupPalette, PopupStyle};
use miuni_variant::Variant;
use miuni_wubi::{WubiModule, WubiVersionKind};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum,
    protocol::{
        wl_buffer, wl_compositor, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
        wl_surface,
    },
};
use xkbcommon::xkb;

mod modes;

const PURPOSE_PASSWORD: u32 = 8;
const PURPOSE_PIN: u32 = 9;
const HINT_SENSITIVE: u32 = 0x80;

/// Vertical wheel units that move the candidate selection by one row. One
/// classic wheel notch reports 15.0; high-resolution touchpads report smaller
/// deltas that accumulate until this threshold is crossed.
const POINTER_AXIS_STEP: f64 = 10.0;

/// Offset between an evdev/Linux keycode and the XKB keycode that looks it up
/// in a keymap.
///
/// `wl_keyboard.key` is supposed to carry the evdev keycode plus this offset,
/// but the input-method keyboard grab in smithay (and therefore niri) sends
/// the raw evdev keycode (`KeyboardGrab::input` calls `keycode.raw() - 8`).
/// `zwp_virtual_keyboard_v1.key`, on the other hand, takes the evdev keycode
/// and the compositor adds the offset again. Keep forwarding raw, but add the
/// offset before every xkbcommon lookup/state update.
const EVDEV_TO_XKB: u32 = 8;

/// Convert an evdev keycode from the input-method grab into an XKB keycode.
fn xkb_keycode(key: u32) -> xkb::Keycode {
    (key + EVDEV_TO_XKB).into()
}

struct PopupState {
    surface: wl_surface::WlSurface,
    popup: zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2,
    buffer: wl_buffer::WlBuffer,
}

/// A Shift press held back in `Swallow` mode until we know it was a tap.
struct PendingShift {
    time: u32,
    key: u32,
}

type FileStamp = (u64, u64, u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputMode {
    Normal,
    U,
    V,
}

enum ModeKeyResult {
    Consumed,
    Continue,
}

struct ModeBindings {
    u: Option<SlotTrigger>,
    v: Option<SlotTrigger>,
}

impl ModeBindings {
    fn from_config(config: &Config) -> Result<Self, String> {
        fn parse(enabled: bool, spec: &str, name: &str) -> Result<Option<SlotTrigger>, String> {
            if !enabled {
                return Ok(None);
            }
            let trigger = SlotTrigger::parse(spec)
                .ok_or_else(|| format!("{name} trigger is invalid: {spec:?}"))?;
            if !trigger.is_chord() {
                return Err(format!(
                    "{name} trigger must be a key or chord, not a modifier tap"
                ));
            }
            Ok(Some(trigger))
        }

        let u = parse(config.modes.u.enabled, &config.modes.u.trigger, "U mode")?;
        let v = parse(config.modes.v.enabled, &config.modes.v.trigger, "V mode")?;
        if u.is_some() && u == v {
            return Err("U and V modes cannot use the same trigger".to_owned());
        }
        Ok(Self { u, v })
    }

    fn resolve(&self, keysym: u32, modifiers: Modifiers, buffer_empty: bool) -> Option<InputMode> {
        // Caps Lock can turn `u` into `U`; trigger matching is case-insensitive
        // for plain ASCII letters.
        let keysym = if (u32::from(b'A')..=u32::from(b'Z')).contains(&keysym) {
            keysym + u32::from(b'a' - b'A')
        } else {
            keysym
        };
        let pressed = SlotTrigger::Chord { keysym, modifiers };
        let unmodified = modifiers.is_empty();
        if self
            .u
            .is_some_and(|trigger| trigger == pressed && (!unmodified || buffer_empty))
        {
            return Some(InputMode::U);
        }
        if self
            .v
            .is_some_and(|trigger| trigger == pressed && (!unmodified || buffer_empty))
        {
            return Some(InputMode::V);
        }
        None
    }
}

#[derive(Clone, Debug)]
struct ContextMenu {
    candidate: String,
    selected: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CandidateAction {
    Delete,
    Promote,
}

fn user_dict_root(config: &Config) -> Option<PathBuf> {
    if !config.user_dict.enabled {
        return None;
    }
    if config.user_dict.dir.trim().is_empty() {
        UserDictStore::default_root().map(|path| expand_tilde(&path.to_string_lossy()))
    } else {
        Some(expand_tilde(&config.user_dict.dir))
    }
}

fn load_user_store(config: &Config) -> UserDictStore {
    let Some(root) = user_dict_root(config) else {
        return UserDictStore::default();
    };
    let store = UserDictStore::load(&root);
    for warning in store.warnings() {
        eprintln!("user dictionary warning: {warning}");
    }
    store
}

fn add_dictionary_surfaces(
    set: &mut HashSet<String>,
    dictionary: &Dictionary,
    variant: Option<Variant>,
) {
    for (_, entries) in dictionary.iter() {
        for entry in entries {
            set.insert(entry.surface.clone());
            if let Some(variant) = variant {
                set.insert(variant.convert(&entry.surface));
            }
        }
    }
}

/// Words that came from system-level dictionaries (bundled or imported through
/// config). Personal dictionaries are deliberately excluded.
///
/// Converted spellings are added too, so right-click protection still matches
/// when Traditional Chinese or kyūjitai output is enabled.
fn collect_system_surfaces(config: &Config) -> HashSet<String> {
    let mut set = HashSet::new();
    let zh_variant = config.zh.traditional.then_some(Variant::TraditionalChinese);
    let ja_variant = config.ja.kyujitai.then_some(Variant::JapaneseKyujitai);
    add_dictionary_surfaces(&mut set, &miuni_pinyin::builtin_dictionary(), zh_variant);

    if !config.zh.pinyin.dictionary.trim().is_empty() {
        if let Ok(dictionary) = Dictionary::load(expand_tilde(&config.zh.pinyin.dictionary)) {
            add_dictionary_surfaces(&mut set, &dictionary, zh_variant);
        }
    }
    if config.zh.wubi.table.trim().is_empty() {
        add_dictionary_surfaces(&mut set, &miuni_wubi::bundled_dictionary(), zh_variant);
    } else if let Ok(dictionary) = Dictionary::load(expand_tilde(&config.zh.wubi.table)) {
        add_dictionary_surfaces(&mut set, &dictionary, zh_variant);
    }
    if config.ja.dictionary.trim().is_empty() {
        add_dictionary_surfaces(&mut set, &miuni_romaji::bundled_dictionary(), ja_variant);
    } else {
        match Dictionary::load(expand_tilde(&config.ja.dictionary)) {
            Ok(dictionary) => add_dictionary_surfaces(&mut set, &dictionary, ja_variant),
            Err(_) => {
                add_dictionary_surfaces(&mut set, &miuni_romaji::bundled_dictionary(), ja_variant)
            }
        }
    }
    for word in COMMON_WORDS {
        set.insert((*word).to_owned());
    }
    set
}

#[derive(Clone, Debug)]
struct WatchedFile {
    path: PathBuf,
    stamp: Option<FileStamp>,
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?;
    let since = modified.duration_since(UNIX_EPOCH).ok()?;
    Some((since.as_secs(), since.subsec_nanos() as u64, metadata.len()))
}

struct State {
    seat: Option<wl_seat::WlSeat>,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    outputs: HashMap<u32, (wl_output::WlOutput, i32)>,
    buffer_scale: i32,
    input_method_manager: Option<zwp_input_method_manager_v2::ZwpInputMethodManagerV2>,
    virtual_keyboard_manager: Option<zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1>,
    input_method: Option<zwp_input_method_v2::ZwpInputMethodV2>,
    keyboard_grab: Option<zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2>,
    virtual_keyboard: Option<zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1>,
    popup: Option<PopupState>,

    xkb_context: xkb::Context,
    xkb_keymap: Option<xkb::Keymap>,
    xkb_state: Option<xkb::State>,

    config: Config,
    config_path: Option<PathBuf>,
    cli_args: Vec<String>,
    mixed: bool,
    watched: Vec<WatchedFile>,
    user_store: UserDictStore,
    system_surfaces: HashSet<String>,
    context_menu: Option<ContextMenu>,
    pointer: Option<wl_pointer::WlPointer>,
    pointer_on_popup: bool,
    pointer_position: (f64, f64),
    axis_accumulator: f64,
    input_mode: InputMode,
    mode_buffer: String,
    mode_candidates: Vec<String>,
    mode_selected: usize,
    mode_bindings: ModeBindings,
    coordinator: Coordinator,
    slots: SlotSet,
    bindings: SlotBindings,
    shift_down: bool,
    shift_tap: bool,
    shift_tap_mode: ShiftTapMode,
    pending_shift: Option<PendingShift>,
    pending_modifiers: Option<(u32, u32, u32, u32)>,
    /// Presses that were consumed by the input method and whose releases must
    /// therefore not be forwarded to the application.
    suppressed_release: HashSet<u32>,
    popup_style: miuni_ui::PopupStyle,
    color_scheme: ColorScheme,
    theme_checked: Instant,
    fonts: miuni_ui::FontSet,
    serial: u32,
    active: bool,
    content_hint: u32,
    content_purpose: u32,
    verbose: bool,
    demo_pending: bool,
    quit: bool,
}

fn active_languages(config: &Config, slots: &SlotSet) -> Vec<LanguageId> {
    if config.assembly.mode == "mixed" {
        config
            .assembly_members()
            .map(|members| members.iter().map(|slot| slot.language).collect())
            .unwrap_or_default()
    } else {
        let mut languages = Vec::new();
        for language in slots.slots() {
            if !languages.contains(language) {
                languages.push(*language);
            }
        }
        languages
    }
}

fn coordinator_for(
    config: &Config,
    slots: &SlotSet,
    user_store: &UserDictStore,
) -> Result<Coordinator, String> {
    let assembly = if config.assembly.mode == "mixed" {
        config.mixed_assembly()?
    } else {
        slots.assembly()
    };
    let languages = active_languages(config, slots);
    let mut coordinator = Coordinator::new(build_modules(config, &languages, user_store));
    coordinator.set_assembly(assembly);
    coordinator.set_decoder_config(decoder_config(config));
    Ok(coordinator)
}

fn watched_files(
    config: &Config,
    config_path: Option<&Path>,
    user_store: &UserDictStore,
) -> Vec<WatchedFile> {
    let mut paths = Vec::new();
    if let Some(path) = config_path {
        paths.push(path.to_path_buf());
    }
    for path in [
        &config.zh.pinyin.dictionary,
        &config.zh.wubi.table,
        &config.ja.dictionary,
        &config.candidates.font,
        &config.candidates.japanese_font,
    ] {
        if !path.trim().is_empty() {
            let path = expand_tilde(path);
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    for path in user_store.watch_paths() {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
        .into_iter()
        .map(|path| WatchedFile {
            stamp: file_stamp(&path),
            path,
        })
        .collect()
}

impl State {
    fn new(
        config: Config,
        config_path: Option<PathBuf>,
        cli_args: Vec<String>,
        slots: SlotSet,
        bindings: SlotBindings,
    ) -> Result<Self, String> {
        let user_store = load_user_store(&config);
        let coordinator = coordinator_for(&config, &slots, &user_store)?;
        let system_surfaces = collect_system_surfaces(&config);
        let mode_bindings = ModeBindings::from_config(&config)?;
        let mixed = config.assembly.mode == "mixed";
        let watched = watched_files(&config, config_path.as_deref(), &user_store);
        let color_scheme = color_scheme_for(&config);
        let style = popup_style(&config, color_scheme);
        Ok(Self {
            seat: None,
            compositor: None,
            shm: None,
            outputs: HashMap::new(),
            buffer_scale: 1,
            input_method_manager: None,
            virtual_keyboard_manager: None,
            input_method: None,
            keyboard_grab: None,
            virtual_keyboard: None,
            popup: None,
            xkb_context: xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
            xkb_keymap: None,
            xkb_state: None,
            config: config.clone(),
            config_path,
            cli_args,
            mixed,
            watched,
            user_store,
            system_surfaces,
            context_menu: None,
            pointer: None,
            pointer_on_popup: false,
            pointer_position: (0.0, 0.0),
            axis_accumulator: 0.0,
            input_mode: InputMode::Normal,
            mode_buffer: String::new(),
            mode_candidates: Vec::new(),
            mode_selected: 0,
            mode_bindings,
            coordinator,
            slots,
            bindings,
            shift_down: false,
            shift_tap: false,
            shift_tap_mode: config.slots.shift_tap,
            pending_shift: None,
            pending_modifiers: None,
            suppressed_release: HashSet::new(),
            popup_style: style,
            color_scheme,
            theme_checked: Instant::now(),
            fonts: miuni_ui::FontSet::discover(
                Some(&expanded_path(&config.candidates.font)),
                Some(&expanded_path(&config.candidates.japanese_font)),
            ),
            serial: 0,
            active: false,
            content_hint: 0,
            content_purpose: 0,
            verbose: config.debug.verbose,
            demo_pending: config.debug.demo,
            quit: false,
        })
    }

    fn refresh_stamps(&mut self) {
        for watched in &mut self.watched {
            watched.stamp = file_stamp(&watched.path);
        }
    }

    /// Cheap hot reload: check config and dictionary mtimes. Called on every
    /// key press and on activation, so changes apply without a restart.
    fn maybe_reload(&mut self) {
        if !self.config.reload.enabled {
            return;
        }
        let changed = self
            .watched
            .iter()
            .any(|watched| file_stamp(&watched.path) != watched.stamp);
        if !changed {
            return;
        }

        let mut next = self.config.clone();
        if let Some(path) = &self.config_path {
            match Config::load_file(path) {
                Ok(mut loaded) => {
                    if let Err(error) = apply_config_overrides(&self.cli_args, &mut loaded) {
                        eprintln!("config reload: cannot apply command line: {error}");
                        self.refresh_stamps();
                        return;
                    }
                    next = loaded;
                }
                Err(error) => {
                    eprintln!("config reload failed: {error}");
                    self.refresh_stamps();
                    return;
                }
            }
        }

        match self.apply_config(next) {
            Ok(()) => self.refresh_stamps(),
            Err(error) => {
                eprintln!("config reload failed: {error}");
                self.refresh_stamps();
            }
        }
    }

    fn apply_config(&mut self, config: Config) -> Result<(), String> {
        let previous_slot = self.slots.active_index();
        let mut slots = slots_from_config(&config)?;
        let _ = slots.activate(previous_slot.min(2));
        let bindings =
            SlotBindings::parse(&config.slots.bindings).map_err(|error| error.to_string())?;
        let mode_bindings = ModeBindings::from_config(&config)?;
        let user_store = load_user_store(&config);
        let system_surfaces = collect_system_surfaces(&config);
        let coordinator = coordinator_for(&config, &slots, &user_store)?;

        if self.active {
            if let Some(text) = self.coordinator.commit_pending() {
                self.commit_text(text);
            }
        }

        self.coordinator = coordinator;
        self.slots = slots;
        self.bindings = bindings;
        self.mode_bindings = mode_bindings;
        self.user_store = user_store;
        self.system_surfaces = system_surfaces;
        self.context_menu = None;
        self.exit_mode();
        self.mixed = config.assembly.mode == "mixed";
        self.shift_tap_mode = config.slots.shift_tap;
        self.color_scheme = color_scheme_for(&config);
        self.popup_style = popup_style(&config, self.color_scheme);
        self.theme_checked = Instant::now();
        self.fonts = miuni_ui::FontSet::discover(
            Some(&expanded_path(&config.candidates.font)),
            Some(&expanded_path(&config.candidates.japanese_font)),
        );
        self.verbose = config.debug.verbose;
        self.demo_pending = false;
        self.watched = watched_files(&config, self.config_path.as_deref(), &self.user_store);
        self.config = config;
        self.destroy_popup();
        if self.active {
            self.update_preedit();
        }
        println!("config reloaded: {} mode", self.config.assembly.mode);
        Ok(())
    }

    /// Re-detect the desktop colour scheme for `popup.theme = auto`.
    ///
    /// Theme changes are rare, so detection is throttled and only runs on
    /// activation: the popup is destroyed and recreated on every activation,
    /// which is also the moment a new scheme should be picked up.
    fn refresh_popup_theme(&mut self) {
        if self.config.popup.theme != "auto" {
            return;
        }
        if self.theme_checked.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.theme_checked = Instant::now();
        let scheme = ColorScheme::detect();
        if scheme != self.color_scheme {
            self.color_scheme = scheme;
            self.popup_style = popup_style(&self.config, scheme);
            if self.verbose {
                eprintln!("popup theme: {scheme:?}");
            }
        }
    }

    fn exit_mode(&mut self) {
        self.input_mode = InputMode::Normal;
        self.mode_buffer.clear();
        self.mode_candidates.clear();
        self.mode_selected = 0;
    }

    fn enter_mode(&mut self, mode: InputMode, qh: &QueueHandle<Self>) {
        if self.active {
            if let Some(text) = self.coordinator.commit_pending() {
                self.commit_text(text);
            }
        }
        self.coordinator.clear();
        self.input_mode = mode;
        self.mode_buffer.clear();
        self.mode_candidates.clear();
        self.mode_selected = 0;
        self.update_preedit();
        self.update_popup(qh);
    }

    fn refresh_mode_candidates(&mut self) {
        self.mode_candidates = match self.input_mode {
            InputMode::Normal => Vec::new(),
            InputMode::U => modes::u_candidates(&self.mode_buffer, self.config.modes.u.cjk_only),
            InputMode::V => modes::v_candidates(&self.mode_buffer, self.config.modes.v.symbols),
        };
        if self.mode_candidates.is_empty() {
            self.mode_selected = 0;
        } else if self.mode_selected >= self.mode_candidates.len() {
            self.mode_selected = self.mode_candidates.len() - 1;
        }
    }

    fn mode_candidate(&self) -> Option<String> {
        self.mode_candidates.get(self.mode_selected).cloned()
    }

    fn handle_mode_key(
        &mut self,
        keysym: u32,
        modifiers: Modifiers,
        qh: &QueueHandle<Self>,
    ) -> ModeKeyResult {
        // Shift is part of normal typing (uppercase hex, `+`, `:`); only a
        // command modifier leaves the mode.
        if modifiers.contains(Modifiers::CTRL)
            || modifiers.contains(Modifiers::ALT)
            || modifiers.contains(Modifiers::SUPER)
        {
            self.exit_mode();
            self.destroy_popup();
            self.update_preedit();
            return ModeKeyResult::Continue;
        }

        match keysym {
            xkb::keysyms::KEY_Escape => {
                self.exit_mode();
                self.update_preedit();
                self.update_popup(qh);
                return ModeKeyResult::Consumed;
            }
            xkb::keysyms::KEY_BackSpace => {
                self.mode_buffer.pop();
                self.refresh_mode_candidates();
                self.update_preedit();
                self.update_popup(qh);
                return ModeKeyResult::Consumed;
            }
            xkb::keysyms::KEY_space
            | xkb::keysyms::KEY_KP_Space
            | xkb::keysyms::KEY_Return
            | xkb::keysyms::KEY_KP_Enter => {
                if let Some(text) = self.mode_candidate() {
                    self.commit_text(text);
                } else {
                    self.exit_mode();
                    self.update_preedit();
                    self.update_popup(qh);
                }
                return ModeKeyResult::Consumed;
            }
            xkb::keysyms::KEY_Tab => {
                if self.mode_candidates.len() > 1 {
                    self.mode_selected = (self.mode_selected + 1) % self.mode_candidates.len();
                    self.update_popup(qh);
                }
                return ModeKeyResult::Consumed;
            }
            _ => {}
        }

        let Some(ch) = char::from_u32(xkb::keysym_to_utf32(xkb::Keysym::new(keysym))) else {
            self.exit_mode();
            return ModeKeyResult::Continue;
        };

        match self.input_mode {
            InputMode::U => {
                if ch.is_ascii_hexdigit() {
                    if self.mode_buffer.len() < 8 {
                        self.mode_buffer.push(ch.to_ascii_lowercase());
                        self.refresh_mode_candidates();
                        self.update_preedit();
                        self.update_popup(qh);
                    }
                    ModeKeyResult::Consumed
                } else if matches!(ch, 'u' | 'U' | '+') {
                    // Accept the familiar `u+4e00` spelling; the prefix is
                    // already shown in the preedit.
                    ModeKeyResult::Consumed
                } else {
                    self.exit_mode();
                    self.destroy_popup();
                    self.update_preedit();
                    ModeKeyResult::Continue
                }
            }
            InputMode::V => {
                if ch.is_ascii_digit() || matches!(ch, '.' | '-' | '/' | ':') {
                    if self.mode_buffer.len() < 16 {
                        self.mode_buffer.push(ch);
                        self.refresh_mode_candidates();
                        self.update_preedit();
                        self.update_popup(qh);
                    }
                    ModeKeyResult::Consumed
                } else {
                    self.exit_mode();
                    self.destroy_popup();
                    self.update_preedit();
                    ModeKeyResult::Continue
                }
            }
            InputMode::Normal => ModeKeyResult::Continue,
        }
    }

    fn display_candidates(&self) -> Vec<String> {
        if let Some(menu) = &self.context_menu {
            return vec![
                format!("删除「{}」", menu.candidate),
                format!("置顶「{}」", menu.candidate),
            ];
        }
        if self.input_mode != InputMode::Normal {
            return self.mode_candidates.clone();
        }
        self.coordinator.candidate_surfaces()
    }

    fn display_selected(&self) -> usize {
        if let Some(menu) = &self.context_menu {
            menu.selected
        } else if self.input_mode != InputMode::Normal {
            self.mode_selected
        } else {
            self.coordinator.selected_index()
        }
    }

    /// Font role for every row returned by [`Self::display_candidates`].
    ///
    /// Context menus, U/V mode candidates and other non-composition rows use
    /// the Chinese/fallback font. Normal candidates follow the language of the
    /// decoded path, so a Chinese 直 and a Japanese 直 use different faces even
    /// though they are the same Unicode code point.
    fn display_font_roles(&self) -> Vec<FontRole> {
        if self.context_menu.is_some() || self.input_mode != InputMode::Normal {
            return vec![FontRole::Chinese; self.display_candidates().len()];
        }
        self.coordinator
            .candidates()
            .iter()
            .map(candidate_font_role)
            .collect()
    }

    fn popup_row(&self, y: f64) -> Option<usize> {
        let y = y as i32;
        if y < self.popup_style.padding {
            return None;
        }
        let row = (y - self.popup_style.padding) / self.popup_style.line_height;
        Some(row as usize)
    }

    /// Highest integer scale any connected output currently uses.
    fn max_output_scale(&self) -> i32 {
        self.outputs
            .values()
            .map(|(_, scale)| *scale)
            .max()
            .unwrap_or(1)
            .clamp(1, 8)
    }

    /// Buffer scale for the popup.
    ///
    /// The compositor's `preferred_buffer_scale` and the integer scale of every
    /// connected output are combined: rendering at the largest known scale
    /// keeps the first frame crisp before the surface's own preference arrives
    /// and still looks sharp when the popup moves between mixed-DPI monitors.
    fn effective_buffer_scale(&self) -> i32 {
        self.buffer_scale.max(self.max_output_scale()).clamp(1, 8)
    }

    fn open_context_menu(&mut self, index: usize, qh: &QueueHandle<Self>) {
        if self.input_mode != InputMode::Normal || !self.config.user_dict.enabled {
            return;
        }
        let candidates = self.coordinator.candidate_surfaces();
        let Some(candidate) = candidates.get(index).cloned() else {
            return;
        };
        if !self.coordinator.select(index) {
            return;
        }
        self.context_menu = Some(ContextMenu {
            candidate,
            selected: 0,
        });
        self.update_popup(qh);
    }

    fn close_context_menu(&mut self, qh: &QueueHandle<Self>) {
        self.context_menu = None;
        self.update_popup(qh);
    }

    fn handle_context_menu_key(
        &mut self,
        keysym: u32,
        modifiers: Modifiers,
        qh: &QueueHandle<Self>,
    ) -> bool {
        if modifiers.contains(Modifiers::CTRL)
            || modifiers.contains(Modifiers::ALT)
            || modifiers.contains(Modifiers::SUPER)
        {
            self.close_context_menu(qh);
            return false;
        }
        match keysym {
            xkb::keysyms::KEY_Escape => {
                self.close_context_menu(qh);
                true
            }
            xkb::keysyms::KEY_Up => {
                let selected = self.context_menu.as_ref().map_or(0, |menu| menu.selected);
                if let Some(menu) = &mut self.context_menu {
                    menu.selected = (selected + 1) % 2;
                }
                self.update_popup(qh);
                true
            }
            xkb::keysyms::KEY_Down | xkb::keysyms::KEY_Tab => {
                let selected = self.context_menu.as_ref().map_or(0, |menu| menu.selected);
                if let Some(menu) = &mut self.context_menu {
                    menu.selected = (selected + 1) % 2;
                }
                self.update_popup(qh);
                true
            }
            xkb::keysyms::KEY_space
            | xkb::keysyms::KEY_KP_Space
            | xkb::keysyms::KEY_Return
            | xkb::keysyms::KEY_KP_Enter => {
                let action = match self.context_menu.as_ref().map(|menu| menu.selected) {
                    Some(1) => CandidateAction::Promote,
                    _ => CandidateAction::Delete,
                };
                self.execute_context_action(action, qh);
                true
            }
            0x32 => {
                self.execute_context_action(CandidateAction::Promote, qh);
                true
            }
            0x31 => {
                self.execute_context_action(CandidateAction::Delete, qh);
                true
            }
            _ => {
                self.close_context_menu(qh);
                false
            }
        }
    }

    fn execute_context_action(&mut self, action: CandidateAction, qh: &QueueHandle<Self>) {
        let Some(menu) = self.context_menu.take() else {
            return;
        };
        self.apply_candidate_action(&menu.candidate, action);
        self.refresh_stamps();
        self.update_preedit();
        self.update_popup(qh);
    }

    fn apply_candidate_action(&mut self, candidate: &str, action: CandidateAction) {
        if !self.config.user_dict.enabled {
            println!("personal dictionaries are disabled");
            return;
        }
        if self.system_surfaces.contains(candidate) {
            println!("「{candidate}」属于系统词库，不能删除或置顶");
            return;
        }
        match action {
            CandidateAction::Delete => {
                let removed = self.user_store.remove_surface(candidate);
                if removed == 0 {
                    println!("「{candidate}」不在个人词库中");
                } else {
                    println!("已从个人词库删除「{candidate}」（{removed} 行）");
                }
                self.rebuild_after_user_dict();
            }
            CandidateAction::Promote => {
                let Some(code) = self.candidate_code() else {
                    println!("只有中文候选可以写入个人词库");
                    return;
                };
                if code.is_empty() {
                    println!("无法置顶：当前没有组字编码");
                    return;
                }
                let name = self.config.user_dict.default.clone();
                match self.user_store.promote(&name, "zh", &code, candidate) {
                    Ok(()) => {
                        println!("已将「{candidate}」写入个人词库 {name:?} 并置顶");
                        self.rebuild_after_user_dict();
                    }
                    Err(error) => println!("置顶失败：{error}"),
                }
            }
        }
    }

    fn candidate_code(&self) -> Option<String> {
        let path = self
            .coordinator
            .candidates()
            .get(self.coordinator.selected_index())?;
        let mut code = String::new();
        let mut chinese = false;
        for edge in &path.edges {
            if edge.language != LanguageId::ZH {
                return None;
            }
            chinese = true;
            code.push_str(edge.reading.as_deref().unwrap_or(""));
        }
        if chinese && !code.is_empty() {
            Some(code)
        } else {
            let raw = self.coordinator.buffer();
            (!raw.is_empty()).then(|| raw.to_owned())
        }
    }

    fn rebuild_after_user_dict(&mut self) {
        let buffer = self.coordinator.buffer().to_owned();
        match coordinator_for(&self.config, &self.slots, &self.user_store) {
            Ok(mut coordinator) => {
                if !buffer.is_empty() {
                    coordinator.push_text(&buffer);
                }
                self.coordinator = coordinator;
                self.watched =
                    watched_files(&self.config, self.config_path.as_deref(), &self.user_store);
            }
            Err(error) => {
                eprintln!("warning: cannot rebuild after personal dictionary change: {error}")
            }
        }
    }

    fn handle_pointer_motion(&mut self, qh: &QueueHandle<Self>) {
        if self.context_menu.is_none() {
            return;
        }
        let Some(row) = self.popup_row(self.pointer_position.1) else {
            return;
        };
        if row < 2 {
            if let Some(menu) = &mut self.context_menu {
                if menu.selected != row {
                    menu.selected = row;
                    self.update_popup(qh);
                }
            }
        }
    }

    /// Move the highlighted row by `delta` without wrapping. Returns whether
    /// the selection actually changed.
    fn scroll_selection(&mut self, delta: isize) -> bool {
        if let Some(menu) = &mut self.context_menu {
            let next = (menu.selected as isize + delta).clamp(0, 1) as usize;
            let changed = next != menu.selected;
            menu.selected = next;
            return changed;
        }
        if self.input_mode != InputMode::Normal {
            let len = self.mode_candidates.len();
            if len == 0 {
                return false;
            }
            let next = (self.mode_selected as isize + delta).clamp(0, len as isize - 1) as usize;
            let changed = next != self.mode_selected;
            self.mode_selected = next;
            return changed;
        }
        let len = self.coordinator.candidates().len();
        if len == 0 {
            return false;
        }
        let current = self.coordinator.selected_index();
        let next = (current as isize + delta).clamp(0, len as isize - 1) as usize;
        next != current && self.coordinator.select(next)
    }

    /// Consume vertical wheel input while the pointer is over the popup.
    ///
    /// Only the vertical axis is handled: horizontal wheel is deliberately
    /// ignored so it can never be turned into candidate movement.
    fn handle_pointer_axis(&mut self, value: f64, qh: &QueueHandle<Self>) {
        if value == 0.0 {
            return;
        }
        if self.axis_accumulator != 0.0 && self.axis_accumulator.signum() != value.signum() {
            self.axis_accumulator = 0.0;
        }
        self.axis_accumulator += value;
        let mut changed = false;
        while self.axis_accumulator >= POINTER_AXIS_STEP {
            self.axis_accumulator -= POINTER_AXIS_STEP;
            changed |= self.scroll_selection(1);
        }
        while self.axis_accumulator <= -POINTER_AXIS_STEP {
            self.axis_accumulator += POINTER_AXIS_STEP;
            changed |= self.scroll_selection(-1);
        }
        if changed {
            self.update_popup(qh);
        }
    }

    #[allow(clippy::collapsible_if, clippy::collapsible_match)]
    fn handle_pointer_button(&mut self, button: u32, qh: &QueueHandle<Self>) {
        const BTN_LEFT: u32 = 0x110;
        const BTN_RIGHT: u32 = 0x111;
        let row = self.popup_row(self.pointer_position.1);

        if self.context_menu.is_some() {
            match button {
                BTN_RIGHT => self.close_context_menu(qh),
                BTN_LEFT => {
                    if let Some(row) = row {
                        let action = if row == 1 {
                            CandidateAction::Promote
                        } else {
                            CandidateAction::Delete
                        };
                        self.execute_context_action(action, qh);
                    }
                }
                _ => {}
            }
            return;
        }

        let Some(row) = row else {
            return;
        };
        if self.input_mode != InputMode::Normal {
            if button == BTN_LEFT && row < self.mode_candidates.len() {
                self.mode_selected = row;
                if let Some(text) = self.mode_candidate() {
                    self.commit_text(text);
                }
            }
            return;
        }

        let candidates = self.coordinator.candidate_surfaces();
        if row >= candidates.len() {
            return;
        }
        match button {
            BTN_RIGHT => self.open_context_menu(row, qh),
            BTN_LEFT => {
                if self.coordinator.select(row) {
                    self.commit_selected();
                }
            }
            _ => {}
        }
    }

    fn initialize(&mut self, qh: &QueueHandle<Self>) -> Result<(), String> {
        let seat = self.seat.clone().ok_or("wl_seat is not advertised")?;
        let compositor = self
            .compositor
            .clone()
            .ok_or("wl_compositor is not advertised")?;
        let shm = self.shm.clone().ok_or("wl_shm is not advertised")?;
        let im_manager = self
            .input_method_manager
            .clone()
            .ok_or("zwp_input_method_manager_v2 is not advertised")?;
        let vk_manager = self
            .virtual_keyboard_manager
            .clone()
            .ok_or("zwp_virtual_keyboard_manager_v1 is not advertised")?;

        // Keep these clones alive for popup creation later.
        self.compositor = Some(compositor);
        self.shm = Some(shm);
        self.virtual_keyboard = Some(vk_manager.create_virtual_keyboard(&seat, qh, ()));
        self.input_method = Some(im_manager.get_input_method(&seat, qh, ()));
        Ok(())
    }

    fn is_sensitive(&self) -> bool {
        self.content_hint & HINT_SENSITIVE != 0
            || matches!(self.content_purpose, PURPOSE_PASSWORD | PURPOSE_PIN)
    }

    fn map_content_purpose(purpose: u32) -> ContentPurpose {
        match purpose {
            5 => ContentPurpose::Url,
            6 => ContentPurpose::Email,
            PURPOSE_PASSWORD | PURPOSE_PIN => ContentPurpose::Password,
            2..=4 => ContentPurpose::Number,
            _ => ContentPurpose::Normal,
        }
    }

    fn input_method(&self) -> &zwp_input_method_v2::ZwpInputMethodV2 {
        self.input_method
            .as_ref()
            .expect("input method initialized")
    }

    fn forward_key(&self, time: u32, key: u32, state: u32) {
        if let Some(virtual_keyboard) = &self.virtual_keyboard {
            virtual_keyboard.key(time, key, state);
        }
    }

    fn update_preedit(&self) {
        let text = match self.input_mode {
            InputMode::Normal => self.coordinator.buffer().to_owned(),
            InputMode::U => format!("U+{}", self.mode_buffer),
            InputMode::V => format!("V{}", self.mode_buffer),
        };
        let cursor = text.len() as i32;
        self.input_method().set_preedit_string(text, cursor, cursor);
        self.input_method().commit(self.serial);
    }

    fn clear_composition(&mut self, update_preedit: bool) {
        self.exit_mode();
        self.context_menu = None;
        self.coordinator.clear();
        self.destroy_popup();
        if update_preedit {
            self.update_preedit();
        }
    }

    fn commit_text(&mut self, text: String) {
        if self.verbose {
            eprintln!("commit: {text:?}");
        }
        self.input_method().commit_string(text);
        self.input_method().set_preedit_string(String::new(), 0, 0);
        self.input_method().commit(self.serial);
        self.exit_mode();
        self.context_menu = None;
        self.coordinator.clear();
        self.destroy_popup();
    }

    fn commit_selected(&mut self) -> bool {
        match self.coordinator.commit_selected() {
            Some(text) => {
                self.commit_text(text);
                true
            }
            None => false,
        }
    }

    fn commit_raw(&mut self) -> bool {
        match self.coordinator.commit_raw() {
            Some(text) => {
                self.commit_text(text);
                true
            }
            None => false,
        }
    }

    fn update_popup(&mut self, qh: &QueueHandle<Self>) {
        let candidates = self.display_candidates();
        let selected = self.display_selected();
        if !self.active || self.is_sensitive() || candidates.is_empty() {
            if self.verbose {
                eprintln!(
                    "popup skipped: active={} sensitive={} candidates={}",
                    self.active,
                    self.is_sensitive(),
                    candidates.len()
                );
            }
            self.destroy_popup();
            return;
        }

        let roles = self.display_font_roles();
        let scale = self.effective_buffer_scale();
        let style = self.popup_style.scaled(scale);
        let rendered = miuni_ui::render_candidates_with_font_set(
            &candidates,
            &roles,
            selected,
            &style,
            &self.fonts,
        )
        .or_else(|| miuni_ui::render_candidates_styled(&candidates, selected, &style));
        let Some(rendered) = rendered else {
            self.destroy_popup();
            return;
        };

        let new_buffer = self.create_buffer(&rendered, qh);
        if self.popup.is_none() {
            if self.verbose {
                eprintln!(
                    "popup: {}x{} at scale {scale}",
                    rendered.width, rendered.height
                );
            }
            let compositor = self.compositor.as_ref().expect("compositor");
            let surface = compositor.create_surface(qh, ());
            let popup = self
                .input_method()
                .get_input_popup_surface(&surface, qh, ());
            self.popup = Some(PopupState {
                surface,
                popup,
                buffer: new_buffer.clone(),
            });
        }

        let popup = self.popup.as_mut().expect("popup");
        popup.surface.set_buffer_scale(scale);
        popup.surface.attach(Some(&new_buffer), 0, 0);
        popup
            .surface
            .damage_buffer(0, 0, rendered.width, rendered.height);
        popup.surface.commit();
        popup.buffer = new_buffer;
    }

    fn create_buffer(
        &self,
        rendered: &miuni_ui::RenderedPopup,
        qh: &QueueHandle<Self>,
    ) -> wl_buffer::WlBuffer {
        let bytes = rendered.argb8888_bytes();
        let mut file = tempfile::tempfile().expect("create popup shm file");
        file.write_all(&bytes).expect("write popup shm file");
        file.seek(SeekFrom::Start(0)).expect("seek popup shm file");
        let shm = self.shm.as_ref().expect("wl_shm");
        let pool = shm.create_pool(file.as_fd(), bytes.len() as i32, qh, ());
        let buffer = pool.create_buffer(
            0,
            rendered.width,
            rendered.height,
            rendered.width * 4,
            wl_shm::Format::Argb8888,
            qh,
            (),
        );
        pool.destroy();
        buffer
    }

    fn destroy_popup(&mut self) {
        self.pointer_on_popup = false;
        if let Some(popup) = self.popup.take() {
            popup.popup.destroy();
            popup.surface.destroy();
        }
    }

    fn modifier_is_active(&self, name: &str) -> bool {
        self.xkb_state
            .as_ref()
            .is_some_and(|state| state.mod_name_is_active(name, xkb::STATE_MODS_EFFECTIVE))
    }

    /// Replay a held-back Shift press (and the modifier state that came with
    /// it) before the key that proved Shift was used as a modifier.
    fn flush_pending_shift(&mut self) {
        let Some(pending) = self.pending_shift.take() else {
            return;
        };
        if let Some((depressed, latched, locked, group)) = self.pending_modifiers.take() {
            if let Some(virtual_keyboard) = &self.virtual_keyboard {
                virtual_keyboard.modifiers(depressed, latched, locked, group);
            }
        }
        self.forward_key(
            pending.time,
            pending.key,
            wayland_client::protocol::wl_keyboard::KeyState::Pressed as u32,
        );
    }

    fn current_keysym(&self, key: u32) -> Option<u32> {
        self.xkb_state
            .as_ref()
            .map(|state| state.key_get_one_sym(xkb_keycode(key)).raw())
    }

    fn current_modifiers(&self) -> Modifiers {
        let mut modifiers = Modifiers::NONE;
        if self.modifier_is_active(xkb::MOD_NAME_CTRL) {
            modifiers.insert(Modifiers::CTRL);
        }
        if self.modifier_is_active(xkb::MOD_NAME_SHIFT) {
            modifiers.insert(Modifiers::SHIFT);
        }
        if self.modifier_is_active(xkb::MOD_NAME_ALT) {
            modifiers.insert(Modifiers::ALT);
        }
        if self.modifier_is_active(xkb::MOD_NAME_LOGO) {
            modifiers.insert(Modifiers::SUPER);
        }
        modifiers
    }

    /// Switch the active 1+1+1 slot.
    ///
    /// Whatever the candidate window currently shows is committed first, so a
    /// language switch never silently drops the visible candidate.
    fn apply_slot_action(&mut self, action: SlotAction) {
        if self.mixed {
            if self.verbose {
                eprintln!("slot switch ignored in mixed mode");
            }
            return;
        }
        // Validate the switch before committing anything.
        let mut next_slots = self.slots.clone();
        let index = match next_slots.apply(action) {
            Ok(index) => index,
            Err(error) => {
                eprintln!("slot switch failed: {error}");
                return;
            }
        };

        if let Some(text) = self.coordinator.commit_pending() {
            if self.verbose {
                eprintln!("commit on switch: {text:?}");
            }
            self.commit_text(text);
        }

        self.slots = next_slots;
        self.coordinator.set_assembly(self.slots.assembly());
        self.coordinator.clear();
        self.update_preedit();
        self.destroy_popup();
        println!("[slot {}] {}", index, self.slots.active_language());
    }

    /// Returns true when the key press was consumed by the input method.
    fn handle_key_press(&mut self, _time: u32, key: u32, qh: &QueueHandle<Self>) -> bool {
        if !self.active || self.is_sensitive() {
            return false;
        }
        self.maybe_reload();

        let Some(xkb_state) = &self.xkb_state else {
            return false;
        };
        let keysym = xkb_state.key_get_one_sym(xkb_keycode(key)).raw();
        if self.verbose {
            eprintln!(
                "key: {key}, keysym: {}",
                xkb::keysym_get_name(xkb::Keysym::new(keysym))
            );
        }

        let modifiers = self.current_modifiers();
        if self.context_menu.is_some() && self.handle_context_menu_key(keysym, modifiers, qh) {
            return true;
        }
        if self.input_mode == InputMode::Normal
            && !self.coordinator.is_empty()
            && (keysym == 0xff67 || (keysym == 0xffc7 && modifiers.contains(Modifiers::SHIFT)))
        {
            let index = self.coordinator.selected_index();
            self.open_context_menu(index, qh);
            return true;
        }
        if self.input_mode == InputMode::Normal {
            if let Some(mode) =
                self.mode_bindings
                    .resolve(keysym, modifiers, self.coordinator.is_empty())
            {
                self.suppressed_release.insert(key);
                self.enter_mode(mode, qh);
                return true;
            }
        } else {
            match self.handle_mode_key(keysym, modifiers, qh) {
                ModeKeyResult::Consumed => return true,
                ModeKeyResult::Continue => {}
            }
        }

        if self.modifier_is_active(xkb::MOD_NAME_CTRL)
            || self.modifier_is_active(xkb::MOD_NAME_ALT)
            || self.modifier_is_active(xkb::MOD_NAME_LOGO)
        {
            return false;
        }

        match keysym {
            xkb::keysyms::KEY_Escape => {
                if self.coordinator.is_empty() {
                    return false;
                }
                self.clear_composition(true);
                true
            }
            xkb::keysyms::KEY_Return | xkb::keysyms::KEY_KP_Enter => {
                if self.coordinator.is_empty() {
                    return false;
                }
                self.commit_raw();
                true
            }
            xkb::keysyms::KEY_BackSpace => {
                if self.coordinator.is_empty() {
                    return false;
                }
                self.coordinator.backspace();
                if self.coordinator.is_empty() {
                    self.clear_composition(true);
                } else {
                    self.update_preedit();
                    self.update_popup(qh);
                }
                true
            }
            xkb::keysyms::KEY_Tab => {
                if self.coordinator.candidates().len() <= 1 {
                    return false;
                }
                self.coordinator.cycle_candidate();
                self.update_popup(qh);
                true
            }
            xkb::keysyms::KEY_space | xkb::keysyms::KEY_KP_Space => {
                if self.coordinator.is_empty() {
                    return false;
                }
                if let Some(text) = self.coordinator.commit_pending() {
                    self.commit_text(text);
                }
                true
            }
            keysym @ 0x31..=0x39 => {
                if self.coordinator.is_empty() {
                    return false;
                }
                let index = (keysym - 0x31) as usize;
                if self.coordinator.select(index) {
                    self.commit_selected();
                    true
                } else {
                    // Number past the candidate list: keep the text, then let
                    // the digit reach the application normally.
                    if let Some(text) = self.coordinator.commit_pending() {
                        self.commit_text(text);
                    }
                    false
                }
            }
            _ => {
                let japanese = self.slots.active_language() == LanguageId::JA;
                if let Some(ch) = char::from_u32(xkb::keysym_to_utf32(xkb::Keysym::new(keysym)))
                    .filter(|ch| ch.is_ascii_alphabetic() || (japanese && matches!(ch, '\'' | '-')))
                {
                    self.coordinator.push_char(ch);
                    self.update_preedit();
                    self.update_popup(qh);
                    return true;
                }

                if !self.coordinator.is_empty() {
                    if let Some(text) = self.coordinator.commit_pending() {
                        self.commit_text(text);
                    }
                }
                false
            }
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => match interface.as_str() {
                "wl_seat" if state.seat.is_none() => {
                    state.seat = Some(registry.bind(name, version.min(7), qh, ()));
                }
                "wl_compositor" if state.compositor.is_none() => {
                    state.compositor = Some(registry.bind(name, version.min(6), qh, ()));
                }
                "wl_output" => {
                    let output: wl_output::WlOutput = registry.bind(name, version.min(4), qh, ());
                    state.outputs.insert(name, (output, 1));
                }
                "wl_shm" if state.shm.is_none() => {
                    state.shm = Some(registry.bind(name, 1, qh, ()));
                }
                "zwp_input_method_manager_v2" if state.input_method_manager.is_none() => {
                    state.input_method_manager = Some(registry.bind(name, 1, qh, ()));
                }
                "zwp_virtual_keyboard_manager_v1" if state.virtual_keyboard_manager.is_none() => {
                    state.virtual_keyboard_manager = Some(registry.bind(name, 1, qh, ()));
                }
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                if let Some((output, _)) = state.outputs.remove(&name) {
                    if output.version() >= 3 {
                        output.release();
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
        {
            if capabilities.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            } else if !capabilities.contains(wl_seat::Capability::Pointer) {
                if let Some(pointer) = state.pointer.take() {
                    pointer.release();
                }
            }
            if !capabilities.contains(wl_seat::Capability::Keyboard) {
                eprintln!("seat has no keyboard capability");
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface,
                surface_x,
                surface_y,
                ..
            } => {
                state.pointer_on_popup = state
                    .popup
                    .as_ref()
                    .is_some_and(|popup| popup.surface.id() == surface.id());
                state.pointer_position = (surface_x, surface_y);
                state.axis_accumulator = 0.0;
            }
            wl_pointer::Event::Leave { .. } => {
                state.pointer_on_popup = false;
                state.axis_accumulator = 0.0;
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                state.pointer_position = (surface_x, surface_y);
                if state.pointer_on_popup {
                    state.handle_pointer_motion(qh);
                }
            }
            wl_pointer::Event::Button {
                button,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if state.pointer_on_popup => {
                state.handle_pointer_button(button, qh);
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(axis),
                value,
                ..
            } if state.pointer_on_popup => {
                if axis == wl_pointer::Axis::VerticalScroll {
                    state.handle_pointer_axis(value, qh);
                }
            }
            wl_pointer::Event::AxisSource { .. } | wl_pointer::Event::AxisStop { .. } => {
                state.axis_accumulator = 0.0;
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for State {
    fn event(
        state: &mut Self,
        surface: &wl_surface::WlSurface,
        event: wl_surface::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_surface::Event::PreferredBufferScale { factor } = event {
            let is_popup = state
                .popup
                .as_ref()
                .is_some_and(|popup| popup.surface.id() == surface.id());
            if is_popup {
                let factor = factor.clamp(1, 8);
                if factor != state.buffer_scale {
                    state.buffer_scale = factor;
                    state.update_popup(qh);
                }
            }
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(
        state: &mut Self,
        output: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Scale { factor } = event {
            let factor = factor.clamp(1, 8);
            let mut changed = false;
            for (stored, scale) in state.outputs.values_mut() {
                if stored.id() == output.id() && *scale != factor {
                    *scale = factor;
                    changed = true;
                }
            }
            if changed && state.popup.is_some() {
                state.update_popup(qh);
            }
        }
    }
}

impl Dispatch<zwp_input_method_v2::ZwpInputMethodV2, ()> for State {
    fn event(
        state: &mut Self,
        input_method: &zwp_input_method_v2::ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            zwp_input_method_v2::Event::Activate => {
                state.active = true;
                state.exit_mode();
                state.context_menu = None;
                state.maybe_reload();
                if state.verbose {
                    eprintln!("activate event");
                }
                state.content_hint = 0;
                state.content_purpose = 0;
                state.refresh_popup_theme();
                state.coordinator.clear();
                state.suppressed_release.clear();
                state.pending_shift = None;
                state.pending_modifiers = None;
                state.destroy_popup();
                println!("activated");
                if state.keyboard_grab.is_none() {
                    state.keyboard_grab = Some(input_method.grab_keyboard(qh, ()));
                }
            }
            zwp_input_method_v2::Event::Deactivate => {
                state.active = false;
                state.exit_mode();
                state.context_menu = None;
                state.coordinator.clear();
                state.suppressed_release.clear();
                state.pending_shift = None;
                state.pending_modifiers = None;
                state.shift_down = false;
                state.shift_tap = false;
                state.destroy_popup();
                if let Some(grab) = state.keyboard_grab.take() {
                    grab.release();
                }
                println!("deactivated");
            }
            zwp_input_method_v2::Event::SurroundingText { text, .. } => {
                state.coordinator.set_surrounding_text(text);
            }
            zwp_input_method_v2::Event::TextChangeCause { cause } => {
                let cause: u32 = cause.into();
                if cause == 1 && !state.coordinator.is_empty() {
                    state.clear_composition(true);
                }
            }
            zwp_input_method_v2::Event::ContentType { hint, purpose } => {
                let hint: u32 = hint.into();
                let purpose: u32 = purpose.into();
                state.content_hint = hint;
                state.content_purpose = purpose;
                state
                    .coordinator
                    .set_content_purpose(State::map_content_purpose(purpose));
                if state.is_sensitive() && !state.coordinator.is_empty() {
                    state.clear_composition(true);
                }
            }
            zwp_input_method_v2::Event::Done => {
                state.serial += 1;
                if state.verbose {
                    eprintln!("done event, serial={}", state.serial);
                }
                if state.demo_pending && state.active {
                    state.demo_pending = false;
                    let sample = match state.slots.active_language().as_str() {
                        "zh" => "nihao",
                        "ja" => "kani",
                        _ => "hel",
                    };
                    state.coordinator.push_text(sample);
                    state.update_preedit();
                    state.update_popup(qh);
                }
            }
            zwp_input_method_v2::Event::Unavailable => {
                eprintln!(
                    "input method unavailable: another input method is already active \
                     (usually fcitx5 or ibus); stop it and restart Miuni"
                );
                state.quit = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2, ()> for State {
    fn event(
        state: &mut Self,
        _: &zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2,
        event: zwp_input_method_keyboard_grab_v2::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            zwp_input_method_keyboard_grab_v2::Event::Keymap { format, fd, size } => {
                let mut file = File::from(fd);
                file.seek(SeekFrom::Start(0)).expect("seek keymap fd");
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes).expect("read keymap fd");
                let mut text_bytes = bytes.clone();
                while text_bytes.last() == Some(&0) {
                    text_bytes.pop();
                }
                let text = String::from_utf8(text_bytes).expect("keymap is UTF-8");
                let format: u32 = format.into();
                let keymap = xkb::Keymap::new_from_string(
                    &state.xkb_context,
                    text,
                    format,
                    xkb::KEYMAP_COMPILE_NO_FLAGS,
                )
                .expect("compile XKB keymap");
                // Report the layouts niri actually configured, so a non-US
                // keyboard or a bad xkb config is visible in the log instead
                // of silently producing the wrong keysyms.
                let layouts: Vec<String> = (0..keymap.num_layouts())
                    .map(|index| keymap.layout_get_name(index).to_owned())
                    .collect();
                state.xkb_state = Some(xkb::State::new(&keymap));
                state.xkb_keymap = Some(keymap);

                if let Some(virtual_keyboard) = &state.virtual_keyboard {
                    let mut temp = tempfile::tempfile().expect("create keymap tempfile");
                    temp.write_all(&bytes).expect("write keymap tempfile");
                    temp.seek(SeekFrom::Start(0)).expect("seek keymap tempfile");
                    virtual_keyboard.keymap(format, temp.as_fd(), size);
                }
                println!("keymap ready: layouts [{}]", layouts.join(", "));
            }
            zwp_input_method_keyboard_grab_v2::Event::Key {
                time,
                key,
                state: key_state,
                ..
            } => {
                let keysym = state.current_keysym(key);
                match key_state {
                    WEnum::Value(wayland_client::protocol::wl_keyboard::KeyState::Pressed) => {
                        let shift = keysym.is_some_and(is_shift_keysym);
                        let hold_shift = shift && state.shift_tap_mode == ShiftTapMode::Swallow;
                        if shift {
                            state.shift_down = true;
                            state.shift_tap = true;
                            if hold_shift {
                                state.pending_shift = Some(PendingShift { time, key });
                            }
                        } else if state.shift_down {
                            // Shift was used as a modifier, so it is not a tap.
                            state.shift_tap = false;
                        }

                        if !shift {
                            // A non-Shift key proves Shift was not a lone tap.
                            state.flush_pending_shift();
                        }

                        // Chord triggers are checked before normal handling so a
                        // configured chord never leaks into the application.
                        let chord = if state.mixed {
                            None
                        } else {
                            keysym.and_then(|keysym| {
                                state
                                    .bindings
                                    .resolve(&SlotTrigger::Chord {
                                        keysym,
                                        modifiers: state.current_modifiers(),
                                    })
                                    .map(|action| (keysym, action))
                            })
                        };

                        let consumed = if let Some((_, action)) = chord {
                            state.suppressed_release.insert(key);
                            state.apply_slot_action(action);
                            true
                        } else if shift {
                            // In swallow mode the press is held back, not sent.
                            hold_shift
                        } else {
                            let consumed = state.handle_key_press(time, key, qh);
                            if consumed {
                                // The application never saw the press, so it
                                // must not see the matching release either.
                                state.suppressed_release.insert(key);
                            }
                            consumed
                        };

                        if !consumed {
                            state.forward_key(
                                time,
                                key,
                                wayland_client::protocol::wl_keyboard::KeyState::Pressed as u32,
                            );
                        }
                        if let Some(xkb_state) = &mut state.xkb_state {
                            xkb_state.update_key(xkb_keycode(key), xkb::KeyDirection::Down);
                        }
                    }
                    WEnum::Value(wayland_client::protocol::wl_keyboard::KeyState::Released) => {
                        let shift = keysym.is_some_and(is_shift_keysym);
                        let shift_tap = shift && state.shift_down && state.shift_tap;
                        if shift {
                            state.shift_down = false;
                            state.shift_tap = false;
                        }

                        let pending = if shift {
                            state.pending_shift.take()
                        } else {
                            None
                        };

                        if let Some(pending) = pending {
                            if shift_tap {
                                // Complete swallow: the application never saw
                                // Shift, so drop the buffered modifier state.
                                state.pending_modifiers = None;
                            } else {
                                if let Some((depressed, latched, locked, group)) =
                                    state.pending_modifiers.take()
                                {
                                    if let Some(virtual_keyboard) = &state.virtual_keyboard {
                                        virtual_keyboard
                                            .modifiers(depressed, latched, locked, group);
                                    }
                                }
                                state.forward_key(
                                    pending.time,
                                    pending.key,
                                    wayland_client::protocol::wl_keyboard::KeyState::Pressed as u32,
                                );
                                state.forward_key(
                                    time,
                                    key,
                                    wayland_client::protocol::wl_keyboard::KeyState::Released
                                        as u32,
                                );
                            }
                        } else if state.suppressed_release.remove(&key) {
                            // The press was consumed above; swallow its release
                            // as well so the application never sees a lone key-up.
                        } else {
                            state.forward_key(
                                time,
                                key,
                                wayland_client::protocol::wl_keyboard::KeyState::Released as u32,
                            );
                        }
                        if let Some(xkb_state) = &mut state.xkb_state {
                            xkb_state.update_key(xkb_keycode(key), xkb::KeyDirection::Up);
                        }

                        if shift_tap && !state.mixed && state.input_mode == InputMode::Normal {
                            if let Some(action) = state
                                .bindings
                                .resolve(&SlotTrigger::ModifierTap(Modifier::Shift))
                            {
                                state.apply_slot_action(action);
                            }
                        }
                    }
                    _ => {}
                }
            }
            zwp_input_method_keyboard_grab_v2::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(xkb_state) = &mut state.xkb_state {
                    xkb_state.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
                if state.pending_shift.is_some() {
                    // Hold the modifier state too, otherwise the application
                    // would still learn that Shift went down.
                    state.pending_modifiers =
                        Some((mods_depressed, mods_latched, mods_locked, group));
                } else if let Some(virtual_keyboard) = &state.virtual_keyboard {
                    virtual_keyboard.modifiers(mods_depressed, mods_latched, mods_locked, group);
                }
            }
            zwp_input_method_keyboard_grab_v2::Event::RepeatInfo { .. } => {}
            _ => {}
        }
    }
}

impl Dispatch<zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2, ()> for State {
    fn event(
        _: &mut Self,
        _: &zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2,
        _: zwp_input_popup_surface_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

fn decoder_config(config: &Config) -> DecoderConfig {
    DecoderConfig {
        top_k: config.composition.max_candidates,
        language_weight_lambda: config.composition.language_weight,
        switch_penalty: config.composition.switch_penalty,
        partial_penalty: config.composition.partial_penalty,
        language_prior_lambda: config.composition.prior_weight,
        span_evidence_lambda: config.composition.span_evidence_weight,
    }
}

fn color_scheme_for(config: &Config) -> ColorScheme {
    match config.popup.theme.as_str() {
        "light" => ColorScheme::Light,
        "dark" => ColorScheme::Dark,
        _ => ColorScheme::detect(),
    }
}

/// Resolve one colour override. `0x00000000` means "use the Material 3 role".
fn themed_color(override_color: u32, themed: u32) -> u32 {
    if override_color == 0 {
        themed
    } else {
        override_color
    }
}

fn popup_style(config: &Config, scheme: ColorScheme) -> PopupStyle {
    let palette = PopupPalette::material(scheme);
    let text_override = config.popup.text;
    PopupStyle {
        char_width: config.popup.char_width,
        line_height: config.popup.line_height,
        max_width: config.popup.max_width,
        padding: config.popup.padding,
        corner_radius: config.popup.corner_radius,
        font_px: (config.popup.line_height - 4).max(10),
        scale: 1,
        background: themed_color(config.popup.background, palette.background),
        border: themed_color(config.popup.border, palette.border),
        selected: themed_color(config.popup.selected, palette.selected),
        selected_text: if text_override == 0 {
            palette.selected_text
        } else {
            text_override
        },
        text: themed_color(text_override, palette.text),
        number: if text_override == 0 {
            palette.number
        } else {
            text_override
        },
    }
}

/// Pick a font for one decoded candidate.
///
/// Japanese wins when it covers more characters than Chinese; everything else
/// (Chinese, English, digits) uses the Chinese/fallback font. This is what makes
/// two identical-looking candidates from different languages distinguishable.
fn candidate_font_role(path: &DecodedPath) -> FontRole {
    let mut chinese = 0usize;
    let mut japanese = 0usize;
    for edge in &path.edges {
        let chars = edge.surface.chars().count();
        if edge.language == LanguageId::ZH {
            chinese += chars;
        } else if edge.language == LanguageId::JA {
            japanese += chars;
        }
    }
    if japanese > chinese {
        FontRole::Japanese
    } else {
        FontRole::Chinese
    }
}

fn is_shift_keysym(keysym: u32) -> bool {
    keysym == xkb::keysyms::KEY_Shift_L || keysym == xkb::keysyms::KEY_Shift_R
}

fn has_module(language: LanguageId) -> bool {
    matches!(language.as_str(), "zh" | "ja" | "en")
}

fn build_chinese_modules(config: &Config, user_store: &UserDictStore) -> Vec<Box<dyn ImeModule>> {
    let user_words = user_store.merged_for_language("zh");
    let mut modules: Vec<Box<dyn ImeModule>> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for scheme in &config.zh.schemes {
        if seen.contains(&scheme.as_str()) {
            continue;
        }
        seen.push(scheme.as_str());
        match scheme.as_str() {
            "pinyin" => {
                let mode = if config.zh.pinyin.double_pinyin {
                    let kind =
                        DoublePinyinSchemeKind::parse(&config.zh.pinyin.double_pinyin_scheme)
                            .unwrap_or_default();
                    PinyinMode::Double(kind)
                } else {
                    PinyinMode::Full
                };
                let dictionary = load_pinyin_dictionary(&config.zh.pinyin.dictionary, &user_words);
                modules.push(Box::new(PinyinModule::with_dictionary(mode, dictionary)));
            }
            "wubi" => {
                let kind = WubiVersionKind::parse(&config.zh.wubi.version).unwrap_or_default();
                let custom_table = !config.zh.wubi.table.trim().is_empty();
                let mut dictionary = if custom_table {
                    match Dictionary::load(expand_tilde(&config.zh.wubi.table)) {
                        Ok(mut dictionary) => {
                            dictionary.retain_unified_ideographs();
                            dictionary
                        }
                        Err(error) => {
                            eprintln!(
                                "warning: cannot load wubi table {}: {error}",
                                config.zh.wubi.table
                            );
                            Dictionary::new()
                        }
                    }
                } else {
                    (*miuni_wubi::bundled_dictionary()).clone()
                };
                dictionary.merge_override(user_words.clone());
                if dictionary.is_empty() {
                    eprintln!(
                        "warning: wubi is enabled but no table or personal entries exist; \
                         pass --wubi-table PATH"
                    );
                    continue;
                }
                println!(
                    "wubi: {} rows{}",
                    dictionary.len(),
                    if custom_table {
                        format!(" from {}", config.zh.wubi.table)
                    } else {
                        " from bundled Shuishan dictionary".to_owned()
                    }
                );
                modules.push(Box::new(WubiModule::from_dictionary(
                    kind,
                    Arc::new(dictionary),
                )));
            }
            other => eprintln!("warning: unknown Chinese scheme {other:?}"),
        }
    }
    modules
}

fn load_pinyin_dictionary(path: &str, user_words: &Dictionary) -> Arc<Dictionary> {
    let builtin = miuni_pinyin::builtin_dictionary();
    let mut dictionary = (*builtin).clone();
    if !path.trim().is_empty() {
        match Dictionary::load(expand_tilde(path)) {
            Ok(extra) => {
                dictionary.merge_override(extra);
                println!("pinyin: merged {} rows from {}", dictionary.len(), path);
            }
            Err(error) => {
                eprintln!("warning: cannot load pinyin dictionary {path}: {error}");
            }
        }
    }
    if !user_words.is_empty() {
        dictionary.merge_override(user_words.clone());
    }
    Arc::new(dictionary)
}

fn build_modules(
    config: &Config,
    languages: &[LanguageId],
    user_store: &UserDictStore,
) -> Vec<Box<dyn ImeModule>> {
    let mut modules: Vec<Box<dyn ImeModule>> = Vec::new();
    let mut seen: Vec<LanguageId> = Vec::new();

    for language in languages {
        if seen.contains(language) {
            continue;
        }
        seen.push(*language);
        match language.as_str() {
            "zh" => {
                for module in build_chinese_modules(config, user_store) {
                    modules.push(if config.zh.traditional {
                        miuni_variant::wrap(module, Variant::TraditionalChinese)
                    } else {
                        module
                    });
                }
            }
            "ja" => {
                let standard =
                    RomajiStandard::parse(&config.ja.romaji_standard).unwrap_or_default();
                let mut module = RomajiModule::with_options(standard, config.ja.katakana_on_shift);
                let mut dictionary = if config.ja.dictionary.trim().is_empty() {
                    miuni_romaji::bundled_dictionary()
                } else {
                    match Dictionary::load(expand_tilde(&config.ja.dictionary)) {
                        Ok(mut dictionary) => {
                            dictionary.retain_japanese_text();
                            println!(
                                "ja: {} rows from {}",
                                dictionary.len(),
                                config.ja.dictionary
                            );
                            Arc::new(dictionary)
                        }
                        Err(error) => {
                            eprintln!(
                                "warning: cannot load Japanese dictionary {}: {error}; \
                                 falling back to the bundled Mozc dictionary",
                                config.ja.dictionary
                            );
                            miuni_romaji::bundled_dictionary()
                        }
                    }
                };
                let user_words = user_store.merged_for_language("ja");
                if !user_words.is_empty() {
                    let mut merged = (*dictionary).clone();
                    merged.merge_override(user_words);
                    dictionary = Arc::new(merged);
                }
                if !dictionary.is_empty() {
                    module = RomajiModule::with_dictionary(
                        standard,
                        config.ja.katakana_on_shift,
                        dictionary,
                    );
                }
                let module: Box<dyn ImeModule> = Box::new(module);
                modules.push(if config.ja.kyujitai {
                    miuni_variant::wrap(module, Variant::JapaneseKyujitai)
                } else {
                    module
                });
            }
            "en" => modules.push(Box::new(EnglishModule::default())),
            _ => eprintln!(
                "warning: no module for language {language}; that slot will only pass raw text"
            ),
        }
    }

    modules
}

fn parse_language(name: &str) -> Result<LanguageId, String> {
    match name.trim().to_ascii_lowercase().as_str() {
        "zh" | "zh-cn" | "chs" => Ok(LanguageId::ZH),
        "ja" | "jp" => Ok(LanguageId::JA),
        "en" => Ok(LanguageId::EN),
        "ko" | "kr" => Ok(LanguageId("ko")),
        other => Err(format!("unknown language: {other}")),
    }
}

fn parse_zh_schemes(spec: &str) -> Result<Vec<String>, String> {
    let mut schemes = Vec::new();
    for part in spec.split([',', '+']) {
        let part = part.trim().to_ascii_lowercase();
        if part.is_empty() {
            continue;
        }
        match part.as_str() {
            "both" | "all" => {
                for scheme in ["pinyin", "wubi"] {
                    if !schemes.iter().any(|item| item == scheme) {
                        schemes.push(scheme.to_owned());
                    }
                }
            }
            "pinyin" | "wubi" => {
                if !schemes.iter().any(|item| item == &part) {
                    schemes.push(part);
                }
            }
            other => return Err(format!("unknown Chinese scheme: {other}")),
        }
    }
    if schemes.is_empty() {
        return Err("--zh-scheme needs pinyin, wubi or pinyin+wubi".to_owned());
    }
    Ok(schemes)
}

fn parse_slot_languages(spec: &str) -> Result<[String; 3], String> {
    let mut languages = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        // Validate eagerly so a typo fails before the daemon starts.
        parse_language(part)?;
        languages.push(part.to_ascii_lowercase());
    }

    if languages.is_empty() {
        return Err("--slots needs at least one language".to_owned());
    }
    if languages.len() > 3 {
        return Err("--slots accepts at most 3 languages".to_owned());
    }

    // Fewer than three is allowed; the missing slots mirror the last language.
    while languages.len() < 3 {
        let last = languages.last().expect("non-empty").clone();
        languages.push(last);
    }

    Ok([
        languages[0].clone(),
        languages[1].clone(),
        languages[2].clone(),
    ])
}

fn slots_from_config(config: &Config) -> Result<SlotSet, String> {
    let languages = &config.slots.languages;
    Ok(SlotSet::new([
        parse_language(&languages[0])?,
        parse_language(&languages[1])?,
        parse_language(&languages[2])?,
    ]))
}

#[cfg(test)]
fn parse_slots(spec: &str) -> Result<SlotSet, String> {
    let languages = parse_slot_languages(spec)?;
    Ok(SlotSet::new([
        parse_language(&languages[0])?,
        parse_language(&languages[1])?,
        parse_language(&languages[2])?,
    ]))
}

wayland_client::delegate_noop!(State: ignore wl_compositor::WlCompositor);
wayland_client::delegate_noop!(State: ignore wl_shm::WlShm);
wayland_client::delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
wayland_client::delegate_noop!(State: ignore wl_buffer::WlBuffer);
wayland_client::delegate_noop!(State: ignore zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1);
wayland_client::delegate_noop!(State: ignore zwp_input_method_manager_v2::ZwpInputMethodManagerV2);
wayland_client::delegate_noop!(State: ignore zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1);

struct ConfigBootstrap {
    path: Option<PathBuf>,
    no_config: bool,
}

fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(path)
}

fn expanded_path(path: &str) -> String {
    expand_tilde(path).to_string_lossy().into_owned()
}

fn parse_config_args(args: &[String]) -> Result<ConfigBootstrap, String> {
    let mut path = None;
    let mut no_config = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--config" => {
                index += 1;
                let value = args.get(index).ok_or("--config needs a path")?;
                path = Some(expand_tilde(value));
            }
            "--no-config" => no_config = true,
            _ => {}
        }
        index += 1;
    }
    if no_config && path.is_some() {
        return Err("--config and --no-config cannot be used together".to_owned());
    }
    Ok(ConfigBootstrap { path, no_config })
}

fn print_help() {
    println!("usage: miuni-daemon [--config PATH] [--verbose] [--demo] [--slots a,b,c]");
    println!("Starts the Miuni input method on Wayland/niri.");
    println!();
    println!("1+1+1 mode:");
    println!("  --slots zh,ja,en            three independent single-language slots");
    println!("  --slot-binding shift-tap=cycle          default: cycle a -> b -> c");
    println!("  --slot-binding shift-tap=toggle:0,1     shift switches a <-> b");
    println!("  --slot-binding ctrl+space=toggle:0,2    ctrl+space switches a <-> c");
    println!("  --slot-binding alt+1=activate:1         jump to slot 1");
    println!();
    println!("Chinese:");
    println!("  --zh-scheme pinyin            full pinyin (default)");
    println!("  --zh-scheme wubi              wubi 98");
    println!("  --zh-scheme pinyin+wubi       both compete in the same slot");
    println!("  --double-pinyin               dual-key pinyin input");
    println!("  --shuangpin ziranma            natural-code double pinyin");
    println!("  --wubi 98                      wubi version (only 98)");
    println!("  --wubi-table PATH              TSV code table (overrides bundled Shuishan table)");
    println!("  --pinyin-dict PATH             extra pinyin TSV dictionary");
    println!("  --traditional                  convert Chinese candidates to Traditional Chinese");
    println!("  --no-traditional               keep Simplified Chinese (default)");
    println!();
    println!("Japanese:");
    println!("  --romaji hepburn|kunrei|nihon  romaji standard (all spellings accepted)");
    println!("  --no-katakana-shift            keep hiragana when Shift/Caps Lock is on");
    println!("  --kyujitai                     convert kanji candidates to old-style kyūjitai");
    println!("  --no-kyujitai                  keep shinjitai kanji (default)");
    println!(
        "  --font PATH                    Chinese/fallback font (default: built-in MiSans + Lorchin Sans)"
    );
    println!(
        "  --ja-font PATH                 Japanese candidate font (default: built-in Noto Sans CJK JP + Lorchin Sans)"
    );
    println!();
    println!("Assembly:");
    println!("  --assembly slots|mixed         slots = 1+1+1, mixed = weighted languages");
    println!("  --mixed zh:1.0,ja:0.8,en:1.2   enable mixed mode with weights");
    println!("  --no-reload                    disable config/dictionary hot reload");
    println!();
    println!("U/V modes:");
    println!("  --u-trigger SPEC               U mode key (default ctrl+u), e.g. alt+u or u");
    println!("  --v-trigger SPEC               V mode key (default ctrl+v), e.g. alt+v or v");
    println!("  --no-u-mode / --no-v-mode      disable U or V mode");
    println!();
    println!("Personal dictionaries:");
    println!("  --user-dict-dir PATH           personal dictionary root");
    println!("  --user-dict-name NAME          dictionary used by right-click actions");
    println!("  --no-user-dict                 disable personal dictionaries");
    println!();
    println!("Advanced:");
    println!("  --shift-tap forward   (default) forward Shift immediately; no typing delay");
    println!("  --shift-tap swallow   hold Shift until release; a lone tap is invisible");
    println!();
    println!("Config file:");
    println!("  --config PATH    load TOML (default: $XDG_CONFIG_HOME/miuni/config.toml)");
    println!("  --no-config      ignore the config file");
    println!("  --print-config   print the effective configuration as JSON");
    println!("  --print-schema   print every settable option as JSON");
    println!("  MIUNI_CONFIG     environment override for the config file path");
    println!();
    println!("--demo inserts a sample composition on activation for protocol testing.");
}

fn apply_config_overrides(args: &[String], config: &mut Config) -> Result<(), String> {
    let mut bindings: Vec<String> = Vec::new();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--config" => {
                index += 1;
                if args.get(index).is_none() {
                    return Err("--config needs a path".to_owned());
                }
            }
            "--no-config" | "--print-config" | "--print-schema" | "--help" | "-h" => {}
            "--verbose" | "-v" => config.debug.verbose = true,
            "--demo" => config.debug.demo = true,
            "--slots" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or("--slots needs a value like zh,ja,en")?;
                config.slots.languages = parse_slot_languages(value)?;
            }
            "--slot-binding" => {
                index += 1;
                bindings.push(
                    args.get(index)
                        .cloned()
                        .ok_or("--slot-binding needs <trigger>=<action>")?,
                );
            }
            "--shift-tap" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or("--shift-tap needs forward or swallow")?;
                config.slots.shift_tap = ShiftTapMode::parse(value)
                    .ok_or_else(|| format!("unknown --shift-tap value: {value}"))?;
            }
            "--zh-scheme" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or("--zh-scheme needs pinyin, wubi or pinyin+wubi")?;
                config.zh.schemes = parse_zh_schemes(value)?;
            }
            "--double-pinyin" => config.zh.pinyin.double_pinyin = true,
            "--no-double-pinyin" => config.zh.pinyin.double_pinyin = false,
            "--shuangpin" => {
                index += 1;
                let value = args.get(index).ok_or("--shuangpin needs a scheme id")?;
                let kind = DoublePinyinSchemeKind::parse(value)
                    .ok_or_else(|| format!("unknown double-pinyin scheme: {value}"))?;
                config.zh.pinyin.double_pinyin = true;
                config.zh.pinyin.double_pinyin_scheme = kind.id().to_owned();
            }
            "--wubi" => {
                index += 1;
                let value = args.get(index).ok_or("--wubi needs a version id")?;
                let kind = WubiVersionKind::parse(value)
                    .ok_or_else(|| format!("unknown wubi version: {value}"))?;
                config.zh.wubi.version = kind.id().to_owned();
            }
            "--wubi-table" => {
                index += 1;
                config.zh.wubi.table = args
                    .get(index)
                    .cloned()
                    .ok_or("--wubi-table needs a path")?;
            }
            "--pinyin-dict" => {
                index += 1;
                config.zh.pinyin.dictionary = args
                    .get(index)
                    .cloned()
                    .ok_or("--pinyin-dict needs a path")?;
            }
            "--traditional" | "--zh-traditional" => config.zh.traditional = true,
            "--no-traditional" | "--no-zh-traditional" => config.zh.traditional = false,
            "--romaji" => {
                index += 1;
                let value = args.get(index).ok_or("--romaji needs a standard id")?;
                let standard = RomajiStandard::parse(value)
                    .ok_or_else(|| format!("unknown romaji standard: {value}"))?;
                config.ja.romaji_standard = standard.id().to_owned();
            }
            "--no-katakana-shift" => config.ja.katakana_on_shift = false,
            "--kyujitai" | "--ja-kyujitai" => config.ja.kyujitai = true,
            "--no-kyujitai" | "--no-ja-kyujitai" => config.ja.kyujitai = false,
            "--assembly" => {
                index += 1;
                let value = args.get(index).ok_or("--assembly needs slots or mixed")?;
                match value.trim().to_ascii_lowercase().as_str() {
                    "slots" | "1+1+1" => config.assembly.mode = "slots".to_owned(),
                    "mixed" | "mix" => config.assembly.mode = "mixed".to_owned(),
                    other => return Err(format!("unknown assembly mode: {other}")),
                }
            }
            "--mixed" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or("--mixed needs e.g. zh:1.0,ja:0.8,en:1.2")?;
                let members: Vec<String> = value
                    .split(',')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_owned)
                    .collect();
                if members.is_empty() {
                    return Err("--mixed needs at least one language".to_owned());
                }
                config.assembly.mode = "mixed".to_owned();
                config.assembly.members = members;
            }
            "--no-reload" => config.reload.enabled = false,
            "--u-trigger" => {
                index += 1;
                config.modes.u.trigger = args
                    .get(index)
                    .cloned()
                    .ok_or("--u-trigger needs a key or chord")?;
            }
            "--v-trigger" => {
                index += 1;
                config.modes.v.trigger = args
                    .get(index)
                    .cloned()
                    .ok_or("--v-trigger needs a key or chord")?;
            }
            "--no-u-mode" => config.modes.u.enabled = false,
            "--no-v-mode" => config.modes.v.enabled = false,
            "--user-dict-dir" => {
                index += 1;
                config.user_dict.dir = args
                    .get(index)
                    .cloned()
                    .ok_or("--user-dict-dir needs a path")?;
            }
            "--user-dict-name" => {
                index += 1;
                config.user_dict.default = args
                    .get(index)
                    .cloned()
                    .ok_or("--user-dict-name needs a name")?;
            }
            "--no-user-dict" => config.user_dict.enabled = false,
            "--font" => {
                index += 1;
                config.candidates.font = args.get(index).cloned().ok_or("--font needs a path")?;
            }
            "--ja-font" => {
                index += 1;
                config.candidates.japanese_font =
                    args.get(index).cloned().ok_or("--ja-font needs a path")?;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        index += 1;
    }
    if !bindings.is_empty() {
        config.slots.bindings = bindings;
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "--help" | "-h"))
    {
        print_help();
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--print-schema") {
        print!("{}", miuni_config::schema_json());
        return Ok(());
    }

    // Precedence: built-in defaults < config file < command line.
    let bootstrap = match parse_config_args(&args) {
        Ok(bootstrap) => bootstrap,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let mut config = Config::default();
    let mut config_path: Option<PathBuf> = None;
    let mut loaded_from_file = false;
    if !bootstrap.no_config {
        let explicit = bootstrap.path.is_some();
        let from_env = std::env::var_os("MIUNI_CONFIG").is_some_and(|value| !value.is_empty());
        let default_path =
            Config::default_config_path().map(|path| expand_tilde(&path.to_string_lossy()));
        if let Some(path) = bootstrap.path.clone().or(default_path) {
            config_path = Some(path.clone());
            if path.exists() {
                match Config::load_file(&path) {
                    Ok(loaded) => {
                        config = loaded;
                        loaded_from_file = true;
                    }
                    Err(error) => {
                        eprintln!("config error: {error}");
                        std::process::exit(2);
                    }
                }
            } else if explicit || from_env {
                eprintln!("config file not found: {}", path.display());
                std::process::exit(2);
            }
        }
    }

    if let Err(error) = apply_config_overrides(&args, &mut config) {
        eprintln!("{error}");
        std::process::exit(2);
    }
    let print_config = args.iter().any(|arg| arg == "--print-config");

    let issues = config.validate();
    for issue in &issues {
        eprintln!("config warning: {}: {}", issue.path, issue.message);
    }

    if print_config {
        print!("{}", config.to_json());
        return Ok(());
    }

    match (&config_path, loaded_from_file) {
        (Some(path), true) => println!("config: {}", path.display()),
        (Some(path), false) => println!(
            "config: built-in defaults (will reload if {} appears)",
            path.display()
        ),
        (None, _) => println!("config: built-in defaults"),
    }

    let mixed = config.assembly.mode == "mixed";
    let mut slots = slots_from_config(&config)?;
    if !mixed && !has_module(slots.active_language()) {
        match slots
            .slots()
            .iter()
            .position(|language| has_module(*language))
        {
            Some(index) => {
                slots.activate(index)?;
                eprintln!(
                    "notice: active slot has no module; starting on slot {index} ({})",
                    slots.active_language()
                );
            }
            None => {
                eprintln!(
                    "notice: no module for any configured slot; falling back to en,en,en for this build"
                );
                slots = SlotSet::new([LanguageId::EN; 3]);
            }
        }
    }
    let bindings = SlotBindings::parse(&config.slots.bindings)?;

    if mixed {
        let members: Vec<String> = config
            .assembly_members()
            .unwrap_or_default()
            .iter()
            .map(|slot| format!("{}:{}", slot.language, slot.weight))
            .collect();
        println!("assembly: mixed {}", members.join(" + "));
        for language in active_languages(&config, &slots) {
            if !has_module(language) {
                eprintln!("warning: no module for {language} in mixed assembly");
            }
        }
    }
    println!(
        "zh: {:?} double-pinyin={} ({}) traditional={} | ja: {} katakana-on-shift={} kyujitai={}",
        config.zh.schemes,
        config.zh.pinyin.double_pinyin,
        config.zh.pinyin.double_pinyin_scheme,
        config.zh.traditional,
        config.ja.romaji_standard,
        config.ja.katakana_on_shift,
        config.ja.kyujitai
    );

    let conn = Connection::connect_to_env()?;
    let mut event_queue = conn.new_event_queue();
    let qh = event_queue.handle();
    let display = conn.display();
    let _registry = display.get_registry(&qh, ());

    let mut state = State::new(config, config_path, args.clone(), slots, bindings)?;
    event_queue.roundtrip(&mut state)?;
    state.initialize(&qh)?;

    let slots = state.slots.slots();
    println!(
        "Miuni ready. slots: {} | {} | {} (active {})",
        slots[0],
        slots[1],
        slots[2],
        state.slots.active_language()
    );
    for binding in state.bindings.bindings() {
        println!("  {:?} -> {:?}", binding.trigger, binding.action);
    }
    println!("Space: complete/commit, Tab: next candidate, Enter: raw commit, Esc: cancel");
    println!("shift-tap mode: {:?}", state.shift_tap_mode);
    for (label, renderer, fallback) in [
        (
            "zh",
            state.fonts.primary(),
            "not found; ASCII bitmap fallback (set --font PATH)",
        ),
        (
            "ja",
            state.fonts.japanese(),
            "not found; falls back to the Chinese font",
        ),
    ] {
        match renderer {
            Some(renderer) => println!(
                "candidate font {label}: {} (collection index {})",
                renderer.path().display(),
                renderer.collection_index()
            ),
            None => println!("candidate font {label}: {fallback}"),
        }
    }

    while !state.quit {
        event_queue.blocking_dispatch(&mut state)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use miuni_module::{Completion, LatticeEdge};

    #[test]
    fn input_method_evdev_keycodes_use_the_xkb_offset() {
        // The grab sends evdev codes; xkbcommon wants evdev + 8.
        assert_eq!(xkb_keycode(30).raw(), 38); // KEY_A -> XKB 'a'
        assert_eq!(xkb_keycode(42).raw(), 50); // KEY_LEFTSHIFT -> Shift_L
        assert_eq!(xkb_keycode(2).raw(), 10); // KEY_1 -> XKB '1'
    }

    fn decoded_path(edges: &[(LanguageId, &str)]) -> DecodedPath {
        DecodedPath {
            edges: edges
                .iter()
                .map(|(language, surface)| {
                    LatticeEdge::new(
                        0,
                        0,
                        miuni_core::ModuleId("test"),
                        *language,
                        *surface,
                        0.0,
                        Completion::Complete,
                    )
                })
                .collect(),
            cost: 0.0,
        }
    }

    #[test]
    fn candidate_font_roles_follow_the_decoded_language() {
        assert_eq!(
            candidate_font_role(&decoded_path(&[(LanguageId::ZH, "直")])),
            FontRole::Chinese
        );
        assert_eq!(
            candidate_font_role(&decoded_path(&[(LanguageId::JA, "直")])),
            FontRole::Japanese
        );
        assert_eq!(
            candidate_font_role(&decoded_path(&[(LanguageId::EN, "hello")])),
            FontRole::Chinese
        );
        // A Japanese-heavy mixed path uses the Japanese face.
        assert_eq!(
            candidate_font_role(&decoded_path(&[
                (LanguageId::ZH, "中"),
                (LanguageId::JA, "日本語"),
            ])),
            FontRole::Japanese
        );
    }

    #[test]
    fn maps_password_purposes() {
        assert_eq!(
            State::map_content_purpose(PURPOSE_PASSWORD),
            ContentPurpose::Password
        );
        assert_eq!(
            State::map_content_purpose(PURPOSE_PIN),
            ContentPurpose::Password
        );
        assert_eq!(State::map_content_purpose(5), ContentPurpose::Url);
    }

    #[test]
    fn slots_parse_and_pad() {
        let slots = parse_slots("zh,ja,en").expect("valid slots");
        assert_eq!(
            slots.slots(),
            &[LanguageId::ZH, LanguageId::JA, LanguageId::EN]
        );

        let padded = parse_slots("ko").expect("valid slots");
        assert_eq!(padded.slots(), &[LanguageId("ko"); 3]);

        assert!(parse_slots("zh,ja,en,ko").is_err());
        assert!(parse_slots("xx").is_err());
    }

    #[test]
    fn default_slot_binding_cycles_and_custom_bindings_parse() {
        let default = SlotBindings::default_cycle();
        assert!(
            default
                .resolve(&SlotTrigger::ModifierTap(Modifier::Shift))
                .is_some()
        );

        let custom = SlotBindings::parse(&[
            "shift-tap=toggle:0,1".to_owned(),
            "ctrl+space=toggle:0,2".to_owned(),
        ])
        .expect("valid bindings");
        assert_eq!(custom.bindings().len(), 2);
    }

    #[test]
    fn sensitive_hint_disables_composition() {
        let mut state = State::new(
            Config::default(),
            None,
            Vec::new(),
            SlotSet::new([LanguageId::EN; 3]),
            SlotBindings::default(),
        )
        .expect("state");
        assert!(!state.is_sensitive());
        state.content_hint = HINT_SENSITIVE;
        assert!(state.is_sensitive());
        state.content_hint = 0;
        state.content_purpose = PURPOSE_PASSWORD;
        assert!(state.is_sensitive());
    }

    #[test]
    fn zh_scheme_specs_build_the_expected_module_sets() {
        assert_eq!(
            parse_zh_schemes("pinyin").unwrap(),
            vec!["pinyin".to_owned()]
        );
        assert_eq!(parse_zh_schemes("wubi").unwrap(), vec!["wubi".to_owned()]);
        assert_eq!(
            parse_zh_schemes("pinyin+wubi").unwrap(),
            vec!["pinyin".to_owned(), "wubi".to_owned()]
        );
        assert_eq!(
            parse_zh_schemes("both").unwrap(),
            vec!["pinyin".to_owned(), "wubi".to_owned()]
        );
        assert!(parse_zh_schemes("cangjie").is_err());
    }

    #[test]
    fn default_slots_get_chinese_japanese_and_english_modules() {
        let config = Config::default();
        let modules = build_modules(
            &config,
            &[LanguageId::ZH, LanguageId::JA, LanguageId::EN],
            &UserDictStore::default(),
        );
        let languages: Vec<_> = modules
            .iter()
            .map(|module| module.descriptor().language)
            .collect();
        assert_eq!(
            languages,
            vec![LanguageId::ZH, LanguageId::JA, LanguageId::EN]
        );
        assert_eq!(modules[0].descriptor().id.as_str(), "zh-pinyin");
        assert_eq!(modules[1].descriptor().id.as_str(), "ja-romaji");
    }

    #[test]
    fn wubi_without_a_custom_table_uses_bundled_shuishan_dictionary() {
        let mut config = Config::default();
        config.zh.schemes = vec!["wubi".to_owned()];
        let modules = build_modules(&config, &[LanguageId::ZH; 3], &UserDictStore::default());
        assert_eq!(modules.len(), 1);
        assert_eq!(modules[0].descriptor().id.as_str(), "zh-wubi");
    }

    #[test]
    fn config_args_parse_config_and_no_config() {
        let args = vec!["--config".to_owned(), "/tmp/miuni.toml".to_owned()];
        let bootstrap = parse_config_args(&args).expect("valid");
        assert_eq!(bootstrap.path, Some(PathBuf::from("/tmp/miuni.toml")));
        assert!(!bootstrap.no_config);

        let args = vec!["--no-config".to_owned()];
        let bootstrap = parse_config_args(&args).expect("valid");
        assert!(bootstrap.no_config);
        assert!(bootstrap.path.is_none());

        let args = vec!["--config".to_owned()];
        assert!(parse_config_args(&args).is_err());

        let args = vec![
            "--config".to_owned(),
            "/tmp/miuni.toml".to_owned(),
            "--no-config".to_owned(),
        ];
        assert!(parse_config_args(&args).is_err());
    }

    #[test]
    fn mixed_mode_builds_all_three_modules_and_weighted_assembly() {
        let mut config = Config::default();
        config.assembly.mode = "mixed".to_owned();
        config.assembly.members = vec![
            "zh:1.0".to_owned(),
            "ja:0.8".to_owned(),
            "en:1.2".to_owned(),
        ];
        let slots = SlotSet::new([LanguageId::EN; 3]);
        assert_eq!(
            active_languages(&config, &slots),
            vec![LanguageId::ZH, LanguageId::JA, LanguageId::EN]
        );
        let mut coordinator =
            coordinator_for(&config, &slots, &UserDictStore::default()).expect("mixed coordinator");
        assert_eq!(coordinator.assembly().weight_of(LanguageId::JA), Some(0.8));
        coordinator.push_text("wohello");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("我hello"));
    }

    #[test]
    fn mode_bindings_default_and_single_key() {
        let mut config = Config::default();
        let bindings = ModeBindings::from_config(&config).expect("defaults");
        assert_eq!(
            bindings.resolve(u32::from(b'u'), Modifiers::CTRL, false),
            Some(InputMode::U)
        );
        assert_eq!(
            bindings.resolve(u32::from(b'U'), Modifiers::CTRL, false),
            Some(InputMode::U)
        );
        assert_eq!(
            bindings.resolve(u32::from(b'v'), Modifiers::CTRL, false),
            Some(InputMode::V)
        );
        assert_eq!(
            bindings.resolve(u32::from(b'u'), Modifiers::NONE, true),
            None
        );

        config.modes.u.trigger = "u".to_owned();
        let bindings = ModeBindings::from_config(&config).expect("single key");
        assert_eq!(
            bindings.resolve(u32::from(b'u'), Modifiers::NONE, true),
            Some(InputMode::U)
        );
        assert_eq!(
            bindings.resolve(u32::from(b'u'), Modifiers::NONE, false),
            None
        );
    }

    #[test]
    fn mode_bindings_reject_modifier_taps() {
        let mut config = Config::default();
        config.modes.u.trigger = "shift-tap".to_owned();
        assert!(ModeBindings::from_config(&config).is_err());
    }

    #[test]
    fn hot_reload_replaces_config_when_the_file_changes() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.toml");
        std::fs::write(&path, "[slots]\nshift_tap = \"forward\"\n").expect("write");
        let config = Config::load_file(&path).expect("load");
        let slots = slots_from_config(&config).expect("slots");
        let bindings = SlotBindings::parse(&config.slots.bindings).expect("bindings");
        let mut state =
            State::new(config, Some(path.clone()), Vec::new(), slots, bindings).expect("state");
        assert_eq!(state.shift_tap_mode, ShiftTapMode::Forward);

        // Different length guarantees a different mtime stamp even on
        // filesystems with coarse timestamps.
        std::fs::write(&path, "[slots]\nshift_tap = \"swallow\"\n# changed\n").expect("write");
        state.maybe_reload();
        assert_eq!(state.shift_tap_mode, ShiftTapMode::Swallow);
    }

    #[test]
    fn japanese_dictionary_is_used_by_the_module() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("ja.tsv");
        std::fs::write(&path, "かに\t蟹\t100\nかんじ\t漢字\t200\n").expect("write");
        let mut config = Config::default();
        config.ja.dictionary = path.display().to_string();
        let slots = SlotSet::new([LanguageId::JA; 3]);
        let mut coordinator =
            coordinator_for(&config, &slots, &UserDictStore::default()).expect("coordinator");
        coordinator.push_text("kani");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("蟹"));
        coordinator.clear();
        coordinator.push_text("kanji");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("漢字"));
    }

    #[test]
    fn personal_dictionary_overrides_pinyin_ranking() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut store = UserDictStore::load(directory.path());
        store.ensure("personal", "zh").expect("create");
        store.add("personal", "nihao", "自定义", 1).expect("add");

        let config = Config::default();
        let slots = SlotSet::new([LanguageId::ZH; 3]);
        let mut coordinator = coordinator_for(&config, &slots, &store).expect("coordinator");
        coordinator.push_text("nihao");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("自定义"));
    }

    #[test]
    fn context_menu_labels_and_row_math() {
        let mut config = Config::default();
        config.user_dict.enabled = false;
        let slots = SlotSet::new([LanguageId::EN; 3]);
        let bindings = SlotBindings::parse(&config.slots.bindings).expect("bindings");
        let mut state = State::new(config, None, Vec::new(), slots, bindings).expect("state");
        state.context_menu = Some(ContextMenu {
            candidate: "你好".to_owned(),
            selected: 1,
        });
        assert_eq!(
            state.display_candidates(),
            vec!["删除「你好」".to_owned(), "置顶「你好」".to_owned()]
        );
        assert_eq!(state.display_selected(), 1);
        assert_eq!(
            state.popup_row(
                (state.popup_style.padding + state.popup_style.line_height) as f64 + 0.5
            ),
            Some(1)
        );
        assert_eq!(state.popup_row(0.0), None);
    }

    #[test]
    fn wheel_selection_moves_and_clamps() {
        let mut config = Config::default();
        config.user_dict.enabled = false;
        let slots = SlotSet::new([LanguageId::EN; 3]);
        let bindings = SlotBindings::parse(&config.slots.bindings).expect("bindings");
        let mut state = State::new(config, None, Vec::new(), slots, bindings).expect("state");

        state.context_menu = Some(ContextMenu {
            candidate: "你好".to_owned(),
            selected: 0,
        });
        assert!(state.scroll_selection(1));
        assert_eq!(state.display_selected(), 1);
        assert!(!state.scroll_selection(1), "clamps at the last row");
        assert_eq!(state.display_selected(), 1);
        assert!(state.scroll_selection(-1));
        assert_eq!(state.display_selected(), 0);
        assert!(!state.scroll_selection(-1), "clamps at the first row");

        state.context_menu = None;
        state.input_mode = InputMode::V;
        state.mode_candidates = vec!["①".to_owned(), "②".to_owned(), "③".to_owned()];
        state.mode_selected = 1;
        assert!(state.scroll_selection(1));
        assert_eq!(state.mode_selected, 2);
        assert!(!state.scroll_selection(1));
        assert!(state.scroll_selection(-1));
        assert_eq!(state.mode_selected, 1);
    }

    #[test]
    fn system_words_are_protected_from_personal_actions() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut config = Config::default();
        config.user_dict.dir = directory.path().display().to_string();
        config.user_dict.default = "personal".to_owned();
        let slots = SlotSet::new([LanguageId::ZH; 3]);
        let bindings = SlotBindings::parse(&config.slots.bindings).expect("bindings");
        let mut state = State::new(config, None, Vec::new(), slots, bindings).expect("state");

        state.apply_candidate_action("你好", CandidateAction::Promote);
        assert!(!state.user_store.contains_surface("你好"));

        // Not a word in the bundled lexicons: it is assembled from single-char
        // edges, so 置顶/删除 operate on the personal dictionary.
        state.coordinator.push_text("fofofo");
        assert_eq!(
            state.coordinator.selected_surface().as_deref(),
            Some("佛佛佛")
        );
        state.apply_candidate_action("佛佛佛", CandidateAction::Promote);
        assert!(state.user_store.contains_surface("佛佛佛"));
        assert_eq!(
            state.coordinator.selected_surface().as_deref(),
            Some("佛佛佛")
        );

        state.apply_candidate_action("佛佛佛", CandidateAction::Delete);
        assert!(!state.user_store.contains_surface("佛佛佛"));
    }

    #[test]
    fn traditional_chinese_switch_converts_candidates() {
        let mut config = Config::default();
        config.zh.traditional = true;
        let slots = SlotSet::new([LanguageId::ZH; 3]);
        let mut coordinator =
            coordinator_for(&config, &slots, &UserDictStore::default()).expect("coordinator");

        coordinator.push_text("zhongguo");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("中國"));

        coordinator.clear();
        coordinator.push_text("toufa");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("頭髮"));
    }

    #[test]
    fn kyujitai_switch_converts_japanese_kanji() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("ja.tsv");
        std::fs::write(&path, "がっこう\t学校\t100\n").expect("write");
        let mut config = Config::default();
        config.ja.dictionary = path.display().to_string();
        let slots = SlotSet::new([LanguageId::JA; 3]);

        let mut plain =
            coordinator_for(&config, &slots, &UserDictStore::default()).expect("coordinator");
        plain.push_text("gakkou");
        assert_eq!(plain.selected_surface().as_deref(), Some("学校"));

        config.ja.kyujitai = true;
        let mut old =
            coordinator_for(&config, &slots, &UserDictStore::default()).expect("coordinator");
        old.push_text("gakkou");
        assert_eq!(old.selected_surface().as_deref(), Some("學校"));
    }

    #[test]
    fn variant_cli_flags_toggle_the_options() {
        let mut config = Config::default();
        apply_config_overrides(
            &["--traditional".to_owned(), "--kyujitai".to_owned()],
            &mut config,
        )
        .expect("enable variants");
        assert!(config.zh.traditional);
        assert!(config.ja.kyujitai);

        apply_config_overrides(
            &["--no-traditional".to_owned(), "--no-kyujitai".to_owned()],
            &mut config,
        )
        .expect("disable variants");
        assert!(!config.zh.traditional);
        assert!(!config.ja.kyujitai);
    }

    #[test]
    fn wubi_table_loads_from_disk() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("wubi.tsv");
        std::fs::write(&path, "wqiy\t你\t1\ntrxy\t我\t1\n").expect("write table");

        let mut config = Config::default();
        config.zh.schemes = vec!["wubi".to_owned()];
        config.zh.wubi.table = path.display().to_string();
        let modules = build_modules(&config, &[LanguageId::ZH; 3], &UserDictStore::default());
        assert_eq!(modules.len(), 1);
        assert_eq!(modules[0].descriptor().id.as_str(), "zh-wubi");
    }

    #[test]
    fn popup_style_uses_material_colours_until_overridden() {
        let config = Config::default();
        let light = PopupPalette::material(ColorScheme::Light);
        let dark = PopupPalette::material(ColorScheme::Dark);
        assert_eq!(
            popup_style(&config, ColorScheme::Light).background,
            light.background
        );
        assert_eq!(popup_style(&config, ColorScheme::Dark).text, dark.text);
        assert_ne!(light.background, dark.background);

        let mut config = Config::default();
        config.popup.background = 0xff12_3456;
        config.popup.text = 0xffab_cdef;
        let style = popup_style(&config, ColorScheme::Light);
        assert_eq!(style.background, 0xff12_3456);
        assert_eq!(style.text, 0xffab_cdef);
        assert_eq!(style.selected_text, 0xffab_cdef);
    }
}
