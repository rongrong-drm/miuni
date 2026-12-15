//! 1+1+1 slot mode: three independent single-language slots with configurable
//! switch keys.
//!
//! Unlike the mixed assembly, this is the "traditional input method" shape: only
//! the active slot competes, and switching slots is an explicit user action.
//! Slots are independent, so a language may appear in more than one slot.

use std::fmt;

use crate::{Assembly, LanguageId};

pub const KEYSYM_SPACE: u32 = 0x0020;
const KEYSYM_TAB: u32 = 0xff09;
const KEYSYM_RETURN: u32 = 0xff0d;
const KEYSYM_ESCAPE: u32 = 0xff1b;

/// Modifier bit set. Kept dependency-free instead of pulling in `bitflags`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers(u8);

impl std::ops::BitOr for Modifiers {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl Modifiers {
    pub const NONE: Self = Self(0);
    pub const CTRL: Self = Self(1);
    pub const SHIFT: Self = Self(2);
    pub const ALT: Self = Self(4);
    pub const SUPER: Self = Self(8);

    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    Shift,
    Ctrl,
    Alt,
    Super,
}

impl Modifier {
    pub const fn modifiers(self) -> Modifiers {
        match self {
            Self::Shift => Modifiers::SHIFT,
            Self::Ctrl => Modifiers::CTRL,
            Self::Alt => Modifiers::ALT,
            Self::Super => Modifiers::SUPER,
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "shift" => Some(Self::Shift),
            "ctrl" | "control" => Some(Self::Ctrl),
            "alt" | "option" => Some(Self::Alt),
            "super" | "logo" | "win" | "meta" => Some(Self::Super),
            _ => None,
        }
    }
}

/// How a Shift tap is handled at the protocol level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShiftTapMode {
    /// Forward the Shift press/release immediately. A lone Shift is harmless in
    /// almost every text field, and shifted typing stays at zero latency.
    /// This is what mainstream input methods effectively do.
    #[default]
    Forward,
    /// Hold Shift inside the input method until it is known whether it was a
    /// tap. A tap is swallowed completely; Shift+key is replayed in order, at
    /// the cost of a small delay for every shifted key.
    Swallow,
}

impl ShiftTapMode {
    pub fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "forward" | "pass" | "a" => Some(Self::Forward),
            "swallow" | "consume" | "b" => Some(Self::Swallow),
            _ => None,
        }
    }
}

/// What the user did with the keyboard, already resolved by the platform layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotTrigger {
    /// A modifier pressed and released without any other key in between.
    ModifierTap(Modifier),
    /// A chord such as `ctrl+space`, requiring an exact modifier set.
    Chord { keysym: u32, modifiers: Modifiers },
    /// A two-key chord such as `enter+u`: hold `leader`, then press `keysym`.
    LeaderChord {
        leader: u32,
        keysym: u32,
        modifiers: Modifiers,
    },
}

impl SlotTrigger {
    /// Parse a trigger spec such as `shift-tap`, `ctrl+space`, `alt+1` or
    /// `enter+u`.
    pub fn parse(spec: &str) -> Option<Self> {
        parse_trigger(spec).ok()
    }

