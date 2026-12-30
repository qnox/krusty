//! Whether a getter a body reads answers the same value each time, so kotlinc smart casts its
//! read after a `null` test as it does a local `val`.

use super::{public_supertypes, KlibDeclarationBodies, DEFAULT_PROPERTY_ACCESSOR};
use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrClass, KlibIrMember, KlibIrProperty};
use crate::metadata::klib_ir::KlibIrSignature;
use crate::metadata::semantic::{declaration_modality, KotlinModality};

impl KlibDeclarationBodies {
    /// Whether `signature` is the getter of an immutable property with the default accessor, in
    /// `module` itself: one its class declares final, or one a final class of the module reads
    /// from the class it inherits it from, since no subclass can override it there. A property
    /// another module declares, a `var`, a custom or delegated getter, and an overridable
    /// property of an open class do not qualify.
    pub(crate) fn module_stable_property_getter(
        &self,
        module: &str,
        signature: &KlibIrSignature,
    ) -> bool {
        if let Some((arena, class)) = self.module_class_declaring(module, signature) {
            return class.members.iter().any(|member| {
                let KlibIrMember::Property(property) = member else {
                    return false;
                };
                declares_default_getter(arena, property, signature)
                    && property.getter.is_some_and(|getter| {
                        declaration_modality(arena.function(getter).base.flags)
                            == KotlinModality::Final
                    })
            });
        }
        self.inherited_stable_getter(module, signature)
    }

    /// The default getter `signature` names on a final class of `module` that declares none of
    /// its own: the nearest superclass in `module` that declares the property decides it.
    fn inherited_stable_getter(&self, module: &str, signature: &KlibIrSignature) -> bool {
        let KlibIrSignature::Accessor(accessor) = signature else {
            return false;
        };
        let Some(owner) = accessor.property().owner_class() else {
            return false;
        };
        let Ok(Some((_, class))) = self.class_header(module, &owner) else {
            return false;
        };
        if declaration_modality(class.base.flags) != KotlinModality::Final {
            return false;
        }
        let mut visited = vec![owner.clone()];
        let mut pending = vec![owner];
        while let Some(current) = pending.pop() {
            let Ok(Some((arena, class))) = self.class_header(module, &current) else {
                continue;
            };
            let declared = accessor
                .as_member_of(&current)
                .map(KlibIrSignature::Accessor);
            if let Some(declared) = declared {
                if let Some(property) = declared_property(arena, class, &declared) {
                    return declares_default_getter(arena, property, &declared);
                }
            }
            for supertype in public_supertypes(arena, class) {
                if !visited.contains(supertype) {
                    visited.push(supertype.clone());
                    pending.push(supertype.clone());
                }
            }
        }
        false
    }
}

fn declared_property<'a>(
    arena: &KlibIrArena,
    class: &'a KlibIrClass,
    getter: &KlibIrSignature,
) -> Option<&'a KlibIrProperty> {
    class.members.iter().find_map(|member| match member {
        KlibIrMember::Property(property)
            if property
                .getter
                .is_some_and(|id| arena.function(id).base.symbol.signature == *getter) =>
        {
            Some(property)
        }
        _ => None,
    })
}

/// Whether `property` is an immutable property whose getter `signature` is the compiler's own.
fn declares_default_getter(
    arena: &KlibIrArena,
    property: &KlibIrProperty,
    signature: &KlibIrSignature,
) -> bool {
    let Some(getter) = property.getter.map(|getter| arena.function(getter)) else {
        return false;
    };
    getter.base.symbol.signature == *signature
        && getter.base.origin == DEFAULT_PROPERTY_ACCESSOR
        && getter.dispatch_receiver.is_some()
        && property.setter.is_none()
        && property.backing_field.is_some()
}
