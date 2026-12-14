//! Shared, dependency-free types for Miuni.

use std::fmt;

mod slots;

pub use slots::{
    KEYSYM_SPACE, Modifier, Modifiers, ShiftTapMode, SlotAction, SlotBinding, SlotBindings,
    SlotConfigError, SlotSet, SlotTrigger,
};

/// A byte offset into the raw input buffer.
pub type BytePos = usize;

/// Compile-time language identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LanguageId(pub &'static str);

impl LanguageId {
    pub const ZH: Self = Self("zh");
    pub const JA: Self = Self("ja");
    pub const EN: Self = Self("en");

    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for LanguageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// Compile-time input scheme identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModuleId(pub &'static str);

impl ModuleId {
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for ModuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// Maximum number of languages in one assembly.
///
/// This is a product constraint (the "pick 3 of N" UI), not an architectural
/// one. The pool itself is unbounded; only the active selection is capped.
pub const MAX_ASSEMBLY_SLOTS: usize = 3;

/// One language slot inside an assembly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LanguageSlot {
    pub language: LanguageId,
    /// Relative prior. Must be finite and positive.
    pub weight: f32,
}

impl LanguageSlot {
    pub const fn new(language: LanguageId, weight: f32) -> Self {
        Self { language, weight }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssemblyError {
    Empty,
    TooMany { max: usize, actual: usize },
    Duplicate(LanguageId),
    InvalidWeight(LanguageId),
    InvalidGroupWeight,
}

impl fmt::Display for AssemblyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("assembly needs at least one language"),
            Self::TooMany { max, actual } => {
                write!(f, "assembly has {actual} languages, at most {max} allowed")
            }
            Self::Duplicate(language) => write!(f, "duplicate language in assembly: {language}"),
            Self::InvalidWeight(language) => {
                write!(f, "invalid weight for language: {language}")
            }
            Self::InvalidGroupWeight => f.write_str("invalid group weight"),
        }
    }
}

const MIN_EFFECTIVE_WEIGHT: f32 = 1e-3;
const MAX_EFFECTIVE_WEIGHT: f32 = 1e3;

/// One node of an assembly tree.
///
/// `1`, `1+1`, `2+1` and `1+1+1` all use this same shape: a weighted group of
/// leaves. Grouping is kept so that a pair can be stored, weighted and reused
/// as a single part of a larger assembly.
#[derive(Clone, Debug, PartialEq)]
pub enum AssemblyNode {
    Language(LanguageSlot),
    Group {
        weight: f32,
        children: Vec<AssemblyNode>,
    },
}

impl AssemblyNode {
    pub fn leaf(language: LanguageId, weight: f32) -> Self {
        Self::Language(LanguageSlot::new(language, weight))
    }

    pub fn group(weight: f32, children: Vec<AssemblyNode>) -> Self {
        Self::Group { weight, children }
    }
}

/// The active selection: a weighted composition of 1..=3 languages.
///
/// Leaves are flattened in order of first appearance; that order defines the
/// slot order of every per-position score vector. Because the language pool is
/// separate, adding a language to the pool never shifts existing slots.
///
/// Effective weight of a language is the product of the weights along its path,
/// so `2` and `1+1` differ in grouping and weighting but not in kind.
#[derive(Clone, Debug, PartialEq)]
pub struct Assembly {
    root: AssemblyNode,
    flat: Vec<LanguageSlot>,
}

impl Assembly {
    fn from_root(root: AssemblyNode) -> Result<Self, AssemblyError> {
        let mut seen = Vec::new();
        validate_node(&root, &mut seen)?;

        let mut flat = Vec::new();
        flatten_node(&root, 1.0, &mut flat);
        debug_assert!(
            !flat.is_empty(),
            "validated assemblies have at least one leaf"
        );
        Ok(Self { root, flat })
    }

    /// A flat selection such as `1`, `1+1` or `1+1+1`.
    pub fn try_new(slots: impl IntoIterator<Item = LanguageSlot>) -> Result<Self, AssemblyError> {
        let mut children = Vec::new();
        for slot in slots {
            children.push(AssemblyNode::Language(slot));
        }
        Self::from_root(AssemblyNode::group(1.0, children))
    }

