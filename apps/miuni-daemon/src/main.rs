use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    os::fd::{AsFd, AsRawFd},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, UNIX_EPOCH},
};

use miuni_config::{Config, PROFILE_COUNT, ProfileKind};
use miuni_core::{
    ContentPurpose, LanguageId, Modifier, Modifiers, ShiftTapMode, SlotAction, SlotBindings,
    SlotConfigError, SlotSet, SlotTrigger,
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
use miuni_xim::{BackendEvent, InputStyle, PopupEvent as XimPopupEvent, XimFocus, XimKeyEvent};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum,
    protocol::{
        wl_buffer, wl_compositor, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
        wl_surface,
    },
};
use xkbcommon::xkb;

mod modes;
mod steam_config;
mod xwayland;

use xwayland::{XWaylandOptions, XWaylandRuntime};

const PURPOSE_PASSWORD: u32 = 8;
const PURPOSE_PIN: u32 = 9;
const HINT_SENSITIVE: u32 = 0x80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveFrontend {
    Wayland,
    Xim,
}

#[derive(Clone, Copy, Debug)]
struct XimPopupGeometry {
    scale: f64,
    preedit_rows: usize,
}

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

/// A physical key that is currently held down and eligible for key repeat.
#[derive(Clone, Copy, Debug)]
struct HeldKey {
    key: u32,
    time: u32,
    next_repeat: Instant,
    interval: Duration,
}

/// Client-side key repeat driven by `zwp_input_method_keyboard_grab_v2.repeat_info`.
///
/// Wayland leaves key repetition to the keyboard grab owner, so without this a
/// held Backspace only ever produces a single press.
#[derive(Clone, Debug, Default)]
struct KeyRepeat {
    rate: u32,
    delay: Duration,
    held: Option<HeldKey>,
}

impl KeyRepeat {
    fn configure(&mut self, rate: i32, delay: i32) {
        self.rate = u32::try_from(rate).unwrap_or(0);
        self.delay = Duration::from_millis(u64::try_from(delay).unwrap_or(0));
        if self.rate == 0 {
            self.held = None;
        } else if let Some(held) = &mut self.held {
            held.interval = Duration::from_secs_f64(1.0 / self.rate as f64);
        }
    }

    fn press(&mut self, time: u32, key: u32, now: Instant) {
        if self.rate == 0 {
            self.held = None;
            return;
        }
        self.held = Some(HeldKey {
            key,
            time,
            next_repeat: now + self.delay,
            interval: Duration::from_secs_f64(1.0 / self.rate as f64),
        });
    }

    fn release(&mut self, key: u32) {
        if self.held.is_some_and(|held| held.key == key) {
            self.held = None;
        }
    }

    fn cancel(&mut self) {
        self.held = None;
    }

    fn deadline(&self) -> Option<Instant> {
        self.held.map(|held| held.next_repeat)
    }

    fn take_due(&mut self, now: Instant) -> Option<(u32, u32)> {
        let held = self.held?;
        if now < held.next_repeat {
            return None;
        }
        if let Some(held) = &mut self.held {
            held.next_repeat += held.interval;
            if held.next_repeat <= now {
                held.next_repeat = now + held.interval;
            }
        }
        Some((held.time, held.key))
    }
}

/// Visible candidate range for the page containing `selected`.
///
/// `selected` is clamped into the candidate list; an empty list produces an
/// empty range. The configured page size is always at least one.
fn candidate_page_bounds(total: usize, selected: usize, page_size: usize) -> (usize, usize) {
    if total == 0 {
        return (0, 0);
    }
    let page_size = page_size.max(1);
    let selected = selected.min(total - 1);
    let start = (selected / page_size) * page_size;
    let end = (start + page_size).min(total);
    (start, end)
}

/// Selected index after moving `direction` pages, or `None` when already at
/// the first/last page. The first candidate of the destination page is selected.
fn candidate_page_target(
    total: usize,
    selected: usize,
    page_size: usize,
    direction: isize,
) -> Option<usize> {
    if total == 0 || direction == 0 {
        return None;
    }
    let page_size = page_size.max(1);
    let selected = selected.min(total - 1);
    let current_page = selected / page_size;
    let target_page = current_page.checked_add_signed(direction)?;
    let start = target_page.checked_mul(page_size)?;
    (start < total).then_some(start)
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
        let keysym = normalize_letter_keysym(keysym);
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

    fn uses_leader(&self, leader: u32, modifiers: Modifiers) -> bool {
        let leader = normalize_letter_keysym(leader);
        [self.u, self.v].into_iter().flatten().any(|trigger| {
            matches!(
                trigger,
                SlotTrigger::LeaderChord {
                    leader: trigger_leader,
                    modifiers: trigger_modifiers,
                    ..
                } if trigger_leader == leader && trigger_modifiers == modifiers
            )
        })
    }

    fn resolve_leader(&self, leader: u32, keysym: u32, modifiers: Modifiers) -> Option<InputMode> {
        let pressed = SlotTrigger::LeaderChord {
            leader: normalize_letter_keysym(leader),
            keysym: normalize_letter_keysym(keysym),
            modifiers,
        };
        if self.u == Some(pressed) {
            return Some(InputMode::U);
        }
        if self.v == Some(pressed) {
            return Some(InputMode::V);
        }
        None
    }
}

fn normalize_letter_keysym(keysym: u32) -> u32 {
    if (u32::from(b'A')..=u32::from(b'Z')).contains(&keysym) {
        keysym + u32::from(b'a' - b'A')
    } else {
        keysym
    }
}

#[derive(Clone, Copy, Debug)]
enum LeaderTrigger {
    Mode(InputMode),
    Profile(SlotAction),
    Slot(SlotAction),
}

#[derive(Clone, Copy, Debug)]
struct PendingLeader {
    key: u32,
    time: u32,
    keysym: u32,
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
    xkb_keymap_generation: u64,
    xwayland: XWaylandRuntime,
    xim_focus: Option<XimFocus>,
    /// Whether keys from the focused XIM input context should be composed.
    ///
    /// XIM clients such as Wine create one focused IC for the whole game
    /// window, even when no text field is active.  Keep XIM in passthrough
    /// mode by default; a reported caret anchor or the Super+Space toggle
    /// enables composition for the current focus.  Native Wayland input is
    /// unaffected and stays active whenever the compositor activates it.
    xim_capture: bool,
    /// Super press held back while deciding whether it starts Super+Space.
    xim_toggle_super: Option<XimKeyEvent>,
    /// Keys consumed by Super+Space whose auto-repeat presses stay swallowed
    /// until their matching release arrives.
    xim_toggle_held: HashSet<u32>,
    xim_xkb_context: xkb::Context,
    xim_xkb_state: Option<xkb::State>,
    xim_xkb_generation: Option<u64>,
    xim_shift_down: bool,
    xim_shift_tap: bool,
    /// X11 core modifier bits we have observed pressed on the XIM path.
    ///
    /// XKeyEvent.state from synthetic forwarders (XTest, some remote X11
    /// bridges) can omit modifiers that are actually held, so we track the
    /// modifier keys ourselves and merge them with the server-provided state.
    xim_mod_mask: u16,
    /// Normalized X11 modifier byte for the key event currently being handled.
    xim_event_state: u16,
    xim_pending_event: Option<XimKeyEvent>,
    xim_pending_leader_event: Option<XimKeyEvent>,
    xim_popup_geom: Option<XimPopupGeometry>,
    /// Last X11 key release, used to recognize release/press auto-repeat pairs.
    xim_last_release: Option<(u32, u32)>,