    pub fn is_chord(self) -> bool {
        matches!(self, Self::Chord { .. } | Self::LeaderChord { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotAction {
    /// a -> b -> c -> a
    Cycle,
    /// Jump to one slot.
    Activate(usize),
    /// Flip between two slots; from a third slot it goes to `first`.
    Toggle { first: usize, second: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotBinding {
    pub trigger: SlotTrigger,
    pub action: SlotAction,
}

#[derive(Clone, Debug, Default)]
pub struct SlotBindings {
    bindings: Vec<SlotBinding>,
}

impl SlotBindings {
    pub fn new(bindings: Vec<SlotBinding>) -> Self {
        Self { bindings }
    }

    /// Default: tap Shift to cycle a -> b -> c -> a.
    pub fn default_cycle() -> Self {
        Self::new(vec![SlotBinding {
            trigger: SlotTrigger::ModifierTap(Modifier::Shift),
            action: SlotAction::Cycle,
        }])
    }

    /// Whether any binding uses `leader` as the first key of a leader chord.
    pub fn uses_leader(&self, leader: u32, modifiers: Modifiers) -> bool {
        let leader = normalize_letter_keysym(leader);
        self.bindings.iter().any(|binding| {
            matches!(
                binding.trigger,
                SlotTrigger::LeaderChord {
                    leader: binding_leader,
                    modifiers: binding_modifiers,
                    ..
                } if binding_leader == leader && binding_modifiers == modifiers
            )
        })
    }

    /// Resolve a leader chord once the follower key is pressed.
    pub fn resolve_leader(
        &self,
        leader: u32,
        keysym: u32,
        modifiers: Modifiers,
    ) -> Option<SlotAction> {
        self.resolve(&SlotTrigger::LeaderChord {
            leader: normalize_letter_keysym(leader),
            keysym: normalize_letter_keysym(keysym),
            modifiers,
        })
    }

    /// Parse specs like `shift-tap=cycle` or `ctrl+space=toggle:0,2`.
    pub fn parse(specs: &[String]) -> Result<Self, SlotConfigError> {
        let mut bindings = Vec::with_capacity(specs.len());
        for spec in specs {
            let (trigger, action) = spec
                .split_once('=')
                .ok_or_else(|| SlotConfigError::MalformedBinding(spec.clone()))?;
            bindings.push(SlotBinding {
                trigger: parse_trigger(trigger)?,
                action: parse_action(action)?,
            });
        }
        Ok(Self::new(bindings))
    }

    pub fn bindings(&self) -> &[SlotBinding] {
        &self.bindings
    }

    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    /// First matching binding wins, so more specific chords can be listed first.
    pub fn resolve(&self, trigger: &SlotTrigger) -> Option<SlotAction> {
        self.bindings
            .iter()
            .find(|binding| binding.trigger == *trigger)
            .map(|binding| binding.action)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlotConfigError {
    MalformedBinding(String),
    UnknownTrigger(String),
    UnknownAction(String),
    InvalidSlot(usize),
    ToggleNeedsTwoSlots(usize, usize),
    UnsupportedLanguage(LanguageId),
}

impl fmt::Display for SlotConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedBinding(spec) => {
                write!(f, "binding must look like <trigger>=<action>, got {spec:?}")
            }
            Self::UnknownTrigger(trigger) => write!(f, "unknown trigger: {trigger:?}"),
            Self::UnknownAction(action) => write!(f, "unknown action: {action:?}"),
            Self::InvalidSlot(index) => write!(f, "invalid slot index: {index}"),
            Self::ToggleNeedsTwoSlots(first, second) => {
                write!(
                    f,
                    "toggle needs two different slots, got {first} and {second}"
                )
            }
            Self::UnsupportedLanguage(language) => {
                write!(f, "no module for language {language}")
            }
        }
    }
}

impl std::error::Error for SlotConfigError {}

/// Three independent single-language slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotSet {
    slots: [LanguageId; 3],
    active: usize,
}

impl SlotSet {
    pub fn new(slots: [LanguageId; 3]) -> Self {
        Self { slots, active: 0 }
    }

    pub fn slots(&self) -> &[LanguageId; 3] {
        &self.slots
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn active_language(&self) -> LanguageId {
        self.slots[self.active]
    }

    /// Only the active slot competes.
    pub fn assembly(&self) -> Assembly {
        Assembly::single(self.active_language())
    }

    pub fn set_slot(&mut self, index: usize, language: LanguageId) -> Result<(), SlotConfigError> {
        let Some(slot) = self.slots.get_mut(index) else {
            return Err(SlotConfigError::InvalidSlot(index));
        };
        *slot = language;
        Ok(())
    }

    pub fn activate(&mut self, index: usize) -> Result<usize, SlotConfigError> {
        if index >= self.slots.len() {
            return Err(SlotConfigError::InvalidSlot(index));
        }
        self.active = index;
        Ok(index)
    }

    pub fn cycle(&mut self) -> usize {
        self.active = (self.active + 1) % self.slots.len();
        self.active
    }

    pub fn toggle(&mut self, first: usize, second: usize) -> Result<usize, SlotConfigError> {
        if first >= self.slots.len() {
            return Err(SlotConfigError::InvalidSlot(first));
        }
        if second >= self.slots.len() {
            return Err(SlotConfigError::InvalidSlot(second));
        }
        if first == second {
            return Err(SlotConfigError::ToggleNeedsTwoSlots(first, second));
        }
        self.active = if self.active == second { first } else { second };
        Ok(self.active)
    }

    pub fn apply(&mut self, action: SlotAction) -> Result<usize, SlotConfigError> {
        match action {
            SlotAction::Cycle => Ok(self.cycle()),
            SlotAction::Activate(index) => self.activate(index),
            SlotAction::Toggle { first, second } => self.toggle(first, second),
        }
    }
}

fn normalize_letter_keysym(keysym: u32) -> u32 {
    if (u32::from(b'A')..=u32::from(b'Z')).contains(&keysym) {
        keysym + u32::from(b'a' - b'A')
    } else {
        keysym
    }
}

fn parse_trigger(spec: &str) -> Result<SlotTrigger, SlotConfigError> {
    let spec = spec.trim();
    if let Some(name) = spec.strip_suffix("-tap") {
        return Modifier::parse(name)
            .map(SlotTrigger::ModifierTap)
            .ok_or_else(|| SlotConfigError::UnknownTrigger(spec.to_owned()));
    }

    let mut modifiers = Modifiers::NONE;
    let mut keys = Vec::new();
    for part in spec.split('+').map(str::trim) {
        if part.is_empty() {
            return Err(SlotConfigError::UnknownTrigger(spec.to_owned()));
        }
        if keys.is_empty() {
            if let Some(modifier) = Modifier::parse(part) {
                modifiers.insert(modifier.modifiers());
                continue;
            }
        }
        keys.push(part);
    }

    let unknown = || SlotConfigError::UnknownTrigger(spec.to_owned());
    match keys.as_slice() {
        [key] => {
            let keysym = parse_keysym(key).ok_or_else(unknown)?;
            Ok(SlotTrigger::Chord { keysym, modifiers })
        }
        [leader, key] => {
            let leader = parse_keysym(leader).ok_or_else(unknown)?;
            let keysym = parse_keysym(key).ok_or_else(unknown)?;
            Ok(SlotTrigger::LeaderChord {
                leader,
                keysym,
                modifiers,
            })
        }
        _ => Err(unknown()),
    }
}

fn parse_keysym(name: &str) -> Option<u32> {
    match name.to_ascii_lowercase().as_str() {
        "space" => Some(KEYSYM_SPACE),
        "tab" => Some(KEYSYM_TAB),
        "enter" | "return" => Some(KEYSYM_RETURN),
        "escape" | "esc" => Some(KEYSYM_ESCAPE),
        other if other.len() == 1 => {
            let ch = other.chars().next()?;
            ch.is_ascii_graphic().then_some(ch as u32)
        }
        _ => None,
    }
}

fn parse_action(spec: &str) -> Result<SlotAction, SlotConfigError> {
    let spec = spec.trim();
    if spec.eq_ignore_ascii_case("cycle") {
        return Ok(SlotAction::Cycle);
    }
    if let Some(index) = spec.strip_prefix("activate:") {
        return index
            .trim()
            .parse::<usize>()
            .map(SlotAction::Activate)
            .map_err(|_| SlotConfigError::UnknownAction(spec.to_owned()));
    }
    if let Some(pair) = spec.strip_prefix("toggle:") {
        let (first, second) = pair
            .split_once(',')
            .ok_or_else(|| SlotConfigError::UnknownAction(spec.to_owned()))?;
        let first = first
            .trim()
            .parse::<usize>()
            .map_err(|_| SlotConfigError::UnknownAction(spec.to_owned()))?;
        let second = second
            .trim()
            .parse::<usize>()
            .map_err(|_| SlotConfigError::UnknownAction(spec.to_owned()))?;
        return Ok(SlotAction::Toggle { first, second });
    }
    Err(SlotConfigError::UnknownAction(spec.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZH: LanguageId = LanguageId::ZH;
    const JA: LanguageId = LanguageId::JA;
    const EN: LanguageId = LanguageId::EN;

    #[test]
    fn shift_tap_mode_parses_and_defaults_to_forward() {
        assert_eq!(ShiftTapMode::default(), ShiftTapMode::Forward);
        assert_eq!(ShiftTapMode::parse("forward"), Some(ShiftTapMode::Forward));
        assert_eq!(ShiftTapMode::parse("A"), Some(ShiftTapMode::Forward));
        assert_eq!(ShiftTapMode::parse("swallow"), Some(ShiftTapMode::Swallow));
        assert_eq!(ShiftTapMode::parse("consume"), Some(ShiftTapMode::Swallow));
        assert_eq!(ShiftTapMode::parse("nope"), None);
    }

    #[test]
    fn default_binding_cycles_on_shift_tap() {
        let bindings = SlotBindings::default_cycle();
        assert_eq!(
            bindings.resolve(&SlotTrigger::ModifierTap(Modifier::Shift)),
            Some(SlotAction::Cycle)
        );
        assert_eq!(
            bindings.resolve(&SlotTrigger::ModifierTap(Modifier::Ctrl)),
            None
        );
    }

    #[test]
    fn parses_shift_cycle_and_ctrl_space_toggle() {
        let bindings = SlotBindings::parse(&[
            "shift-tap=cycle".to_owned(),
            "ctrl+space=toggle:0,2".to_owned(),
        ])
        .expect("valid bindings");

        assert_eq!(
            bindings.resolve(&SlotTrigger::ModifierTap(Modifier::Shift)),
            Some(SlotAction::Cycle)
        );
        assert_eq!(
            bindings.resolve(&SlotTrigger::Chord {
                keysym: KEYSYM_SPACE,
                modifiers: Modifiers::CTRL,
            }),
            Some(SlotAction::Toggle {
                first: 0,
                second: 2
            })
        );
        // The chord requires an exact modifier set.
        assert_eq!(
            bindings.resolve(&SlotTrigger::Chord {
                keysym: KEYSYM_SPACE,
                modifiers: Modifiers::CTRL | Modifiers::ALT,
            }),
            None
        );
    }

    #[test]
    fn trigger_parse_supports_single_keys_and_chords() {
        assert_eq!(
            SlotTrigger::parse("ctrl+u"),
            Some(SlotTrigger::Chord {
                keysym: u32::from(b'u'),
                modifiers: Modifiers::CTRL,
            })
        );
        assert_eq!(
            SlotTrigger::parse("u"),
            Some(SlotTrigger::Chord {
                keysym: u32::from(b'u'),
                modifiers: Modifiers::NONE,
            })
        );
        assert!(SlotTrigger::parse("ctrl+u").is_some_and(SlotTrigger::is_chord));
        assert!(SlotTrigger::parse("shift-tap").is_some_and(|trigger| !trigger.is_chord()));
        assert!(SlotTrigger::parse("nope+u").is_none());

        let leader = SlotTrigger::parse("enter+U").expect("leader chord");
        assert_eq!(
            leader,
            SlotTrigger::LeaderChord {
                leader: KEYSYM_RETURN,
                keysym: u32::from(b'u'),
                modifiers: Modifiers::NONE,
            }
        );
        assert!(leader.is_chord());
        assert_eq!(
            SlotTrigger::parse("enter+u+v"),
            None,
            "only one leader and one follower key are allowed"
        );
    }

    #[test]
    fn resolves_leader_chords() {
        let bindings = SlotBindings::parse(&["enter+u=activate:1".to_owned()]).expect("valid");
        assert!(bindings.uses_leader(KEYSYM_RETURN, Modifiers::NONE));
        assert!(!bindings.uses_leader(KEYSYM_RETURN, Modifiers::CTRL));
        assert_eq!(
            bindings.resolve_leader(KEYSYM_RETURN, u32::from(b'U'), Modifiers::NONE),
            Some(SlotAction::Activate(1))
        );
        assert_eq!(
            bindings.resolve_leader(KEYSYM_RETURN, u32::from(b'v'), Modifiers::NONE),
            None
        );
    }

    #[test]
    fn parses_activate_and_letter_chords() {
        let bindings =
            SlotBindings::parse(&["alt+1=activate:1".to_owned()]).expect("valid bindings");
        assert_eq!(
            bindings.resolve(&SlotTrigger::Chord {
                keysym: u32::from(b'1'),
                modifiers: Modifiers::ALT,
            }),
            Some(SlotAction::Activate(1))
        );
    }

    #[test]
    fn rejects_malformed_bindings() {
        assert!(matches!(
            SlotBindings::parse(&["shift-tap".to_owned()]),
            Err(SlotConfigError::MalformedBinding(_))
        ));
        assert!(matches!(
            SlotBindings::parse(&["nope+space=cycle".to_owned()]),
            Err(SlotConfigError::UnknownTrigger(_))
        ));
        assert!(matches!(
            SlotBindings::parse(&["ctrl+space=explode".to_owned()]),
            Err(SlotConfigError::UnknownAction(_))
        ));
    }

    #[test]
    fn cycle_rotates_through_three_languages() {
        let mut slots = SlotSet::new([ZH, JA, EN]);
        assert_eq!(slots.active_language(), ZH);
        assert_eq!(slots.cycle(), 1);
        assert_eq!(slots.active_language(), JA);
        assert_eq!(slots.cycle(), 2);
        assert_eq!(slots.active_language(), EN);
        assert_eq!(slots.cycle(), 0);
        assert_eq!(slots.active_language(), ZH);
    }

    #[test]
    fn toggle_flips_between_two_slots() {
        let mut slots = SlotSet::new([ZH, JA, EN]);

        // a <-> b
        assert_eq!(slots.toggle(0, 1), Ok(1));
        assert_eq!(slots.active_index(), 1);
        assert_eq!(slots.toggle(0, 1), Ok(0));
        assert_eq!(slots.active_index(), 0);

        // a <-> c, starting from a third slot goes to `second`.
        assert_eq!(slots.toggle(0, 2), Ok(2));
        assert_eq!(slots.toggle(0, 2), Ok(0));
        assert_eq!(slots.activate(1), Ok(1));
        assert_eq!(slots.toggle(0, 2), Ok(2));
    }

    #[test]
    fn toggle_requires_two_distinct_valid_slots() {
        let mut slots = SlotSet::new([ZH, JA, EN]);
        assert_eq!(
            slots.toggle(1, 1),
            Err(SlotConfigError::ToggleNeedsTwoSlots(1, 1))
        );
        assert_eq!(slots.toggle(0, 3), Err(SlotConfigError::InvalidSlot(3)));
        assert_eq!(slots.activate(3), Err(SlotConfigError::InvalidSlot(3)));
    }

    #[test]
    fn slots_are_customizable_and_may_repeat_languages() {
        let mut slots = SlotSet::new([ZH, JA, EN]);
        slots.set_slot(2, LanguageId("ko")).expect("valid slot");
        assert_eq!(slots.slots(), &[ZH, JA, LanguageId("ko")]);

        // Slots are independent; the same language may occupy two of them.
        slots.set_slot(1, ZH).expect("valid slot");
        assert_eq!(slots.slots(), &[ZH, ZH, LanguageId("ko")]);
    }

    #[test]
    fn active_slot_maps_to_a_single_language_assembly() {
        let mut slots = SlotSet::new([ZH, JA, EN]);
        slots.activate(2).expect("valid slot");
        let assembly = slots.assembly();
        assert_eq!(assembly.len(), 1);
        assert_eq!(assembly.languages().collect::<Vec<_>>(), vec![EN]);
    }
}