    pub fn single(language: LanguageId) -> Self {
        Self::from_root(AssemblyNode::leaf(language, 1.0)).expect("single language is valid")
    }

    /// Compose existing assemblies into one weighted group: `2+1`, `1+1`, and so on.
    pub fn group(
        weight: f32,
        parts: impl IntoIterator<Item = Assembly>,
    ) -> Result<Self, AssemblyError> {
        let children = parts.into_iter().map(|part| part.root).collect::<Vec<_>>();
        Self::from_root(AssemblyNode::group(weight, children))
    }

    pub fn root(&self) -> &AssemblyNode {
        &self.root
    }

    /// Flattened leaves with effective weights, in slot order.
    pub fn slots(&self) -> &[LanguageSlot] {
        &self.flat
    }

    pub fn languages(&self) -> impl Iterator<Item = LanguageId> + '_ {
        self.flat.iter().map(|slot| slot.language)
    }

    pub fn len(&self) -> usize {
        self.flat.len()
    }

    pub fn is_empty(&self) -> bool {
        self.flat.is_empty()
    }

    /// Position of `language` in this selection, or `None` when not selected.
    pub fn position(&self, language: LanguageId) -> Option<usize> {
        self.flat.iter().position(|slot| slot.language == language)
    }

    pub fn contains(&self, language: LanguageId) -> bool {
        self.position(language).is_some()
    }

    pub fn weight_of(&self, language: LanguageId) -> Option<f32> {
        self.flat
            .iter()
            .find(|slot| slot.language == language)
            .map(|slot| slot.weight)
    }

    /// Replace the whole selection with a flat one.
    pub fn with_slots(
        &self,
        slots: impl IntoIterator<Item = LanguageSlot>,
    ) -> Result<Self, AssemblyError> {
        Self::try_new(slots)
    }

    /// Change one language's weight while keeping the grouping.
    pub fn with_weight(&self, language: LanguageId, weight: f32) -> Result<Self, AssemblyError> {
        if !(weight.is_finite() && weight > 0.0) {
            return Err(AssemblyError::InvalidWeight(language));
        }
        let mut root = self.root.clone();
        if !replace_leaf_weight(&mut root, language, weight) {
            return Err(AssemblyError::InvalidWeight(language));
        }
        Self::from_root(root)
    }

    /// Swap the language in one slot. This is the "pick another language from
    /// the pool" operation and never touches the other slots.
    pub fn substituting(&self, index: usize, slot: LanguageSlot) -> Result<Self, AssemblyError> {
        let mut root = self.root.clone();
        let mut seen = 0;
        if !replace_leaf_at(&mut root, &mut seen, index, slot) {
            return Err(AssemblyError::Empty);
        }
        Self::from_root(root)
    }
}

fn validate_node(node: &AssemblyNode, seen: &mut Vec<LanguageId>) -> Result<(), AssemblyError> {
    match node {
        AssemblyNode::Language(slot) => {
            if !(slot.weight.is_finite() && slot.weight > 0.0) {
                return Err(AssemblyError::InvalidWeight(slot.language));
            }
            if seen.contains(&slot.language) {
                return Err(AssemblyError::Duplicate(slot.language));
            }
            seen.push(slot.language);
            if seen.len() > MAX_ASSEMBLY_SLOTS {
                return Err(AssemblyError::TooMany {
                    max: MAX_ASSEMBLY_SLOTS,
                    actual: seen.len(),
                });
            }
            Ok(())
        }
        AssemblyNode::Group { weight, children } => {
            if !(weight.is_finite() && *weight > 0.0) {
                return Err(AssemblyError::InvalidGroupWeight);
            }
            if children.is_empty() {
                return Err(AssemblyError::Empty);
            }
            for child in children {
                validate_node(child, seen)?;
            }
            Ok(())
        }
    }
}

