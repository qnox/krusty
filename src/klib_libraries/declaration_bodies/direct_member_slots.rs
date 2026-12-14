//! Raw direct-member occurrences in the immutable class headers of one producer.

use std::sync::Mutex;

use crate::fx_hash::HashMap;
use crate::libraries::{KlibAccessorRole, KlibDeclarationSignature};
use crate::metadata::id_signature::{KlibAccessorIdSignature, KlibPublicIdSignature};
use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrClass, KlibIrFunctionId, KlibIrMember};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbolKind};

#[derive(Default)]
pub(super) struct DirectMemberSlots {
    classes: Mutex<HashMap<KlibPublicIdSignature, ClassSlots>>,
}

#[derive(Default)]
struct ClassSlots {
    functions: HashMap<KlibPublicIdSignature, Occurrence>,
    accessors: HashMap<KlibAccessorIdSignature, AccessorSlots>,
}

#[derive(Default)]
struct AccessorSlots {
    getter: Occurrence,
    setter: Occurrence,
}

#[derive(Clone, Copy, Default)]
enum Occurrence {
    #[default]
    Missing,
    One(KlibIrFunctionId),
    Several,
}

impl Occurrence {
    fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Missing, present) | (present, Self::Missing) => present,
            _ => Self::Several,
        }
    }

    fn unique(self) -> Option<KlibIrFunctionId> {
        match self {
            Self::One(function) => Some(function),
            Self::Missing | Self::Several => None,
        }
    }
}

impl DirectMemberSlots {
    /// The caller has already checked that the producer has exactly one class with this signature.
    pub(super) fn unique(
        &self,
        signature: &KlibPublicIdSignature,
        arena: &KlibIrArena,
        class: &KlibIrClass,
        declaration: &KlibDeclarationSignature,
        role: Option<KlibAccessorRole>,
    ) -> Option<KlibIrFunctionId> {
        let mut classes = self.classes.lock().expect("direct member slots poisoned");
        if !classes.contains_key(signature) {
            classes.insert(signature.clone(), ClassSlots::read(arena, class));
        }
        let slots = &classes[signature];
        match declaration {
            KlibDeclarationSignature::Public(signature) => slots.functions.get(signature)?.unique(),
            KlibDeclarationSignature::Accessor(signature) => {
                let accessor = slots.accessors.get(signature)?;
                match role {
                    Some(KlibAccessorRole::Getter) => accessor.getter,
                    Some(KlibAccessorRole::Setter) => accessor.setter,
                    None => accessor.getter.join(accessor.setter),
                }
                .unique()
            }
            KlibDeclarationSignature::FileLocal { .. } => None,
        }
    }
}

impl ClassSlots {
    fn read(arena: &KlibIrArena, class: &KlibIrClass) -> Self {
        let mut slots = Self::default();
        for member in &class.members {
            match member {
                KlibIrMember::Function(function) => {
                    let KlibIrSignature::Public(signature) =
                        &arena.function(*function).base.symbol.signature
                    else {
                        continue;
                    };
                    let slot = slots.functions.entry(signature.clone()).or_default();
                    *slot = slot.join(Occurrence::One(*function));
                }
                KlibIrMember::Property(property)
                    if property.base.symbol.kind == KlibIrSymbolKind::Property =>
                {
                    let KlibIrSignature::Public(group) = &property.base.symbol.signature else {
                        continue;
                    };
                    for (function, role, parameters) in [
                        (property.getter, KlibAccessorRole::Getter, 0),
                        (property.setter, KlibAccessorRole::Setter, 1),
                    ] {
                        let Some(function) = function else {
                            continue;
                        };
                        let accessor = arena.function(function);
                        let KlibIrSignature::Accessor(signature) = &accessor.base.symbol.signature
                        else {
                            continue;
                        };
                        if signature.property() != group
                            || accessor.regular_parameters.len() != parameters
                        {
                            continue;
                        }
                        let slots = slots.accessors.entry(signature.clone()).or_default();
                        let slot = match role {
                            KlibAccessorRole::Getter => &mut slots.getter,
                            KlibAccessorRole::Setter => &mut slots.setter,
                        };
                        *slot = slot.join(Occurrence::One(function));
                    }
                }
                _ => {}
            }
        }
        slots
    }
}