    config: Config,
    config_path: Option<PathBuf>,
    cli_args: Vec<String>,
    profiles: [RuntimeProfile; PROFILE_COUNT],
    profile_active: usize,
    profile_bindings: SlotBindings,
    watched: Vec<WatchedFile>,
    user_store: UserDictStore,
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
    /// Active state in 2+1 mode: 0 = mixed pair (slots 0+1), 1 = single (slot 2).
    pair_active: usize,
    bindings: SlotBindings,
    shift_down: bool,
    shift_tap: bool,
    shift_tap_mode: ShiftTapMode,
    pending_shift: Option<PendingShift>,
    pending_modifiers: Option<(u32, u32, u32, u32)>,
    pending_leader: Option<PendingLeader>,
    repeat: KeyRepeat,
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

/// Parsed runtime view of one of the three customizable input modes.
#[derive(Clone, Debug)]
struct RuntimeProfile {
    kind: ProfileKind,
    languages: Vec<LanguageId>,
}

fn profiles_from_config(config: &Config) -> Result<[RuntimeProfile; PROFILE_COUNT], String> {
    let mut profiles: Vec<RuntimeProfile> = Vec::with_capacity(PROFILE_COUNT);
    for index in 0..PROFILE_COUNT {
        profiles.push(RuntimeProfile {
            kind: config.profile_kind(index)?,
            languages: config.profile_languages(index)?,
        });
    }
    profiles
        .try_into()
        .map_err(|_| "expected three input modes".to_owned())
}

fn slots_for_profile(profile: &RuntimeProfile) -> SlotSet {
    let fallback = LanguageId::EN;
    let first = profile.languages.first().copied().unwrap_or(fallback);
    let second = profile.languages.get(1).copied().unwrap_or(first);
    let third = profile.languages.get(2).copied().unwrap_or(second);
    SlotSet::new([first, second, third])
}

/// Union of languages used by all profiles, so one coordinator can switch modes
/// without rebuilding modules.
fn active_languages(config: &Config) -> Vec<LanguageId> {
    let mut languages = Vec::new();
    for index in 0..PROFILE_COUNT {
        if let Ok(profile_languages) = config.profile_languages(index) {
            for language in profile_languages {
                if !languages.contains(&language) {
                    languages.push(language);
                }
            }
        }
    }
    languages
}

fn coordinator_for_profile(
    config: &Config,
    user_store: &UserDictStore,
    profile_index: usize,
    internal_active: usize,
) -> Result<Coordinator, String> {
    let assembly = config.profile_assembly(profile_index, internal_active)?;
    let languages = active_languages(config);
    let mut coordinator = Coordinator::new(build_modules(config, &languages, user_store));
    coordinator.set_assembly(assembly);
    coordinator.set_decoder_config(decoder_config(config));
    Ok(coordinator)
}

/// Apply a slot action to the two states of `2+1` mode: 0 = mixed pair,
/// 1 = alternate single language.
fn apply_pair_slot_action(active: usize, action: SlotAction) -> Result<usize, SlotConfigError> {
    let validate = |index: usize| {
        if index >= 2 {
            Err(SlotConfigError::InvalidSlot(index))
        } else {
            Ok(index)
        }
    };
    match action {
        SlotAction::Cycle => Ok((active + 1) % 2),
        SlotAction::Activate(index) => validate(index),
        SlotAction::Toggle { first, second } => {
            let first = validate(first)?;
            let second = validate(second)?;
            if first == second {
                return Err(SlotConfigError::ToggleNeedsTwoSlots(first, second));
            }
            Ok(if active == second { first } else { second })
        }
    }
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
        bindings: SlotBindings,
    ) -> Result<Self, String> {
        let user_store = load_user_store(&config);
        let profiles = profiles_from_config(&config)?;
        let profile_bindings =
            SlotBindings::parse(&config.profiles.bindings).map_err(|error| error.to_string())?;
        let coordinator = coordinator_for_profile(&config, &user_store, 0, 0)?;
        let slots = slots_for_profile(&profiles[0]);
        let mode_bindings = ModeBindings::from_config(&config)?;
        let watched = watched_files(&config, config_path.as_deref(), &user_store);
        let color_scheme = color_scheme_for(&config);
        let style = popup_style(&config, color_scheme);
        let xwayland_options = XWaylandOptions::from_args(&cli_args, config.debug.verbose)?;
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
            xkb_keymap_generation: 0,
            xwayland: XWaylandRuntime::new(&xwayland_options, config.debug.verbose),
            xim_focus: None,
            xim_capture: false,
            xim_toggle_super: None,
            xim_toggle_held: HashSet::new(),
            xim_xkb_context: xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
            xim_xkb_state: None,
            xim_xkb_generation: None,
            xim_shift_down: false,
            xim_shift_tap: false,
            xim_mod_mask: 0,
            xim_event_state: 0,
            xim_pending_event: None,
            xim_pending_leader_event: None,
            xim_popup_geom: None,
            xim_last_release: None,
            config: config.clone(),
            config_path,
            cli_args,
            profiles,
            profile_active: 0,
            profile_bindings,
            watched,
            user_store,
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
            pair_active: 0,
            bindings,
            shift_down: false,
            shift_tap: false,
            shift_tap_mode: config.slots.shift_tap,
            pending_shift: None,
            pending_modifiers: None,
            pending_leader: None,
            repeat: KeyRepeat::default(),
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
        let previous_profile = self.profile_active.min(PROFILE_COUNT - 1);
        let previous_kind = self.profiles[previous_profile].kind;
        let previous_internal = if previous_kind == ProfileKind::PairPlusOne {
            self.pair_active
        } else {
            self.slots.active_index()
        };
        let profiles = profiles_from_config(&config)?;
        let profile_bindings =
            SlotBindings::parse(&config.profiles.bindings).map_err(|error| error.to_string())?;
        let bindings =
            SlotBindings::parse(&config.slots.bindings).map_err(|error| error.to_string())?;
        let mode_bindings = ModeBindings::from_config(&config)?;
        let user_store = load_user_store(&config);
        let profile_active = previous_profile;
        let internal_active = if profiles[profile_active].kind == previous_kind {
            previous_internal
        } else {
            0
        };
        let coordinator =
            coordinator_for_profile(&config, &user_store, profile_active, internal_active)?;

        if self.input_active() {
            if let Some(text) = self.coordinator.commit_pending() {
                self.commit_text(text);
            }
        }

        self.coordinator = coordinator;
        self.profiles = profiles;
        self.profile_active = profile_active;
        self.profile_bindings = profile_bindings;
        self.slots = slots_for_profile(&self.profiles[profile_active]);
        self.pair_active = 0;
        match self.profiles[profile_active].kind {
            ProfileKind::Slots => {
                let _ = self.slots.activate(internal_active.min(2));
            }
            ProfileKind::PairPlusOne => {
                self.pair_active = internal_active.min(1);
            }
            ProfileKind::Pair | ProfileKind::Mixed => {}
        }
        self.bindings = bindings;
        self.mode_bindings = mode_bindings;
        self.user_store = user_store;
        self.context_menu = None;
        self.exit_mode();
        self.shift_tap_mode = config.slots.shift_tap;
        self.color_scheme = color_scheme_for(&config);
        self.popup_style = popup_style(&config, self.color_scheme);
        self.theme_checked = Instant::now();
        self.fonts = miuni_ui::FontSet::discover(
            Some(&expanded_path(&config.candidates.font)),
            Some(&expanded_path(&config.candidates.japanese_font)),
        );
        self.verbose = config.debug.verbose;
        self.xwayland.set_verbose(self.verbose);
        self.demo_pending = false;
        self.pending_leader = None;
        self.repeat.cancel();
        self.watched = watched_files(&config, self.config_path.as_deref(), &self.user_store);
        self.config = config;
        self.destroy_popup();
        if self.input_active() {
            self.update_preedit();
        }
        println!(
            "config reloaded: mode {} ({})",
            self.profile_active + 1,
            self.current_kind().as_str()
        );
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

    /// Which input frontend currently owns key focus.
    ///
    /// Native Wayland text input and XIM are mutually exclusive in normal
    /// use; Wayland wins during the short overlap while a compositor
    /// deactivation is still in flight.
    fn active_frontend(&self) -> Option<ActiveFrontend> {
        if self.active {
            Some(ActiveFrontend::Wayland)
        } else if self.xim_focus.is_some() {
            Some(ActiveFrontend::Xim)
        } else {
            None
        }
    }

    fn input_active(&self) -> bool {
        self.active_frontend().is_some()
    }

    fn effective_xkb_state(&self) -> Option<&xkb::State> {
        match self.active_frontend() {
            Some(ActiveFrontend::Xim) => self.xim_xkb_state.as_ref(),
            _ => self.xkb_state.as_ref(),
        }
    }

    /// Build an XKB state for XIM key translation.  It reuses the keymap
    /// delivered by the compositor's keyboard grab when available so X11
    /// clients see the same layout; before the first Wayland grab (or on a
    /// pure-XWayland focus) it falls back to xkbcommon's default RMLVO.
    fn ensure_xim_xkb_state(&mut self) {
        if self.xim_xkb_state.is_some()
            && self.xim_xkb_generation == Some(self.xkb_keymap_generation)
        {
            return;
        }
        let state = if let Some(keymap) = &self.xkb_keymap {
            Some(xkb::State::new(keymap))
        } else {
            let empty = "";
            xkb::Keymap::new_from_names(
                &self.xim_xkb_context,
                empty,
                empty,
                empty,
                empty,
                None,
                xkb::KEYMAP_COMPILE_NO_FLAGS,
            )
            .map(|keymap| xkb::State::new(&keymap))
        };
        if state.is_some() {
            self.xim_xkb_state = state;
            self.xim_xkb_generation = Some(self.xkb_keymap_generation);
        }
    }

    /// Cancel transient input state shared by both frontends.
    fn reset_input_session_state(&mut self) {
        self.exit_mode();
        self.context_menu = None;
        self.coordinator.clear();
        self.pending_leader = None;
        self.xim_pending_leader_event = None;
        self.xim_pending_event = None;
        self.xim_toggle_super = None;
        self.xim_toggle_held.clear();
        self.xim_capture = false;
        self.xim_shift_down = false;
        self.xim_shift_tap = false;
        self.xim_mod_mask = 0;
        self.xim_event_state = 0;
        self.apply_xim_key_state(0);
        self.repeat.cancel();
        self.suppressed_release.clear();
        self.xim_popup_geom = None;
        self.xim_last_release = None;
    }

    fn enter_mode(&mut self, mode: InputMode, qh: &QueueHandle<Self>) {
        if self.input_active() {
            if let Some(text) = self.coordinator.commit_pending() {
                self.commit_text(text);
            }
        }
        self.coordinator.clear();
        self.input_mode = mode;
        self.mode_buffer.clear();
        self.mode_candidates.clear();
        self.mode_selected = 0;
        self.repeat.cancel();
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
            xkb::keysyms::KEY_Up => {
                if self.scroll_selection(-1) {
                    self.update_popup(qh);
                }
                return ModeKeyResult::Consumed;
            }
            xkb::keysyms::KEY_Down => {
                if self.scroll_selection(1) {
                    self.update_popup(qh);
                }
                return ModeKeyResult::Consumed;
            }
            xkb::keysyms::KEY_Left => {
                if self.page_candidates(-1) {
                    self.update_popup(qh);
                }
                return ModeKeyResult::Consumed;
            }
            xkb::keysyms::KEY_Right => {
                if self.page_candidates(1) {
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

    fn page_size(&self) -> usize {
        self.config.candidates.page_size.max(1)
    }

    fn display_page_bounds(&self) -> (usize, usize) {
        if self.input_mode != InputMode::Normal {
            candidate_page_bounds(
                self.mode_candidates.len(),
                self.mode_selected,
                self.page_size(),
            )
        } else {
            candidate_page_bounds(
                self.coordinator.candidates().len(),
                self.coordinator.selected_index(),
                self.page_size(),
            )
        }
    }

    fn display_candidates(&self) -> Vec<String> {
        if let Some(menu) = &self.context_menu {
            return vec![
                format!("删除「{}」", menu.candidate),
                format!("置顶「{}」", menu.candidate),
            ];
        }
        let (start, end) = self.display_page_bounds();
        if self.input_mode != InputMode::Normal {
            return self.mode_candidates[start..end].to_vec();
        }
        self.coordinator.candidates()[start..end]
            .iter()
            .map(DecodedPath::surface)
            .collect()
    }

    fn display_selected(&self) -> usize {
        if let Some(menu) = &self.context_menu {
            menu.selected
        } else {
            let (start, _) = self.display_page_bounds();
            if self.input_mode != InputMode::Normal {
                self.mode_selected - start
            } else {
                self.coordinator.selected_index() - start
            }
        }
    }

    /// Font role for every row returned by [`Self::display_candidates`].
    ///
    /// Context menus, U/V mode candidates and other non-composition rows use
    /// the Chinese/fallback font. Normal candidates follow the language of the
    /// decoded path, so a Chinese 直 and a Japanese 直 use different faces even
    /// though they are the same Unicode code point.
    fn display_font_roles(&self) -> Vec<FontRole> {
        if self.context_menu.is_some() {
            return vec![FontRole::Chinese; 2];
        }
        if self.input_mode != InputMode::Normal {
            let (start, end) = self.display_page_bounds();
            return vec![FontRole::Chinese; end.saturating_sub(start)];
        }
        let (start, end) = self.display_page_bounds();
        self.coordinator.candidates()[start..end]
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
        let Some(candidate) = self
            .coordinator
            .candidates()
            .get(index)
            .map(DecodedPath::surface)
        else {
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
        if self.is_system_surface(candidate) {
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

    /// Whether `candidate` belongs to a system dictionary (bundled or imported
    /// through config), including variant-converted spellings.
    ///
    /// This runs only when the user explicitly deletes or promotes a candidate,
    /// so dictionaries that are not otherwise enabled are loaded lazily here
    /// instead of being eagerly expanded into a multi-hundred-megabyte set at
    /// startup.
    fn is_system_surface(&self, candidate: &str) -> bool {
        fn contains(dictionary: &Dictionary, variant: Option<Variant>, candidate: &str) -> bool {
            if dictionary.exact_surface(candidate) {
                return true;
            }
            let Some(variant) = variant else {
                return false;
            };
            dictionary.iter().any(|(_, entries)| {
                entries
                    .into_iter()
                    .any(|entry| variant.convert(entry.surface) == candidate)
            })
        }

        if COMMON_WORDS.contains(&candidate) {
            return true;
        }
        let zh_variant = self
            .config
            .zh
            .traditional
            .then_some(Variant::TraditionalChinese);
        let ja_variant = self.config.ja.kyujitai.then_some(Variant::JapaneseKyujitai);

        if miuni_pinyin::try_builtin_dictionary()
            .is_ok_and(|dictionary| contains(&dictionary, zh_variant, candidate))
        {
            return true;
        }
        if !self.config.zh.pinyin.dictionary.trim().is_empty() {
            if let Ok(dictionary) =
                Dictionary::load(expand_tilde(&self.config.zh.pinyin.dictionary))
            {
                if contains(&dictionary, zh_variant, candidate) {
                    return true;
                }
            }
        }
        if self.config.zh.wubi.table.trim().is_empty() {
            if let Ok(dictionary) = miuni_wubi::try_bundled_dictionary() {
                if contains(&dictionary, zh_variant, candidate) {
                    return true;
                }
            }
        } else if let Ok(dictionary) = Dictionary::load(expand_tilde(&self.config.zh.wubi.table)) {
            if contains(&dictionary, zh_variant, candidate) {
                return true;
            }
        }
        if self.config.ja.dictionary.trim().is_empty() {
            if let Ok(dictionary) = miuni_romaji::try_bundled_dictionary() {
                if contains(&dictionary, ja_variant, candidate) {
                    return true;
                }
            }
        } else if let Ok(dictionary) = Dictionary::load(expand_tilde(&self.config.ja.dictionary)) {
            if contains(&dictionary, ja_variant, candidate) {
                return true;
            }
        } else if let Ok(dictionary) = miuni_romaji::try_bundled_dictionary() {
            if contains(&dictionary, ja_variant, candidate) {
                return true;
            }
        }
        false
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
        let internal_active = if self.current_kind() == ProfileKind::PairPlusOne {
            self.pair_active
        } else {
            self.slots.active_index()
        };
        match coordinator_for_profile(
            &self.config,
            &self.user_store,
            self.profile_active,
            internal_active,
        ) {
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

    /// Switch to the previous/next candidate page and select its first entry.
    /// Returns whether the page/selection changed.
    fn page_candidates(&mut self, direction: isize) -> bool {
        if self.context_menu.is_some() {
            return false;
        }
        if self.input_mode != InputMode::Normal {
            let len = self.mode_candidates.len();
            let Some(target) =
                candidate_page_target(len, self.mode_selected, self.page_size(), direction)
            else {
                return false;
            };
            let changed = target != self.mode_selected;
            self.mode_selected = target;
            return changed;
        }
        let len = self.coordinator.candidates().len();
        let Some(target) = candidate_page_target(
            len,
            self.coordinator.selected_index(),
            self.page_size(),
            direction,
        ) else {
            return false;
        };
        let changed = target != self.coordinator.selected_index();
        self.coordinator.select(target);
        changed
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
        let (start, end) = self.display_page_bounds();
        if self.input_mode != InputMode::Normal {
            let index = start + row;
            if button == BTN_LEFT && index < end {
                self.mode_selected = index;
                if let Some(text) = self.mode_candidate() {
                    self.commit_text(text);
                }
            }
            return;
        }

        let index = start + row;
        if index >= end {
            return;
        }
        match button {
            BTN_RIGHT => self.open_context_menu(index, qh),
            BTN_LEFT => {
                if self.coordinator.select(index) {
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

    fn forward_key(&mut self, time: u32, key: u32, state: u32) {
        if self.active_frontend() == Some(ActiveFrontend::Xim) {
            if let Some(event) = self.xim_pending_event.take() {
                self.xim_forward_event(&event);
            }
            return;
        }
        if let Some(virtual_keyboard) = &self.virtual_keyboard {
            virtual_keyboard.key(time, key, state);
        }
    }

    fn current_preedit_text(&self) -> String {
        match self.input_mode {
            InputMode::Normal => self.coordinator.buffer().to_owned(),
            InputMode::U => format!("U+{}", self.mode_buffer),
            InputMode::V => format!("V{}", self.mode_buffer),
        }
    }

    fn xim_forward_event(&mut self, event: &XimKeyEvent) {
        if let Some(backend) = self.xwayland.backend_mut() {
            if let Err(error) = backend.forward_key(event.focus, event) {
                if self.verbose {
                    eprintln!("xwayland: cannot forward key: {error}");
                }
            }
        }
    }

    fn update_preedit(&mut self) {
        let text = self.current_preedit_text();
        if self.active_frontend() == Some(ActiveFrontend::Xim) {
            if let Some(focus) = self.xim_focus {
                if let Some(backend) = self.xwayland.backend_mut() {
                    if let Err(error) = backend.set_preedit(focus, &text) {
                        if self.verbose {
                            eprintln!("xwayland: cannot update preedit: {error}");
                        }
                    }
                }
            }
            return;
        }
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
        if self.active_frontend() == Some(ActiveFrontend::Xim) {
            if let Some(focus) = self.xim_focus {
                if let Some(backend) = self.xwayland.backend_mut() {
                    if let Err(error) = backend.commit(focus, &text) {
                        eprintln!("xwayland: commit failed: {error}");
                    }
                }
            }
            self.exit_mode();
            self.context_menu = None;
            self.coordinator.clear();
            self.destroy_popup();
            return;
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
        if self.active_frontend() == Some(ActiveFrontend::Xim) {
            self.update_xim_popup(qh);
            return;
        }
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

    /// Render and place the candidate window for the XIM frontend.
    ///
    /// Rendering uses the same Material 3 renderer and bundled fonts as the
    /// Wayland popup.  For input styles where the client does not draw preedit
    /// itself (Position/Nothing) the composition string is shown as an extra
    /// unnumbered row at the top of the same window.
    fn update_xim_popup(&mut self, _qh: &QueueHandle<Self>) {
        let Some(focus) = self.xim_focus else {
            self.destroy_popup();
            return;
        };
        let candidates = self.display_candidates();
        if candidates.is_empty() {
            self.destroy_popup();
            return;
        }
        let selected = self.display_selected();
        let roles = self.display_font_roles();
        let preedit_text = self.current_preedit_text();
        let show_preedit = self.context_menu.is_none()
            && !preedit_text.is_empty()
            && !focus.input_style.contains(InputStyle::PREEDIT_CALLBACKS)
            && !focus.input_style.contains(InputStyle::PREEDIT_NONE);
        let preedit = show_preedit.then_some(preedit_text.as_str());
        let preedit_rows = usize::from(show_preedit);

        let (scale, screen) = match self.xwayland.backend() {
            Some(backend) => (
                backend
                    .scale_hint()
                    .unwrap_or(self.max_output_scale() as f64)
                    .clamp(1.0, 4.0),
                backend.screen_size(),
            ),
            None => {
                self.destroy_popup();
                return;
            }
        };
        let style = self.popup_style.scaled_by(scale);
        let rendered = miuni_ui::render_candidates_with_font_set_preedit(
            preedit,
            &candidates,
            &roles,
            selected,
            &style,
            &self.fonts,
        )
        .or_else(|| {
            miuni_ui::render_candidates_styled_with_preedit(preedit, &candidates, selected, &style)
        });
        let Some(rendered) = rendered else {
            self.destroy_popup();
            return;
        };

        let width_px = rendered.width.max(1);
        let height_px = rendered.height.max(1);
        let width = width_px.min(u16::MAX as i32) as u16;
        let height = height_px.min(u16::MAX as i32) as u16;
        let (screen_w, screen_h) = (screen.0 as i32, screen.1 as i32);
        let line_height_px = (self.popup_style.line_height as f64 * scale).round() as i32;
        let background_rgb = self.popup_style.background & 0x00ff_ffff;
        let Some(backend) = self.xwayland.backend_mut() else {
            self.destroy_popup();
            return;
        };
        let anchor = backend.cursor_anchor(focus);
        let spot = anchor.as_ref().and_then(|anchor| anchor.spot);
        let window_rect = anchor.as_ref().and_then(|anchor| anchor.window_rect);
        // In over-the-spot mode the client draws the preedit itself and the
        // XIM spot normally points at the bottom of the text area (GTK3 sends
        // the bottom-left corner of the entry's text area).  Keep only a tight
        // gap there instead of a full line, so the candidate panel sits right
        // under the composing text.  Server-drawn preedit styles keep the
        // extra line because our popup starts with the preedit row.
        let callbacks = focus.input_style.contains(InputStyle::PREEDIT_CALLBACKS);
        let gap_px = if show_preedit {
            line_height_px
        } else {
            (4.0 * scale).round() as i32
        };
        let (mut x, mut y) = if let Some((sx, sy)) = spot {
            (sx, sy + gap_px)
        } else if let Some((wx, wy, _ww, wh)) = window_rect {
            (wx + 4, wy + wh as i32 + 4)
        } else {
            (0, 0)
        };
        x = x.clamp(0, (screen_w - width_px).max(0));
        if y + height_px > screen_h {
            y = match spot {
                Some((_, sy)) => {
                    let above = if show_preedit {
                        sy - height_px - 4
                    } else {
                        let caret_height = if callbacks { line_height_px } else { 0 };
                        sy - caret_height - height_px - gap_px
                    };
                    if above >= 0 {
                        above
                    } else {
                        (screen_h - height_px).max(0)
                    }
                }
                None => (screen_h - height_px).max(0),
            };
        }
        y = y.clamp(0, (screen_h - height_px).max(0));

        if let Err(error) = backend.show_popup(x, y, width, height, rendered.pixels, background_rgb)
        {
            eprintln!("xwayland: cannot show candidate window: {error}");
            self.xim_popup_geom = None;
            return;
        }
        self.xim_popup_geom = Some(XimPopupGeometry {
            scale,
            preedit_rows,
        });
    }

    /// Convert popup-local X11 pointer coordinates to the logical candidate
    /// row coordinates used by the shared pointer handlers.
    fn xim_pointer_position(&self, x: i16, y: i16) -> Option<(f64, f64)> {
        let geometry = self.xim_popup_geom?;
        Some((
            x as f64 / geometry.scale,
            y as f64 / geometry.scale
                - geometry.preedit_rows as f64 * self.popup_style.line_height as f64,
        ))
    }

    fn handle_xim_popup_event(&mut self, event: XimPopupEvent, qh: &QueueHandle<Self>) {
        match event {
            XimPopupEvent::Motion { x, y } => {
                if self.context_menu.is_some() {
                    if let Some(position) = self.xim_pointer_position(x, y) {
                        self.pointer_position = position;
                        self.handle_pointer_motion(qh);
                    }
                }
            }
            XimPopupEvent::ButtonPress { button, x, y } => {
                let Some((lx, ly)) = self.xim_pointer_position(x, y) else {
                    return;
                };
                self.pointer_position = (lx, ly);
                match button {
                    1 => self.handle_pointer_button(0x110, qh),
                    3 => self.handle_pointer_button(0x111, qh),
                    4 if self.scroll_selection(-1) => self.update_popup(qh),
                    5 if self.scroll_selection(1) => self.update_popup(qh),
                    _ => {}
                }
            }
            XimPopupEvent::Dismissed => {
                if self.active_frontend() == Some(ActiveFrontend::Xim) {
                    self.clear_composition(true);
                }
            }
        }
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
        self.xim_popup_geom = None;
        if let Some(backend) = self.xwayland.backend_mut() {
            backend.hide_popup();
        }
        if let Some(popup) = self.popup.take() {
            popup.popup.destroy();
            popup.surface.destroy();
        }
    }

    fn modifier_is_active(&self, name: &str) -> bool {
        self.effective_xkb_state()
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
        self.effective_xkb_state()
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

    fn current_kind(&self) -> ProfileKind {
        self.profiles[self.profile_active].kind
    }

    fn has_internal_switching(&self) -> bool {
        matches!(
            self.current_kind(),
            ProfileKind::Slots | ProfileKind::PairPlusOne
        )
    }

    fn internal_active(&self) -> usize {
        if self.current_kind() == ProfileKind::PairPlusOne {
            self.pair_active
        } else {
            self.slots.active_index()
        }
    }

    fn slot_label(&self, internal_active: usize) -> String {
        let profile = &self.profiles[self.profile_active];
        let languages = &profile.languages;
        match profile.kind {
            ProfileKind::Slots => self.slots.active_language().to_string(),
            ProfileKind::Pair => match languages.as_slice() {
                [first, second, ..] => format!("{first}+{second}"),
                [only] => only.to_string(),
                [] => "none".to_owned(),
            },
            ProfileKind::PairPlusOne => {
                if internal_active == 0 {
                    match languages.as_slice() {
                        [first, second, ..] => format!("{first}+{second}"),
                        _ => "none".to_owned(),
                    }
                } else {
                    languages
                        .get(2)
                        .map_or_else(|| "none".to_owned(), |language| language.to_string())
                }
            }
            ProfileKind::Mixed => languages
                .iter()
                .map(|language| language.to_string())
                .collect::<Vec<_>>()
                .join("+"),
        }
    }

    fn active_slot_label(&self) -> String {
        self.slot_label(self.internal_active())
    }

    /// Switch the active slot (or the mixed-pair/single state in 2+1 mode).
    ///
    /// Whatever the candidate window currently shows is committed first, so a
    /// language switch never silently drops the visible candidate.
    fn apply_slot_action(&mut self, action: SlotAction) {
        let kind = self.current_kind();
        if !matches!(kind, ProfileKind::Slots | ProfileKind::PairPlusOne) {
            if self.verbose {
                eprintln!("slot switch ignored in {} mode", kind.as_str());
            }
            return;
        }
        if kind == ProfileKind::PairPlusOne {
            let index = match apply_pair_slot_action(self.pair_active, action) {
                Ok(index) => index,
                Err(error) => {
                    eprintln!("slot switch failed: {error}");
                    return;
                }
            };
            let assembly = match self.config.profile_assembly(self.profile_active, index) {
                Ok(assembly) => assembly,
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
            self.pair_active = index;
            let slot_index = if index == 0 { 0 } else { 2 };
            let _ = self.slots.activate(slot_index);
            self.coordinator.set_assembly(assembly);
            self.coordinator.clear();
            if self.input_active() {
                self.update_preedit();
            }
            self.destroy_popup();
            println!("[slot {}] {}", index, self.slot_label(index));
            return;
        }

        // 1+1+1: validate the switch before committing anything.
        let mut next_slots = self.slots.clone();
        let index = match next_slots.apply(action) {
            Ok(index) => index,
            Err(error) => {
                eprintln!("slot switch failed: {error}");
                return;
            }
        };
        let assembly = match self.config.profile_assembly(self.profile_active, index) {
            Ok(assembly) => assembly,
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
        self.coordinator.set_assembly(assembly);
        self.coordinator.clear();
        if self.input_active() {
            self.update_preedit();
        }
        self.destroy_popup();
        println!("[slot {}] {}", index, self.slots.active_language());
    }

    fn apply_profile_action(&mut self, action: SlotAction) {
        let mut modes = SlotSet::new([
            LanguageId("mode1"),
            LanguageId("mode2"),
            LanguageId("mode3"),
        ]);
        if modes.activate(self.profile_active).is_err() {
            return;
        }
        let index = match modes.apply(action) {
            Ok(index) => index,
            Err(error) => {
                eprintln!("mode switch failed: {error}");
                return;
            }
        };
        let assembly = match self.config.profile_assembly(index, 0) {
            Ok(assembly) => assembly,
            Err(error) => {
                eprintln!("mode switch failed: {error}");
                return;
            }
        };
        if let Some(text) = self.coordinator.commit_pending() {
            if self.verbose {
                eprintln!("commit on mode switch: {text:?}");
            }
            self.commit_text(text);
        }
        self.profile_active = index;
        self.slots = slots_for_profile(&self.profiles[index]);
        self.pair_active = 0;
        self.coordinator.set_assembly(assembly);
        self.coordinator.clear();
        if self.input_active() {
            self.update_preedit();
        }
        self.destroy_popup();
        println!("[mode {}] {}", index + 1, self.active_slot_label());
    }

    fn resolve_leader_trigger(
        &self,
        leader: u32,
        keysym: u32,
        modifiers: Modifiers,
    ) -> Option<LeaderTrigger> {
        if let Some(action) = self
            .profile_bindings
            .resolve_leader(leader, keysym, modifiers)
        {
            return Some(LeaderTrigger::Profile(action));
        }
        if self.has_internal_switching() {
            if let Some(action) = self.bindings.resolve_leader(leader, keysym, modifiers) {
                return Some(LeaderTrigger::Slot(action));
            }
        }
        self.mode_bindings
            .resolve_leader(leader, keysym, modifiers)
            .map(LeaderTrigger::Mode)
    }

    fn should_defer_leader(&self, keysym: u32, modifiers: Modifiers) -> bool {
        if !self.input_active()
            || self.is_sensitive()
            || self.context_menu.is_some()
            || self.input_mode != InputMode::Normal
        {
            return false;
        }
        let keysym = normalize_letter_keysym(keysym);
        let regular_chord = self
            .profile_bindings
            .resolve(&SlotTrigger::Chord { keysym, modifiers })
            .is_some()
            || (self.has_internal_switching()
                && self
                    .bindings
                    .resolve(&SlotTrigger::Chord { keysym, modifiers })
                    .is_some());
        let mode_trigger = self
            .mode_bindings
            .resolve(keysym, modifiers, self.coordinator.is_empty())
            .is_some();
        if regular_chord || mode_trigger {
            return false;
        }
        self.mode_bindings.uses_leader(keysym, modifiers)
            || self.profile_bindings.uses_leader(keysym, modifiers)
            || (self.has_internal_switching() && self.bindings.uses_leader(keysym, modifiers))
    }

    fn process_non_shift_key_press(
        &mut self,
        time: u32,
        key: u32,
        qh: &QueueHandle<Self>,
        track_repeat: bool,
    ) {
        let keysym = self.current_keysym(key);
        let modifiers = self.current_modifiers();
        let before_mode = self.input_mode;
        let before_menu = self.context_menu.is_some();
        let profile_chord = keysym.and_then(|keysym| {
            self.profile_bindings
                .resolve(&SlotTrigger::Chord { keysym, modifiers })
                .map(|action| (keysym, action))
        });
        let slot_chord = if profile_chord.is_some() || !self.has_internal_switching() {
            None
        } else {
            keysym.and_then(|keysym| {
                self.bindings
                    .resolve(&SlotTrigger::Chord { keysym, modifiers })
                    .map(|action| (keysym, action))
            })
        };
        let chord = profile_chord.or(slot_chord);
        let consumed = if let Some((_, action)) = profile_chord {
            self.suppressed_release.insert(key);
            self.apply_profile_action(action);
            true
        } else if let Some((_, action)) = slot_chord {
            self.suppressed_release.insert(key);
            self.apply_slot_action(action);
            true
        } else {
            let consumed = self.handle_key_press(time, key, qh);
            if consumed {
                // The application never saw the press, so it must not see
                // the matching release either.
                self.suppressed_release.insert(key);
            }
            consumed
        };
        if !consumed {
            self.forward_key(
                time,
                key,
                wayland_client::protocol::wl_keyboard::KeyState::Pressed as u32,
            );
        }
        if track_repeat {
            let anti_mistouch =
                keysym.is_some_and(|keysym| self.anti_mistouch_blocks_repeat(keysym));
            if chord.is_some()
                || self.input_mode != before_mode
                || (!before_menu && self.context_menu.is_some())
                || anti_mistouch
            {
                self.repeat.cancel();
            } else if !keysym.is_some_and(|keysym| {
                is_modifier_keysym(keysym) || is_hardware_function_keysym(keysym)
            }) {
                self.repeat.press(time, key, Instant::now());
            }
        }
    }

    fn repeat_timeout(&self) -> Option<Duration> {
        self.repeat
            .deadline()
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
    }

    fn process_due_repeat(&mut self, qh: &QueueHandle<Self>) {
        let now = Instant::now();
        while let Some((time, key)) = self.repeat.take_due(now) {
            self.repeat_key(time, key, qh);
        }
    }

    /// Synthesize one repeated key press for a physically held key.
    fn repeat_key(&mut self, time: u32, key: u32, qh: &QueueHandle<Self>) {
        if !self.active || self.context_menu.is_some() {
            return;
        }
        let Some(keysym) = self.current_keysym(key) else {
            self.repeat.cancel();
            return;
        };
        if is_modifier_keysym(keysym) || is_hardware_function_keysym(keysym) {
            return;
        }
        if self.anti_mistouch_blocks_repeat(keysym) {
            self.repeat.cancel();
            return;
        }
        let modifiers = self.current_modifiers();
        if modifiers.contains(Modifiers::CTRL)
            || modifiers.contains(Modifiers::ALT)
            || modifiers.contains(Modifiers::SUPER)
        {
            return;
        }
        if self.input_mode != InputMode::Normal
            && !matches!(
                keysym,
                xkb::keysyms::KEY_BackSpace
                    | xkb::keysyms::KEY_Up
                    | xkb::keysyms::KEY_Down
                    | xkb::keysyms::KEY_Left
                    | xkb::keysyms::KEY_Right
                    | xkb::keysyms::KEY_Tab
            )
        {
            return;
        }
        let consumed = if self.is_sensitive() {
            false
        } else {
            self.handle_key_press(time, key, qh)
        };
        if consumed {
            self.suppressed_release.insert(key);
        } else {
            // If the composition ended while Backspace was held, the remaining
            // repeats must continue deleting text in the application.
            self.suppressed_release.remove(&key);
            self.forward_key(
                time,
                key,
                wayland_client::protocol::wl_keyboard::KeyState::Pressed as u32,
            );
        }
    }

    /// Whether holding this key must not auto-repeat.
    fn anti_mistouch_blocks_repeat(&self, keysym: u32) -> bool {
        self.config.anti_mistouch.enabled && is_anti_mistouch_keysym(keysym)
    }

    /// Returns true when the key press was consumed by the input method.
    fn handle_key_press(&mut self, _time: u32, key: u32, qh: &QueueHandle<Self>) -> bool {
        if !self.input_active() || self.is_sensitive() {
            return false;
        }
        self.maybe_reload();

        let Some(keysym) = self.current_keysym(key) else {
            return false;
        };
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
        // Hardware function/media keys (F-row, XF86 brightness/volume/etc.)
        // are not text input. Never let composition, U/V modes or candidate
        // selection consume or disturb them; forward them unchanged.
        if is_hardware_function_keysym(keysym) {
            return false;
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
            xkb::keysyms::KEY_Up => {
                if self.coordinator.is_empty() {
                    return false;
                }
                if self.scroll_selection(-1) {
                    self.update_popup(qh);
                }
                true
            }
            xkb::keysyms::KEY_Down => {
                if self.coordinator.is_empty() {
                    return false;
                }
                if self.scroll_selection(1) {
                    self.update_popup(qh);
                }
                true
            }
            xkb::keysyms::KEY_Left => {
                if self.coordinator.is_empty() {
                    return false;
                }
                if self.page_candidates(-1) {
                    self.update_popup(qh);
                }
                true
            }
            xkb::keysyms::KEY_Right => {
                if self.coordinator.is_empty() {
                    return false;
                }
                if self.page_candidates(1) {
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
                let (start, end) = self.display_page_bounds();
                let local = (keysym - 0x31) as usize;
                let index = start + local;
                if index < end && self.coordinator.select(index) {
                    self.commit_selected();
                    true
                } else {
                    // Number past the current page: keep the text, then let
                    // the digit reach the application normally.
                    if let Some(text) = self.coordinator.commit_pending() {
                        self.commit_text(text);
                    }
                    false
                }
            }
            _ => {
                if let Some(ch) = char::from_u32(xkb::keysym_to_utf32(xkb::Keysym::new(keysym)))
                    .filter(|ch| ch.is_ascii_alphabetic())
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

    fn start_xwayland(&mut self) {
        self.xwayland.ensure_connected();
        if let Some(backend) = self.xwayland.backend_mut() {
            let _ = backend.flush();
        }
    }

    /// Drain X11/XIM work without blocking.  Called every iteration of the
    /// main loop before `poll()`; when `x11_ready` is false the X11 socket was
    /// not reported readable, so no X11 read syscall is issued at all.  Native
    /// Wayland input therefore pays no per-key cost, and a pure Wayland
    /// session (no `DISPLAY`) keeps the single-fd poll fast path.
    fn process_xwayland(&mut self, qh: &QueueHandle<Self>, x11_ready: bool) {
        self.xwayland.ensure_connected();
        if x11_ready {
            let events = self.xwayland.poll_events();
            for event in events {
                match event {
                    BackendEvent::FocusIn(focus) => self.handle_xim_focus_in(focus, qh),
                    BackendEvent::FocusOut(focus) => self.handle_xim_focus_out(focus),
                    BackendEvent::Reset(focus) => self.handle_xim_reset(focus),
                    BackendEvent::TextInput(focus) => self.handle_xim_text_input(focus),
                    BackendEvent::SelectionLost => self.xwayland.selection_lost(),
                    BackendEvent::Popup(event) => self.handle_xim_popup_event(event, qh),
                }
            }
        }
        if self.xwayland.backend().is_none() {
            if let Some(focus) = self.xim_focus {
                self.handle_xim_focus_out(focus);
            }
        }
        while self.active_frontend() != Some(ActiveFrontend::Wayland) {
            let Some(key) = self.xwayland.next_key_event() else {
                break;
            };
            self.process_xim_key(key, qh);
            self.xwayland.key_handled(&key);
            self.xwayland.flush();
        }
        self.xwayland.flush();
    }

    fn handle_xim_focus_in(&mut self, focus: XimFocus, _qh: &QueueHandle<Self>) {
        let previous = self.xim_focus;
        self.xim_focus = Some(focus);
        if self.active {
            // Native Wayland text input still owns the composition; its
            // Deactivate handler clears shared state before XIM takes over.
            self.xim_capture = false;
            self.xim_toggle_super = None;
            self.xim_toggle_held.clear();
            return;
        }
        if previous != Some(focus) {
            self.reset_input_session_state();
            if let Some(backend) = self.xwayland.backend_mut() {
                backend.hide_popup();
            }
            self.xim_popup_geom = None;
            self.refresh_popup_theme();
            self.ensure_xim_xkb_state();
        }
        if xim_style_implies_text_input(focus.input_style) {
            self.xim_capture = true;
        }
        self.maybe_reload();
    }

    fn handle_xim_text_input(&mut self, focus: XimFocus) {
        if self.active || self.xim_focus != Some(focus) {
            return;
        }
        if !self.xim_capture {
            self.xim_capture = true;
            if self.verbose {
                eprintln!("xwayland: text input anchor reported; composition enabled");
            }
        }
    }

    fn handle_xim_focus_out(&mut self, focus: XimFocus) {
        if self.xim_focus != Some(focus) {
            return;
        }
        self.xim_focus = None;
        if self.active {
            return;
        }
        if let Some(backend) = self.xwayland.backend_mut() {
            let _ = backend.set_preedit(focus, "");
            backend.hide_popup();
        }
        self.reset_input_session_state();
        self.destroy_popup();
    }

    fn handle_xim_reset(&mut self, focus: XimFocus) {
        if self.active || self.xim_focus != Some(focus) {
            return;
        }
        // ResetIc is commonly sent by the client in reaction to our own
        // PreeditDone while a toggle chord's key release is still in flight.
        // Keep the capture flag and the consumed toggle-key state so those
        // releases do not leak to the application as stray modifiers.
        let capture = self.xim_capture;
        let toggle_super = self.xim_toggle_super;
        let toggle_held = self.xim_toggle_held.clone();
        let suppressed_before = self.suppressed_release.clone();
        self.reset_input_session_state();
        self.xim_capture = capture;
        self.xim_toggle_super = toggle_super;
        self.xim_toggle_held = toggle_held;
        for key in &self.xim_toggle_held {
            if suppressed_before.contains(key) {
                self.suppressed_release.insert(*key);
            }
        }
        self.destroy_popup();
    }

    /// Feed the current normalized X11 modifier byte to xkbcommon.
    ///
    /// Depressed modifiers drive shift/ctrl/alt/logo lookups while lock bits
    /// (Caps Lock, Num Lock) stay in the locked slot so they keep their toggle
    /// semantics.
    fn apply_xim_key_state(&mut self, state_byte: u16) {
        if let Some(state) = &mut self.xim_xkb_state {
            let depressed = u32::from(state_byte & XIM_TRACKED_MOD_MASK);
            let locked = u32::from(state_byte & XIM_LOCKED_MOD_MASK);
            state.update_mask(depressed, 0, locked, 0, 0, 0);
        }
    }

    fn process_xim_key(&mut self, mut key: XimKeyEvent, qh: &QueueHandle<Self>) {
        let release = key.response_type & 0x7f == 3;
        let evdev = key.detail.saturating_sub(EVDEV_TO_XKB as u8);
        self.ensure_xim_xkb_state();
        // Merge the server-provided modifier mask with the modifiers we have
        // observed pressed ourselves.  X11's state field is authoritative for
        // real hardware, while synthetic forwarders (XTest and some remote
        // bridges) can omit held modifiers; tracking key presses covers those
        // without relying on timers or extra X11 round-trips.
        let server_state = key.state & 0xff;
        let effective = self.xim_mod_mask
            | (server_state
                & (XIM_TRACKED_MOD_MASK | XIM_LOCKED_MOD_MASK | XIM_PRESERVED_MOD_MASK));
        self.xim_event_state = effective;
        self.apply_xim_key_state(effective);
        // Pass the corrected mask back with forwarded events so the client
        // sees consistent modifiers even when its forwarder omitted them.
        key.state = (key.state & !0xff) | effective;
        let keysym = self.current_keysym(evdev as u32);
        let modifier_bit = keysym.and_then(modifier_mask_for_keysym);
        self.process_xim_key_event(key, qh, evdev, release);
        if let Some(bit) = modifier_bit {
            if release {
                self.xim_mod_mask &= !bit;
                self.xim_event_state &= !bit;
            } else {
                self.xim_mod_mask |= bit;
                self.xim_event_state |= bit;
            }
            self.apply_xim_key_state(self.xim_event_state);
        }
    }

    fn process_xim_key_event(
        &mut self,
        key: XimKeyEvent,
        qh: &QueueHandle<Self>,
        evdev: u8,
        release: bool,
    ) {
        if release {
            if key.time != 0 {
                self.xim_last_release = Some((evdev as u32, key.time));
            }
            self.xim_toggle_held.remove(&(evdev as u32));
            if let Some(pending) = self.xim_toggle_super.take() {
                // Super was released on its own: deliver the held press
                // before its release so the chord decision stays invisible.
                self.xim_forward_event(&pending);
            }
            if !self.xim_capture {
                if self.suppressed_release.remove(&(evdev as u32)) {
                    return;
                }
                self.xim_forward_event(&key);
                return;
            }
            // A deferred leader key released on its own: replay its press
            // before passing the release through.
            if self
                .pending_leader
                .as_ref()
                .is_some_and(|leader| leader.key == evdev as u32)
            {
                self.pending_leader = None;
                if let Some(leader_event) = self.xim_pending_leader_event.take() {
                    self.process_xim_press_event(leader_event, qh);
                }
                self.repeat.cancel();
            }
            let keysym = self.current_keysym(evdev as u32);
            if keysym.is_some_and(is_shift_keysym) {
                // Shift is always forwarded immediately on the XIM path; a
                // lone tap still switches the active slot on release.
                let alone = self.current_modifiers() == Modifiers::SHIFT;
                let shift_tap = self.xim_shift_down && self.xim_shift_tap && alone;
                self.xim_shift_down = false;
                self.xim_shift_tap = false;
                self.xim_forward_event(&key);
                if shift_tap
                    && self.has_internal_switching()
                    && self.input_mode == InputMode::Normal
                {
                    if let Some(action) = self
                        .bindings
                        .resolve(&SlotTrigger::ModifierTap(Modifier::Shift))
                    {
                        self.apply_slot_action(action);
                    }
                }
                return;
            }
            if self.suppressed_release.remove(&(evdev as u32)) {
                return;
            }
            self.xim_forward_event(&key);
            return;
        }

        if self.xim_toggle_held.contains(&(evdev as u32)) {
            return;
        }
        let keysym = self.current_keysym(evdev as u32);
        let repeated = self.xim_last_release.take() == Some((evdev as u32, key.time));
        if repeated
            && key.time != 0
            && self.xim_capture
            && self.config.anti_mistouch.enabled
            && keysym.is_some_and(is_anti_mistouch_keysym)
        {
            self.suppressed_release.insert(evdev as u32);
            return;
        }
        let modifiers = self.current_modifiers();
        // Defer a bare Super press so Super+Space can toggle XIM capture
        // without leaking a lone Super key to the application.
        if keysym.is_some_and(is_super_keysym)
            && modifiers.is_empty()
            && self.xim_toggle_super.is_none()
        {
            self.xim_toggle_super = Some(key);
            return;
        }
        if let Some(pending) = self.xim_toggle_super.take() {
            if matches!(
                keysym,
                Some(xkb::keysyms::KEY_space | xkb::keysyms::KEY_KP_Space)
            ) && modifiers == Modifiers::SUPER
            {
                let pending_evdev = pending.detail.saturating_sub(EVDEV_TO_XKB as u8) as u32;
                self.suppressed_release.insert(pending_evdev);
                self.suppressed_release.insert(evdev as u32);
                self.xim_toggle_held.insert(pending_evdev);
                self.xim_toggle_held.insert(evdev as u32);
                let enabled = !self.xim_capture;
                self.set_xim_capture(enabled);
                return;
            }
            self.xim_forward_event(&pending);
            if !self.xim_capture {
                self.xim_forward_event(&key);
                return;
            }
        } else if !self.xim_capture {
            // XIM capture is opt-in per focused context: games such as
            // Wine/Proton windows keep one IC for the whole window, so all
            // keys pass straight through until text input is detected or
            // the user toggles composition with Super+Space.
            self.xim_forward_event(&key);
            return;
        }

        if self.pending_leader.is_some() {
            let leader = self.pending_leader.take().expect("checked above");
            let keysym = self.current_keysym(evdev as u32);
            let modifiers = self.current_modifiers();
            let resolution = keysym
                .and_then(|keysym| self.resolve_leader_trigger(leader.keysym, keysym, modifiers));
            if let Some(resolution) = resolution {
                self.suppressed_release.insert(leader.key);
                self.suppressed_release.insert(evdev as u32);
                self.repeat.cancel();
                self.xim_pending_leader_event = None;
                match resolution {
                    LeaderTrigger::Mode(mode) => self.enter_mode(mode, qh),
                    LeaderTrigger::Profile(action) => self.apply_profile_action(action),
                    LeaderTrigger::Slot(action) => self.apply_slot_action(action),
                }
                return;
            }
            if let Some(leader_event) = self.xim_pending_leader_event.take() {
                self.process_xim_press_event(leader_event, qh);
            }
        }

        let keysym = self.current_keysym(evdev as u32);
        if keysym.is_some_and(is_shift_keysym) {
            self.xim_shift_down = true;
            self.xim_shift_tap = self.current_modifiers().is_empty();
            self.xim_forward_event(&key);
            return;
        }
        if self.xim_shift_down {
            self.xim_shift_tap = false;
        }
        if keysym
            .is_some_and(|keysym| is_modifier_keysym(keysym) || is_hardware_function_keysym(keysym))
        {
            self.xim_forward_event(&key);
            return;
        }
        if let Some(keysym) = keysym {
            if self.should_defer_leader(keysym, self.current_modifiers()) {
                self.pending_leader = Some(PendingLeader {
                    key: evdev as u32,
                    time: key.time,
                    keysym,
                });
                self.xim_pending_leader_event = Some(key);
                return;
            }
        }
        self.process_xim_press_event(key, qh);
    }

    fn set_xim_capture(&mut self, enabled: bool) {
        if self.xim_capture == enabled {
            return;
        }
        self.xim_capture = enabled;
        self.pending_leader = None;
        self.xim_pending_leader_event = None;
        self.xim_pending_event = None;
        self.xim_shift_down = false;
        self.xim_shift_tap = false;
        self.repeat.cancel();
        self.context_menu = None;
        if enabled {
            self.exit_mode();
            self.coordinator.clear();
            self.destroy_popup();
            println!("[xim] input on (Super+Space toggles)");
        } else {
            self.clear_composition(true);
            println!("[xim] input off (Super+Space toggles)");
        }
    }

    fn process_xim_press_event(&mut self, key: XimKeyEvent, qh: &QueueHandle<Self>) {
        self.ensure_xim_xkb_state();
        let saved_state = self.xim_event_state;
        self.xim_event_state = key.state & 0xff;
        self.apply_xim_key_state(self.xim_event_state);
        let evdev = key.detail.saturating_sub(EVDEV_TO_XKB as u8) as u32;
        let previous = self.xim_pending_event.replace(key);
        self.process_non_shift_key_press(key.time, evdev, qh, false);
        self.xim_pending_event = previous;
        self.xim_event_state = saved_state;
        self.apply_xim_key_state(self.xim_event_state);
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
                if let Some(focus) = state.xim_focus.take() {
                    if let Some(backend) = state.xwayland.backend_mut() {
                        let _ = backend.set_preedit(focus, "");
                        backend.hide_popup();
                        backend.clear_pending_events();
                    }
                }
                state.xim_popup_geom = None;
                state.xim_last_release = None;
                state.xim_pending_event = None;
                state.xim_pending_leader_event = None;
                state.xim_shift_down = false;
                state.xim_shift_tap = false;
                state.xim_mod_mask = 0;
                state.xim_event_state = 0;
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
                state.pending_leader = None;
                state.repeat.cancel();
                state.destroy_popup();
                println!("activated");
                if state.keyboard_grab.is_none() {
                    state.keyboard_grab = Some(input_method.grab_keyboard(qh, ()));
                }
            }
            zwp_input_method_v2::Event::Deactivate => {
                state.active = false;
                state.content_hint = 0;
                state.content_purpose = 0;
                state.exit_mode();
                state.context_menu = None;
                state.coordinator.clear();
                state.suppressed_release.clear();
                state.pending_shift = None;
                state.pending_modifiers = None;
                state.pending_leader = None;
                state.repeat.cancel();
                state.shift_down = false;
                state.shift_tap = false;
                state.xim_pending_event = None;
                state.xim_pending_leader_event = None;
                state.xim_shift_down = false;
                state.xim_shift_tap = false;
                state.xim_mod_mask = 0;
                state.xim_event_state = 0;
                state.xim_popup_geom = None;
                state.xim_last_release = None;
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
                    let assembly = state.coordinator.assembly();
                    let sample = if assembly.contains(LanguageId::ZH) {
                        "nihao"
                    } else if assembly.contains(LanguageId::JA) {
                        "kani"
                    } else {
                        "hel"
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
                state.xkb_keymap_generation = state.xkb_keymap_generation.wrapping_add(1);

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
                            // A tap means Shift was pressed on its own. If another
                            // modifier is already held, this is a shortcut chord
                            // (for example Mod+Shift+wheel or a keyboard macro).
                            state.shift_tap = state.current_modifiers().is_empty();
                            if hold_shift {
                                state.pending_shift = Some(PendingShift { time, key });
                            } else {
                                state.forward_key(
                                    time,
                                    key,
                                    wayland_client::protocol::wl_keyboard::KeyState::Pressed as u32,
                                );
                            }
                        } else {
                            if state.shift_down {
                                // Shift was used as a modifier, so it is not a tap.
                                state.shift_tap = false;
                            }
                            // A non-Shift key proves Shift was not a lone tap.
                            state.flush_pending_shift();

                            let is_modifier = keysym.is_some_and(is_modifier_keysym);
                            let is_function = keysym.is_some_and(is_hardware_function_keysym);
                            if !is_modifier && !is_function {
                                if let Some(leader) = state.pending_leader.take() {
                                    let modifiers = state.current_modifiers();
                                    let resolution = keysym.and_then(|keysym| {
                                        state.resolve_leader_trigger(
                                            leader.keysym,
                                            keysym,
                                            modifiers,
                                        )
                                    });
                                    if let Some(resolution) = resolution {
                                        state.suppressed_release.insert(leader.key);
                                        state.suppressed_release.insert(key);
                                        state.repeat.cancel();
                                        match resolution {
                                            LeaderTrigger::Mode(mode) => {
                                                state.enter_mode(mode, qh);
                                            }
                                            LeaderTrigger::Profile(action) => {
                                                state.apply_profile_action(action);
                                            }
                                            LeaderTrigger::Slot(action) => {
                                                state.apply_slot_action(action);
                                            }
                                        }
                                        if let Some(xkb_state) = &mut state.xkb_state {
                                            xkb_state.update_key(
                                                xkb_keycode(key),
                                                xkb::KeyDirection::Down,
                                            );
                                        }
                                        return;
                                    }
                                    // The leader was not followed by a matching key;
                                    // replay its normal press before this key.
                                    state.process_non_shift_key_press(
                                        leader.time,
                                        leader.key,
                                        qh,
                                        true,
                                    );
                                    state.repeat.cancel();
                                }

                                if keysym.is_some_and(|keysym| {
                                    state.should_defer_leader(keysym, state.current_modifiers())
                                }) {
                                    state.pending_leader = Some(PendingLeader {
                                        key,
                                        time,
                                        keysym: keysym.expect("checked above"),
                                    });
                                    state.repeat.cancel();
                                    if let Some(xkb_state) = &mut state.xkb_state {
                                        xkb_state
                                            .update_key(xkb_keycode(key), xkb::KeyDirection::Down);
                                    }
                                    return;
                                }
                            }

                            state.process_non_shift_key_press(time, key, qh, true);
                        }
                        if let Some(xkb_state) = &mut state.xkb_state {
                            xkb_state.update_key(xkb_keycode(key), xkb::KeyDirection::Down);
                        }
                    }
                    WEnum::Value(wayland_client::protocol::wl_keyboard::KeyState::Released) => {
                        if state
                            .pending_leader
                            .as_ref()
                            .is_some_and(|leader| leader.key == key)
                        {
                            let leader = state.pending_leader.take().expect("leader is pending");
                            state.repeat.release(key);
                            state.process_non_shift_key_press(leader.time, leader.key, qh, true);
                            state.repeat.release(key);
                            if let Some(xkb_state) = &mut state.xkb_state {
                                xkb_state.update_key(xkb_keycode(key), xkb::KeyDirection::Up);
                            }
                            if state.suppressed_release.remove(&key) {
                                // The replayed press was consumed; swallow its release.
                            } else {
                                state.forward_key(
                                    time,
                                    key,
                                    wayland_client::protocol::wl_keyboard::KeyState::Released
                                        as u32,
                                );
                            }
                            return;
                        }
                        state.repeat.release(key);
                        let shift = keysym.is_some_and(is_shift_keysym);
                        let shift_tap = shift
                            && state.shift_down
                            && state.shift_tap
                            && state.current_modifiers() == Modifiers::SHIFT;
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

                        if shift_tap
                            && state.has_internal_switching()
                            && state.input_mode == InputMode::Normal
                        {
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
            zwp_input_method_keyboard_grab_v2::Event::RepeatInfo { rate, delay } => {
                state.repeat.configure(rate, delay);
                if state.verbose {
                    eprintln!("key repeat: rate={rate}, delay={delay}");
                }
            }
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

/// Digits and Latin letters are covered by anti-mistouch key repeat
/// suppression; control keys, symbols and navigation keys keep repeating.
fn is_anti_mistouch_keysym(keysym: u32) -> bool {
    char::from_u32(xkb::keysym_to_utf32(xkb::Keysym::new(keysym)))
        .is_some_and(|ch| ch.is_ascii_alphanumeric())
}

fn is_super_keysym(keysym: u32) -> bool {
    keysym == xkb::keysyms::KEY_Super_L || keysym == xkb::keysyms::KEY_Super_R
}

/// XIM input styles whose own preedit placement implies a real text field.
///
/// Wine/Proton and SDL games use `PREEDIT_NOTHING`/`PREEDIT_CALLBACKS` for the
/// whole top-level window, so those must wait for an explicit caret anchor
/// (spot/area `SetIcValues`) or the Super+Space capture toggle.
fn xim_style_implies_text_input(style: InputStyle) -> bool {
    style.contains(InputStyle::PREEDIT_POSITION) || style.contains(InputStyle::PREEDIT_AREA)
}

/// X11 core modifier masks, as carried in the low byte of `XKeyEvent.state`.
const X11_SHIFT_MASK: u16 = 1 << 0;
const X11_LOCK_MASK: u16 = 1 << 1;
const X11_CONTROL_MASK: u16 = 1 << 2;
const X11_MOD1_MASK: u16 = 1 << 3;
const X11_MOD2_MASK: u16 = 1 << 4;
const X11_MOD3_MASK: u16 = 1 << 5;
const X11_MOD4_MASK: u16 = 1 << 6;
const X11_MOD5_MASK: u16 = 1 << 7;

/// Modifier bits driven by our own XIM key tracking (depressed modifiers).
const XIM_TRACKED_MOD_MASK: u16 =
    X11_SHIFT_MASK | X11_CONTROL_MASK | X11_MOD1_MASK | X11_MOD4_MASK | X11_MOD5_MASK;
/// Toggle locks taken from the server event state.
const XIM_LOCKED_MOD_MASK: u16 = X11_LOCK_MASK | X11_MOD2_MASK;
/// Remaining modifier bit preserved verbatim from the server state.
const XIM_PRESERVED_MOD_MASK: u16 = X11_MOD3_MASK;

/// X11 modifier bit for a modifier keysym, if we track it ourselves.
fn modifier_mask_for_keysym(keysym: u32) -> Option<u16> {
    match keysym {
        xkb::keysyms::KEY_Shift_L | xkb::keysyms::KEY_Shift_R => Some(X11_SHIFT_MASK),
        xkb::keysyms::KEY_Control_L | xkb::keysyms::KEY_Control_R => Some(X11_CONTROL_MASK),
        xkb::keysyms::KEY_Alt_L
        | xkb::keysyms::KEY_Alt_R
        | xkb::keysyms::KEY_Meta_L
        | xkb::keysyms::KEY_Meta_R => Some(X11_MOD1_MASK),
        xkb::keysyms::KEY_Super_L | xkb::keysyms::KEY_Super_R => Some(X11_MOD4_MASK),
        xkb::keysyms::KEY_ISO_Level3_Shift | xkb::keysyms::KEY_Mode_switch => Some(X11_MOD5_MASK),
        _ => None,
    }
}

fn is_modifier_keysym(keysym: u32) -> bool {
    matches!(
        keysym,
        xkb::keysyms::KEY_Shift_L
            | xkb::keysyms::KEY_Shift_R
            | xkb::keysyms::KEY_Control_L
            | xkb::keysyms::KEY_Control_R
            | xkb::keysyms::KEY_Alt_L
            | xkb::keysyms::KEY_Alt_R
            | xkb::keysyms::KEY_Super_L
            | xkb::keysyms::KEY_Super_R
            | xkb::keysyms::KEY_Meta_L
            | xkb::keysyms::KEY_Meta_R
            | xkb::keysyms::KEY_Hyper_L
            | xkb::keysyms::KEY_Hyper_R
            | xkb::keysyms::KEY_ISO_Level3_Shift
            | xkb::keysyms::KEY_ISO_Level5_Shift
    )
}

/// Hardware function/media keys such as the keyboard F-row and Fn-layer XF86
/// keys (brightness, volume, media transport, calculator, vendor keys).
///
/// These keysyms are not text input and must always be passed through to the
/// compositor/application untouched instead of being treated as composition
/// input or shortcut triggers.
fn is_hardware_function_keysym(keysym: u32) -> bool {
    // F1..=F35
    (xkb::keysyms::KEY_F1..=xkb::keysyms::KEY_F35).contains(&keysym)
        // XF86 multimedia, brightness, launch and vendor-specific keys
        || (0x1008_0000..=0x1008_ffff).contains(&keysym)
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
                if dictionary.is_empty() {
                    eprintln!(
                        "warning: pinyin is enabled but no packaged or personal dictionary \
                         is available; install the Miuni data files or pass --pinyin-dict PATH"
                    );
                    continue;
                }
                modules.push(Box::new(PinyinModule::with_dictionary(mode, dictionary)));
            }
            "wubi" => {
                let kind = WubiVersionKind::parse(&config.zh.wubi.version).unwrap_or_default();
                let custom_table = !config.zh.wubi.table.trim().is_empty();
                let dictionary: Arc<Dictionary> = if custom_table {
                    let mut dictionary = match Dictionary::load(expand_tilde(&config.zh.wubi.table))
                    {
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
                    };
                    dictionary.merge_override(user_words.clone());
                    Arc::new(dictionary)
                } else if user_words.is_empty() {
                    match miuni_wubi::try_bundled_dictionary() {
                        Ok(dictionary) => dictionary,
                        Err(error) => {
                            eprintln!("warning: {error}");
                            Arc::new(Dictionary::new())
                        }
                    }
                } else {
                    match miuni_wubi::try_bundled_dictionary() {
                        Ok(dictionary) => {
                            let mut merged = (*dictionary).clone();
                            merged.merge_override(user_words.clone());
                            Arc::new(merged)
                        }
                        Err(error) => {
                            eprintln!("warning: {error}");
                            let mut merged = Dictionary::new();
                            merged.merge_override(user_words.clone());
                            Arc::new(merged)
                        }
                    }
                };
                if dictionary.is_empty() {
                    eprintln!(
                        "warning: wubi is enabled but no table or personal entries exist; \
                         install the Miuni data files or pass --wubi-table PATH"
                    );
                    continue;
                }
                println!(
                    "wubi: {} rows{}",
                    dictionary.len(),
                    if custom_table {
                        format!(" from {}", config.zh.wubi.table)
                    } else {
                        " from installed Shuishan Wubi 98 dictionary".to_owned()
                    }
                );
                modules.push(Box::new(WubiModule::from_dictionary(kind, dictionary)));
            }
            other => eprintln!("warning: unknown Chinese scheme {other:?}"),
        }
    }
    modules
}

fn load_pinyin_dictionary(path: &str, user_words: &Dictionary) -> Arc<Dictionary> {
    let custom = !path.trim().is_empty();
    if !custom && user_words.is_empty() {
        return match miuni_pinyin::try_builtin_dictionary() {
            Ok(builtin) => builtin,
            Err(error) => {
                eprintln!("warning: {error}");
                Arc::new(Dictionary::new())
            }
        };
    }
    let mut dictionary = match miuni_pinyin::try_builtin_dictionary() {
        Ok(builtin) => (*builtin).clone(),
        Err(error) => {
            eprintln!("warning: {error}");
            Dictionary::new()
        }
    };
    if custom {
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
                    match miuni_romaji::try_bundled_dictionary() {
                        Ok(dictionary) => dictionary,
                        Err(error) => {
                            eprintln!("warning: {error}");
                            Arc::new(Dictionary::new())
                        }
                    }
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
                                 falling back to the installed Mozc dictionary",
                                config.ja.dictionary
                            );
                            match miuni_romaji::try_bundled_dictionary() {
                                Ok(dictionary) => dictionary,
                                Err(fallback_error) => {
                                    eprintln!("warning: {fallback_error}");
                                    Arc::new(Dictionary::new())
                                }
                            }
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
    println!(
        "usage: miuni-daemon [--config PATH] [--verbose] [--demo] [--slots a,b,c] \
         [--no-xwayland] [--xim-name NAME]"
    );
    println!("Starts the Miuni input method on Wayland/niri.");
    println!();
    println!("Input modes (3 customizable modes, Ctrl+Space cycles 1 -> 2 -> 3):");
    println!("  --slots zh,en,ja            languages for mode 1");
    println!("  --mode-binding ctrl+space=cycle   default mode switch binding");
    println!("  --slot-binding shift-tap=cycle    internal slot switch (1+1+1 / 2+1)");
    println!("  --slot-binding alt+1=activate:1   jump to internal slot 1");
    println!();
    println!("Chinese:");
    println!("  --zh-scheme pinyin            full pinyin (default)");
    println!("  --zh-scheme wubi              wubi 98");
    println!("  --zh-scheme pinyin+wubi       both compete in the same slot");
    println!("  --double-pinyin               dual-key pinyin input");
    println!("  --shuangpin ziranma            natural-code double pinyin");
    println!("  --wubi 98                      wubi version (only 98)");
    println!(
        "  --wubi-table PATH              TSV code table (overrides installed Shuishan table)"
    );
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
        "  --font PATH                    Chinese/fallback font (default: installed MiSans + Lorchin Sans)"
    );
    println!(
        "  --ja-font PATH                 Japanese candidate font (default: installed Noto Sans CJK JP + Lorchin Sans)"
    );
    println!();
    println!("Mode 1 assembly (edit all three modes in config or settings):");
    println!("  --assembly 1+1|1+1+1|2+1|mixed  mode 1 type (slots alias = 1+1+1)");
    println!("  --mixed zh:1.0,ja:0.8,en:1.2   set mode 1 to mixed with weights");
    println!("  2+1 uses --slots a,b,c: a+b are mixed, c is the alternate switched by Shift");
    println!("  --no-reload                    disable config/dictionary hot reload");
    println!();
    println!("U/V modes:");
    println!(
        "  --u-trigger SPEC               U mode key (default enter+u), e.g. ctrl+u, alt+u or u"
    );
    println!(
        "  --v-trigger SPEC               V mode key (default enter+v), e.g. ctrl+v, alt+v or v"
    );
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
    println!("  --no-xwayland          disable XIM for X11/XWayland applications");
    println!("  --xim-name NAME        XIM server name (default: $XMODIFIERS @im= or miuni)");
    println!("  --steam-auto-config    also disable XIM in Steam game launch options");
    println!("  MIUNI_NO_XWAYLAND=1    same as --no-xwayland");
    println!("  MIUNI_XIM_NAME=NAME    override the XIM server name");
    println!();
    println!("Config file:");
    println!("  --config PATH    load TOML (default: $XDG_CONFIG_HOME/miuni/config.toml)");
    println!("  --no-config      ignore the config file");
    println!("  --print-config   print the effective configuration as JSON");
    println!("  --print-schema   print every settable option as JSON");
    println!("  MIUNI_CONFIG     environment override for the config file path");
    println!("  MIUNI_DATA_DIR   directory containing packaged dictionaries (and fonts)");
    println!("  MIUNI_FONT_DIR   directory containing packaged candidate fonts");
    println!();
    println!("--demo inserts a sample composition on activation for protocol testing.");
}

fn apply_config_overrides(args: &[String], config: &mut Config) -> Result<(), String> {
    let mut bindings: Vec<String> = Vec::new();
    let mut profile_bindings: Vec<String> = Vec::new();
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
            "--no-xwayland" | "--steam-auto-config" | "--no-steam-auto-config" => {}
            "--xim-name" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or("--xim-name needs a non-empty server name")?;
                if value.trim().is_empty() {
                    return Err("--xim-name needs a non-empty server name".to_owned());
                }
            }
            "--verbose" | "-v" => config.debug.verbose = true,
            "--demo" => config.debug.demo = true,
            "--slots" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or("--slots needs a value like zh,ja,en")?;
                let mut languages: Vec<String> = value
                    .split(',')
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect();
                if languages.is_empty() {
                    return Err("--slots needs at least one language".to_owned());
                }
                if languages.len() > 3 {
                    return Err("--slots accepts at most 3 languages".to_owned());
                }
                for language in &languages {
                    parse_language(language)?;
                }
                let pair = config.profiles.profiles[0].kind == "1+1";
                if !pair {
                    while languages.len() < 3 {
                        languages.push(languages.last().expect("non-empty").clone());
                    }
                } else if languages.len() != 2 {
                    return Err("1+1 mode --slots needs exactly two languages".to_owned());
                }
                config.profiles.profiles[0].languages = languages;
            }
            "--slot-binding" => {
                index += 1;
                bindings.push(
                    args.get(index)
                        .cloned()
                        .ok_or("--slot-binding needs <trigger>=<action>")?,
                );
            }
            "--mode-binding" => {
                index += 1;
                profile_bindings.push(
                    args.get(index)
                        .cloned()
                        .ok_or("--mode-binding needs <trigger>=<action>")?,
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
                let value = args
                    .get(index)
                    .ok_or("--assembly needs 1+1, 1+1+1/slots, 2+1 or mixed")?;
                match value.trim().to_ascii_lowercase().as_str() {
                    "1+1" => config.profiles.profiles[0].kind = "1+1".to_owned(),
                    "slots" | "1+1+1" => config.profiles.profiles[0].kind = "1+1+1".to_owned(),
                    "2+1" => config.profiles.profiles[0].kind = "2+1".to_owned(),
                    "mixed" | "mix" => config.profiles.profiles[0].kind = "mixed".to_owned(),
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
                config.profiles.profiles[0].kind = "mixed".to_owned();
                config.profiles.profiles[0].languages = members;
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
    if !profile_bindings.is_empty() {
        config.profiles.bindings = profile_bindings;
    }
    Ok(())
}

/// Keep large transient dictionary parse buffers out of glibc's retained
/// per-thread arenas. Without this, loading several tens-of-megabytes TSVs in
/// sequence leaves freed parser buffers mapped at the heap high-water mark and
/// inflates the long-running daemon's RSS by tens of megabytes.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn tune_allocator_for_lexicons() {
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn tune_allocator_for_lexicons() {}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tune_allocator_for_lexicons();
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

    let configured_languages = active_languages(&config);
    if !configured_languages
        .iter()
        .any(|language| has_module(*language))
    {
        eprintln!("notice: no module for any configured mode language; falling back to English");
        for profile in &mut config.profiles.profiles {
            profile.kind = "1+1+1".to_owned();
            profile.languages = vec!["en".to_owned(), "en".to_owned(), "en".to_owned()];
        }
    }
    let profiles = profiles_from_config(&config)?;
    let bindings = SlotBindings::parse(&config.slots.bindings)?;
    for (index, profile) in profiles.iter().enumerate() {
        println!(
            "mode {}: {} [{}]",
            index + 1,
            profile.kind.as_str(),
            profile
                .languages
                .iter()
                .map(|language| language.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    for language in active_languages(&config) {
        if !has_module(language) {
            eprintln!("warning: no module for {language} in configured modes");
        }
    }
    if config
        .profiles
        .bindings
        .iter()
        .any(|spec| spec.contains("ctrl+space"))
    {
        println!("Ctrl+Space: cycle mode 1 -> 2 -> 3");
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

    let mut state = State::new(config, config_path, args.clone(), bindings)?;
    event_queue.roundtrip(&mut state)?;
    state.initialize(&qh)?;
    state.start_xwayland();
    let steam_auto_disabled = args.iter().any(|arg| arg == "--no-steam-auto-config")
        || std::env::var("MIUNI_NO_STEAM_AUTO_CONFIG").is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        });
    let steam_auto_enabled = args.iter().any(|arg| arg == "--steam-auto-config")
        || std::env::var("MIUNI_STEAM_AUTO_CONFIG").is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        });
    if steam_auto_enabled && !steam_auto_disabled {
        steam_config::spawn_watcher(state.verbose);
    }

    println!(
        "Miuni ready. mode {}/{}: {} active {} (Ctrl+Space cycles modes)",
        state.profile_active + 1,
        PROFILE_COUNT,
        state.current_kind().as_str(),
        state.active_slot_label()
    );
    for binding in state.profile_bindings.bindings() {
        println!("  mode {:?} -> {:?}", binding.trigger, binding.action);
    }
    for binding in state.bindings.bindings() {
        println!("  slot {:?} -> {:?}", binding.trigger, binding.action);
    }
    println!(
        "Space: complete/commit, Up/Down: select candidate, Left/Right: page, \
         Tab: next candidate, Enter: raw commit, Esc: cancel"
    );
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

    let mut x11_ready = true;
    loop {
        event_queue.flush()?;
        event_queue.dispatch_pending(&mut state)?;
        state.process_due_repeat(&qh);
        state.process_xwayland(&qh, x11_ready);
        event_queue.flush()?;
        if state.quit {
            break;
        }

        let timeout = match (state.repeat_timeout(), state.xwayland.retry_timeout()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
        .map_or(-1, |duration| {
            let millis = duration.as_micros().div_ceil(1_000);
            i32::try_from(millis).unwrap_or(i32::MAX)
        });
        let Some(guard) = event_queue.prepare_read() else {
            continue;
        };
        let x11_fd = state.xwayland.fd();
        let mut fds = [
            libc::pollfd {
                fd: guard.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: x11_fd.unwrap_or(-1),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let nfds = if x11_fd.is_some() { 2 } else { 1 };
        // Safety: `fds` points to `nfds` initialized pollfd entries.  Native
        // Wayland keeps using the exact same single-fd fast path when
        // XWayland is not connected; when it is, poll waits on both sockets
        // without any extra thread or periodic wakeup.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), nfds, timeout) };
        x11_ready = false;
        if ready > 0 {
            if fds[0].revents != 0 {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(error))
                        if error.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(error) => return Err(error.into()),
                }
            }
            if nfds == 2 && fds[1].revents != 0 {
                x11_ready = true;
            }
        } else if ready < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::Interrupted {
                return Err(error.into());
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use miuni_module::{Completion, LatticeEdge};

    #[test]
    fn hardware_function_keys_are_passed_through_untouched() {
        for keysym in [
            xkb::keysyms::KEY_F1,
            xkb::keysyms::KEY_F12,
            xkb::keysyms::KEY_F35,
            xkb::keysyms::KEY_XF86MonBrightnessUp,
            xkb::keysyms::KEY_XF86MonBrightnessDown,
            xkb::keysyms::KEY_XF86AudioRaiseVolume,
            xkb::keysyms::KEY_XF86AudioLowerVolume,
            xkb::keysyms::KEY_XF86AudioMute,
            xkb::keysyms::KEY_XF86Calculator,
            xkb::keysyms::KEY_XF86Tools,
            0x1008_1200,
        ] {
            assert!(is_hardware_function_keysym(keysym), "{keysym:#x}");
        }
        for keysym in [
            u32::from(b'a'),
            u32::from(b'1'),
            xkb::keysyms::KEY_space,
            xkb::keysyms::KEY_Return,
            xkb::keysyms::KEY_Escape,
            xkb::keysyms::KEY_BackSpace,
            xkb::keysyms::KEY_Shift_L,
        ] {
            assert!(!is_hardware_function_keysym(keysym), "{keysym:#x}");
        }
    }

    #[test]
    fn anti_mistouch_only_covers_ascii_letters_and_digits() {
        for ch in ['a', 'z', 'A', 'Z', '0', '9'] {
            assert!(is_anti_mistouch_keysym(u32::from(ch)), "{ch}");
        }
        assert!(is_anti_mistouch_keysym(xkb::keysyms::KEY_KP_1));
        for keysym in [
            xkb::keysyms::KEY_space,
            xkb::keysyms::KEY_BackSpace,
            xkb::keysyms::KEY_Return,
            xkb::keysyms::KEY_Left,
            xkb::keysyms::KEY_Escape,
            xkb::keysyms::KEY_Shift_L,
            u32::from(b'!'),
            u32::from(b'-'),
        ] {
            assert!(!is_anti_mistouch_keysym(keysym), "{keysym:#x}");
        }
    }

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

    fn test_config_for(language: &str) -> Config {
        let mut config = Config::default();
        for profile in &mut config.profiles.profiles {
            profile.kind = "1+1+1".to_owned();
            profile.languages = vec![language.to_owned(); 3];
        }
        config
    }

    #[test]
    fn profile_languages_map_to_internal_slots() {
        let mut config = Config::default();
        config.profiles.profiles[0] = miuni_config::ProfileConfig {
            kind: "1+1".to_owned(),
            languages: vec!["zh".to_owned(), "en".to_owned()],
        };
        let profiles = profiles_from_config(&config).expect("profiles");
        assert_eq!(
            slots_for_profile(&profiles[0]).slots(),
            &[LanguageId::ZH, LanguageId::EN, LanguageId::EN]
        );
        assert_eq!(
            active_languages(&config),
            vec![LanguageId::ZH, LanguageId::EN, LanguageId::JA,]
        );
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
        let mut state = State::new(Config::default(), None, Vec::new(), SlotBindings::default())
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
    fn mixed_profile_builds_all_three_modules_and_weighted_assembly() {
        let mut config = Config::default();
        config.profiles.profiles[0] = miuni_config::ProfileConfig {
            kind: "mixed".to_owned(),
            languages: vec![
                "zh:1.0".to_owned(),
                "ja:0.8".to_owned(),
                "en:1.2".to_owned(),
            ],
        };
        assert_eq!(
            active_languages(&config),
            vec![LanguageId::ZH, LanguageId::JA, LanguageId::EN]
        );
        let mut coordinator = coordinator_for_profile(&config, &UserDictStore::default(), 0, 0)
            .expect("mixed coordinator");
        assert_eq!(coordinator.assembly().weight_of(LanguageId::JA), Some(0.8));
        coordinator.push_text("wohello");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("我hello"));
    }

    #[test]
    fn pair_mode_assembly_switches_between_pair_and_single() {
        let config = Config::default();
        let pair = config.profile_assembly(1, 0).expect("pair assembly");
        assert_eq!(
            pair.languages().collect::<Vec<_>>(),
            vec![LanguageId::ZH, LanguageId::EN]
        );
        assert_eq!(pair.weight_of(LanguageId::EN), Some(1.2));

        let single = config.profile_assembly(1, 1).expect("single assembly");
        assert_eq!(single.languages().collect::<Vec<_>>(), vec![LanguageId::JA]);

        assert_eq!(apply_pair_slot_action(0, SlotAction::Cycle), Ok(1));
        assert_eq!(apply_pair_slot_action(1, SlotAction::Cycle), Ok(0));
        assert_eq!(
            apply_pair_slot_action(
                0,
                SlotAction::Toggle {
                    first: 0,
                    second: 1
                }
            ),
            Ok(1)
        );
        assert_eq!(apply_pair_slot_action(1, SlotAction::Activate(0)), Ok(0));
        assert_eq!(
            apply_pair_slot_action(0, SlotAction::Activate(2)),
            Err(SlotConfigError::InvalidSlot(2))
        );
    }

    #[test]
    fn pair_mode_coordinator_mixes_pair_and_switches_to_single() {
        let config = Config::default();
        let mut coordinator = coordinator_for_profile(&config, &UserDictStore::default(), 1, 0)
            .expect("pair coordinator");
        coordinator.push_text("wohello");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("我hello"));

        coordinator.clear();
        coordinator.set_assembly(config.profile_assembly(1, 1).expect("single assembly"));
        coordinator.push_text("kani");
        assert!(coordinator.selected_surface().is_some());
        assert_ne!(coordinator.selected_surface().as_deref(), Some("kani"));
    }

    #[test]
    fn ctrl_space_cycles_three_modes() {
        let config = test_config_for("en");
        let bindings = SlotBindings::parse(&config.slots.bindings).expect("bindings");
        let mut state = State::new(config, None, Vec::new(), bindings).expect("state");
        let action = state
            .profile_bindings
            .resolve(&SlotTrigger::Chord {
                keysym: xkb::keysyms::KEY_space,
                modifiers: Modifiers::CTRL,
            })
            .expect("ctrl+space cycle");
        assert_eq!(state.profile_active, 0);
        state.apply_profile_action(action);
        assert_eq!(state.profile_active, 1);
        state.apply_profile_action(action);
        assert_eq!(state.profile_active, 2);
        state.apply_profile_action(action);
        assert_eq!(state.profile_active, 0);
    }

    #[test]
    fn mode_bindings_default_and_single_key() {
        let mut config = Config::default();
        let bindings = ModeBindings::from_config(&config).expect("defaults");
        assert!(bindings.uses_leader(xkb::keysyms::KEY_Return, Modifiers::NONE));
        assert_eq!(
            bindings.resolve_leader(xkb::keysyms::KEY_Return, u32::from(b'u'), Modifiers::NONE),
            Some(InputMode::U)
        );
        assert_eq!(
            bindings.resolve_leader(xkb::keysyms::KEY_Return, u32::from(b'U'), Modifiers::NONE),
            Some(InputMode::U)
        );
        assert_eq!(
            bindings.resolve_leader(xkb::keysyms::KEY_Return, u32::from(b'v'), Modifiers::NONE),
            Some(InputMode::V)
        );
        assert_eq!(
            bindings.resolve_leader(xkb::keysyms::KEY_Return, u32::from(b'u'), Modifiers::CTRL),
            None
        );
        assert_eq!(
            bindings.resolve(u32::from(b'u'), Modifiers::CTRL, false),
            None
        );

        config.modes.u.trigger = "ctrl+u".to_owned();
        config.modes.v.trigger = "ctrl+v".to_owned();
        let bindings = ModeBindings::from_config(&config).expect("ctrl chords");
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
        let bindings = SlotBindings::parse(&config.slots.bindings).expect("bindings");
        let mut state =
            State::new(config, Some(path.clone()), Vec::new(), bindings).expect("state");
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
        let mut config = test_config_for("ja");
        config.ja.dictionary = path.display().to_string();
        let mut coordinator =
            coordinator_for_profile(&config, &UserDictStore::default(), 0, 0).expect("coordinator");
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

        let config = test_config_for("zh");
        let mut coordinator = coordinator_for_profile(&config, &store, 0, 0).expect("coordinator");
        coordinator.push_text("nihao");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("自定义"));
    }

    #[test]
    fn context_menu_labels_and_row_math() {
        let mut config = test_config_for("en");
        config.user_dict.enabled = false;
        let bindings = SlotBindings::parse(&config.slots.bindings).expect("bindings");
        let mut state = State::new(config, None, Vec::new(), bindings).expect("state");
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
        let mut config = test_config_for("en");
        config.user_dict.enabled = false;
        let bindings = SlotBindings::parse(&config.slots.bindings).expect("bindings");
        let mut state = State::new(config, None, Vec::new(), bindings).expect("state");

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
    fn key_repeat_follows_delay_and_rate_and_stops_on_release() {
        let mut repeat = KeyRepeat::default();
        let start = Instant::now();
        // Disabled until repeat_info arrives.
        repeat.press(100, 14, start);
        assert!(repeat.deadline().is_none());
        assert!(repeat.take_due(start + Duration::from_secs(1)).is_none());

        repeat.configure(20, 500);
        repeat.press(100, 14, start);
        assert_eq!(repeat.deadline(), Some(start + Duration::from_millis(500)));
        assert!(
            repeat
                .take_due(start + Duration::from_millis(499))
                .is_none()
        );
        assert_eq!(
            repeat.take_due(start + Duration::from_millis(500)),
            Some((100, 14))
        );
        assert_eq!(repeat.take_due(start + Duration::from_millis(549)), None);
        assert_eq!(
            repeat.take_due(start + Duration::from_millis(550)),
            Some((100, 14))
        );

        repeat.release(15);
        assert!(repeat.deadline().is_some());
        repeat.release(14);
        assert!(repeat.deadline().is_none());

        repeat.configure(0, 500);
        repeat.press(100, 14, start);
        assert!(repeat.deadline().is_none());
    }

    #[test]
    fn candidate_paging_math_handles_edges() {
        assert_eq!(candidate_page_bounds(0, 0, 5), (0, 0));
        assert_eq!(candidate_page_bounds(8, 0, 5), (0, 5));
        assert_eq!(candidate_page_bounds(8, 5, 5), (5, 8));
        assert_eq!(candidate_page_bounds(8, 99, 5), (5, 8));
        assert_eq!(candidate_page_target(8, 0, 5, 1), Some(5));
        assert_eq!(candidate_page_target(8, 0, 5, -1), None);
        assert_eq!(candidate_page_target(8, 5, 5, 1), None);
        assert_eq!(candidate_page_target(8, 7, 5, -1), Some(0));
        assert_eq!(candidate_page_target(0, 0, 5, 1), None);
    }

    #[test]
    fn mode_candidates_page_and_select_with_arrows() {
        let mut config = test_config_for("en");
        config.user_dict.enabled = false;
        config.candidates.page_size = 2;
        let bindings = SlotBindings::parse(&config.slots.bindings).expect("bindings");
        let mut state = State::new(config, None, Vec::new(), bindings).expect("state");
        state.input_mode = InputMode::V;
        state.mode_candidates = vec![
            "①".to_owned(),
            "②".to_owned(),
            "③".to_owned(),
            "④".to_owned(),
            "⑤".to_owned(),
        ];
        state.mode_selected = 0;
        assert_eq!(state.display_candidates(), vec!["①", "②"]);
        assert_eq!(state.display_selected(), 0);

        assert!(state.scroll_selection(1));
        assert_eq!(state.display_selected(), 1);
        assert!(state.scroll_selection(1));
        assert_eq!(state.mode_selected, 2);
        assert_eq!(state.display_candidates(), vec!["③", "④"]);
        assert_eq!(state.display_selected(), 0);

        assert!(state.page_candidates(-1));
        assert_eq!(state.mode_selected, 0);
        assert_eq!(state.display_candidates(), vec!["①", "②"]);
        assert!(!state.page_candidates(-1));

        assert!(state.page_candidates(1));
        assert_eq!(state.mode_selected, 2);
        assert!(state.page_candidates(1));
        assert_eq!(state.mode_selected, 4);
        assert_eq!(state.display_candidates(), vec!["⑤"]);
        assert!(!state.page_candidates(1));
    }

    #[test]
    fn system_words_are_protected_from_personal_actions() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut config = test_config_for("zh");
        config.user_dict.dir = directory.path().display().to_string();
        config.user_dict.default = "personal".to_owned();
        let bindings = SlotBindings::parse(&config.slots.bindings).expect("bindings");
        let mut state = State::new(config, None, Vec::new(), bindings).expect("state");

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
        let mut config = test_config_for("zh");
        config.zh.traditional = true;
        let mut coordinator =
            coordinator_for_profile(&config, &UserDictStore::default(), 0, 0).expect("coordinator");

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
        let mut config = test_config_for("ja");
        config.ja.dictionary = path.display().to_string();

        let mut plain =
            coordinator_for_profile(&config, &UserDictStore::default(), 0, 0).expect("coordinator");
        plain.push_text("gakkou");
        assert_eq!(plain.selected_surface().as_deref(), Some("学校"));

        config.ja.kyujitai = true;
        let mut old =
            coordinator_for_profile(&config, &UserDictStore::default(), 0, 0).expect("coordinator");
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

    #[test]
    fn xwayland_cli_flags_parse_and_are_accepted_by_overrides() {
        let args = vec![
            "--no-xwayland".to_owned(),
            "--xim-name".to_owned(),
            "miuni-test".to_owned(),
        ];
        let mut config = Config::default();
        apply_config_overrides(&args, &mut config).expect("flags accepted");
        let options = XWaylandOptions::from_args(&args, false).expect("options");
        assert!(!options.enabled);
        assert_eq!(options.im_name.as_deref(), Some("miuni-test"));
        assert!(XWaylandOptions::from_args(&["--xim-name".to_owned()], false).is_err());
        assert!(
            XWaylandOptions::from_args(&["--xim-name".to_owned(), "   ".to_owned()], false)
                .is_err()
        );
    }

    #[test]
    fn xim_frontend_and_popup_coordinates() {
        let mut config = test_config_for("en");
        config.user_dict.enabled = false;
        let bindings = SlotBindings::parse(&config.slots.bindings).expect("bindings");
        let mut state = State::new(config, None, Vec::new(), bindings).expect("state");
        let focus = XimFocus {
            client_id: 1,
            ic_id: 1,
            input_style: InputStyle::PREEDIT_POSITION | InputStyle::STATUS_NOTHING,
            client_window: 1,
            focus_window: 1,
        };
        assert_eq!(state.active_frontend(), None);
        state.xim_focus = Some(focus);
        assert_eq!(state.active_frontend(), Some(ActiveFrontend::Xim));
        assert!(state.input_active());
        state.active = true;
        assert_eq!(state.active_frontend(), Some(ActiveFrontend::Wayland));

        state.xim_popup_geom = Some(XimPopupGeometry {
            scale: 1.5,
            preedit_rows: 1,
        });
        let (x, y) = state.xim_pointer_position(150, 24 + 33 + 15).unwrap();
        assert!((x - 100.0).abs() < 0.01);
        assert!((y - 26.0).abs() < 0.01, "y={y}");
    }

    #[test]
    fn xim_capture_is_opt_in_and_position_styles_activate_automatically() {
        assert!(!xim_style_implies_text_input(
            InputStyle::PREEDIT_NOTHING | InputStyle::STATUS_NOTHING
        ));
        assert!(!xim_style_implies_text_input(
            InputStyle::PREEDIT_CALLBACKS | InputStyle::STATUS_NOTHING
        ));
        assert!(xim_style_implies_text_input(
            InputStyle::PREEDIT_POSITION | InputStyle::STATUS_NOTHING
        ));
        assert!(xim_style_implies_text_input(
            InputStyle::PREEDIT_AREA | InputStyle::STATUS_NOTHING
        ));

        let mut config = test_config_for("en");
        config.user_dict.enabled = false;
        let bindings = SlotBindings::parse(&config.slots.bindings).expect("bindings");
        let mut state = State::new(config, None, Vec::new(), bindings).expect("state");
        let focus = XimFocus {
            client_id: 1,
            ic_id: 1,
            input_style: InputStyle::PREEDIT_CALLBACKS | InputStyle::STATUS_NOTHING,
            client_window: 1,
            focus_window: 1,
        };
        state.xim_focus = Some(focus);
        assert!(!state.xim_capture, "XIM must start in passthrough mode");

        state.set_xim_capture(true);
        assert!(state.xim_capture);
        state.set_xim_capture(false);
        assert!(!state.xim_capture);

        // A caret anchor reported by an editable field enables composition.
        state.handle_xim_text_input(focus);
        assert!(state.xim_capture);
        state.reset_input_session_state();
        assert!(!state.xim_capture);
    }
}