fn flatten_node(node: &AssemblyNode, scale: f32, out: &mut Vec<LanguageSlot>) {
    match node {
        AssemblyNode::Language(slot) => out.push(LanguageSlot::new(
            slot.language,
            (scale * slot.weight).clamp(MIN_EFFECTIVE_WEIGHT, MAX_EFFECTIVE_WEIGHT),
        )),
        AssemblyNode::Group { weight, children } => {
            let next = (scale * weight).clamp(MIN_EFFECTIVE_WEIGHT, MAX_EFFECTIVE_WEIGHT);
            for child in children {
                flatten_node(child, next, out);
            }
        }
    }
}

fn replace_leaf_weight(node: &mut AssemblyNode, language: LanguageId, weight: f32) -> bool {
    match node {
        AssemblyNode::Language(slot) if slot.language == language => {
            slot.weight = weight;
            true
        }
        AssemblyNode::Language(_) => false,
        AssemblyNode::Group { children, .. } => children
            .iter_mut()
            .any(|child| replace_leaf_weight(child, language, weight)),
    }
}

fn replace_leaf_at(
    node: &mut AssemblyNode,
    seen: &mut usize,
    index: usize,
    slot: LanguageSlot,
) -> bool {
    match node {
        AssemblyNode::Language(current) => {
            if *seen == index {
                *current = slot;
                true
            } else {
                *seen += 1;
                false
            }
        }
        AssemblyNode::Group { children, .. } => children
            .iter_mut()
            .any(|child| replace_leaf_at(child, seen, index, slot)),
    }
}

/// High-level content purpose reported by the application/compositor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContentPurpose {
    #[default]
    Normal,
    Email,
    Url,
    Password,
    Number,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembly_rejects_invalid_selections() {
        assert_eq!(Assembly::try_new([]).unwrap_err(), AssemblyError::Empty);
        assert_eq!(
            Assembly::try_new([
                LanguageSlot::new(LanguageId::ZH, 1.0),
                LanguageSlot::new(LanguageId::ZH, 1.0),
            ])
            .unwrap_err(),
            AssemblyError::Duplicate(LanguageId::ZH)
        );
        assert_eq!(
            Assembly::try_new([LanguageSlot::new(LanguageId::ZH, 0.0)]).unwrap_err(),
            AssemblyError::InvalidWeight(LanguageId::ZH)
        );
        assert!(matches!(
            Assembly::try_new([
                LanguageSlot::new(LanguageId::ZH, 1.0),
                LanguageSlot::new(LanguageId::JA, 1.0),
                LanguageSlot::new(LanguageId::EN, 1.0),
                LanguageSlot::new(LanguageId("ko"), 1.0),
            ]),
            Err(AssemblyError::TooMany { max: 3, actual: 4 })
        ));
    }

    #[test]
    fn substituting_swaps_one_language_and_keeps_order() {
        let assembly = Assembly::try_new([
            LanguageSlot::new(LanguageId::ZH, 1.0),
            LanguageSlot::new(LanguageId::JA, 0.8),
        ])
        .unwrap();

        let swapped = assembly
            .substituting(1, LanguageSlot::new(LanguageId("ko"), 1.2))
            .unwrap();

        assert_eq!(swapped.len(), 2);
        assert_eq!(swapped.slots()[0].language, LanguageId::ZH);
        assert_eq!(swapped.slots()[1].language, LanguageId("ko"));
        assert_eq!(swapped.weight_of(LanguageId("ko")), Some(1.2));
        assert_eq!(swapped.position(LanguageId::JA), None);
    }

    #[test]
    fn pool_size_does_not_affect_slot_positions() {
        let three = Assembly::try_new([
            LanguageSlot::new(LanguageId::ZH, 1.0),
            LanguageSlot::new(LanguageId::JA, 1.0),
            LanguageSlot::new(LanguageId::EN, 1.0),
        ])
        .unwrap();
        let other_three = Assembly::try_new([
            LanguageSlot::new(LanguageId("ko"), 1.0),
            LanguageSlot::new(LanguageId("de"), 1.0),
            LanguageSlot::new(LanguageId::JA, 1.0),
        ])
        .unwrap();

        assert_eq!(three.position(LanguageId::JA), Some(1));
        assert_eq!(other_three.position(LanguageId::JA), Some(2));
    }

    #[test]
    fn one_is_a_single_leaf_group() {
        let one = Assembly::single(LanguageId::EN);
        assert_eq!(one.len(), 1);
        assert_eq!(one.slots()[0].language, LanguageId::EN);
        assert_eq!(one.weight_of(LanguageId::EN), Some(1.0));
    }

    #[test]
    fn pair_and_triple_are_the_same_composition() {
        let pair = Assembly::group(
            1.0,
            [
                Assembly::single(LanguageId::ZH),
                Assembly::single(LanguageId::JA),
            ],
        )
        .unwrap();
        assert_eq!(pair.len(), 2);

        // 2+1: a saved pair plus one more language.
        let triple = Assembly::group(1.0, [pair.clone(), Assembly::single(LanguageId::EN)])
            .expect("pair plus one is valid");
        assert_eq!(triple.len(), 3);
        assert_eq!(
            triple.languages().collect::<Vec<_>>(),
            [LanguageId::ZH, LanguageId::JA, LanguageId::EN]
        );

        // 1+1+1 produces the same flattened selection.
        let flat = Assembly::try_new([
            LanguageSlot::new(LanguageId::ZH, 1.0),
            LanguageSlot::new(LanguageId::JA, 1.0),
            LanguageSlot::new(LanguageId::EN, 1.0),
        ])
        .unwrap();
        assert_eq!(triple.slots(), flat.slots());
    }

    #[test]
    fn group_weight_multiplies_through_the_tree() {
        let pair = Assembly::group(
            0.8,
            [
                Assembly::single(LanguageId::ZH),
                Assembly::single(LanguageId::JA),
            ],
        )
        .unwrap();

        // (2+1) with the pair raised to 2.0.
        let triple = Assembly::group(2.0, [pair, Assembly::single(LanguageId::EN)]).unwrap();
        assert_eq!(triple.weight_of(LanguageId::ZH), Some(1.6));
        assert_eq!(triple.weight_of(LanguageId::JA), Some(1.6));
        assert_eq!(triple.weight_of(LanguageId::EN), Some(2.0));
    }

    #[test]
    fn grouping_does_not_bypass_the_language_cap() {
        let pair = Assembly::group(
            1.0,
            [
                Assembly::single(LanguageId::ZH),
                Assembly::single(LanguageId::JA),
            ],
        )
        .unwrap();
        let other_pair = Assembly::group(
            1.0,
            [
                Assembly::single(LanguageId::EN),
                Assembly::single(LanguageId("ko")),
            ],
        )
        .unwrap();

        assert!(matches!(
            Assembly::group(1.0, [pair, other_pair]),
            Err(AssemblyError::TooMany { max: 3, actual: 4 })
        ));
    }

    #[test]
    fn duplicate_language_across_groups_is_rejected() {
        let pair = Assembly::group(
            1.0,
            [
                Assembly::single(LanguageId::ZH),
                Assembly::single(LanguageId::JA),
            ],
        )
        .unwrap();

        assert_eq!(
            Assembly::group(1.0, [pair, Assembly::single(LanguageId::ZH)]).unwrap_err(),
            AssemblyError::Duplicate(LanguageId::ZH)
        );
    }

    #[test]
    fn substituting_preserves_grouping_of_other_parts() {
        let pair = Assembly::group(
            0.5,
            [
                Assembly::single(LanguageId::ZH),
                Assembly::single(LanguageId::JA),
            ],
        )
        .unwrap();
        let triple = Assembly::group(2.0, [pair, Assembly::single(LanguageId::EN)]).unwrap();

        let swapped = triple
            .substituting(2, LanguageSlot::new(LanguageId("ko"), 1.0))
            .unwrap();

        assert_eq!(
            swapped.languages().collect::<Vec<_>>(),
            [LanguageId::ZH, LanguageId::JA, LanguageId("ko")]
        );
        // The untouched pair keeps its group weight.
        assert_eq!(swapped.weight_of(LanguageId::ZH), Some(1.0));
    }
}
