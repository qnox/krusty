//! Calls of a fake override a local class inherits, which no declaration of the library defines.
//!
//! kotlinc names a fake override of a local class in a call as a file-local signature whose
//! container is the fake override's property (or class) and whose id is the hash of the
//! override's own mangled signature (`FileLocalIdSignatureComputer.stableIndexForFakeOverride`).
//! A class contributes no text to a mangle, but the function a local class is declared in
//! contributes its whole mangled signature, so that text precedes the inherited declaration's own
//! mangle. The call is linked by finding, among the members the class inherits, the declaration
//! whose enclosed mangle has exactly that hash.

mod enclosing_function;

use super::*;
use crate::klib_libraries::KlibDeclarationBodies;
use crate::metadata::id_signature::{
    accessor_mangled, mangled_id, property_mangled, Accessor, ClassScope, DeclarationContainer,
    Placement, PropertyShape,
};
use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrClass, KlibIrMember, KlibIrType};
use crate::metadata::klib_ir::{KlibFileLocalOrigin, KlibIrSignature};
use crate::metadata::semantic::KotlinType;
use enclosing_function::{
    enclosing_function_mangle, local_function_mangle, member_mangled, model_argument,
    outer_parameter_id, setter_mangled, Bindings,
};

/// The outcome of resolving a fake override: the inherited member's signature, or `None` when the
/// call names no fake override.
pub(super) type Inherited = Result<Option<KlibIrSignature>, KlibBodyDeclineReason>;

/// The inherited member that the file-local `callee` of the active module is a fake override of, or
/// `None` when `callee` is no fake override of a local class.
pub(super) fn inherited_local_member(
    linker: &Linker<'_, '_>,
    callee: &KlibIrSignature,
) -> Inherited {
    resolve_inherited_local_member(linker.sources.bodies, &linker.active_module, callee)
}

/// The member the `callee` of the active module is a fake override of, as the call of that member
/// it links to, or `None` when `callee` is no fake override. A fake override of a member of a
/// class private to its file is named by the identity it would have in a public class, which no
/// function serializes; it links to the declaration it inherits when that one is private to the
/// library too, and to the provider member a public superclass declares when the walk from its
/// public-form id finds one.
pub(super) fn inherited_member(linker: &Linker<'_, '_>, callee: &KlibIrSignature) -> Inherited {
    let signature = match callee {
        &KlibIrSignature::FileLocal { file, slot } => {
            KlibDeclarationSignature::FileLocal { file, slot }
        }
        KlibIrSignature::Public(member) if !linker.links_privately(callee) => {
            KlibDeclarationSignature::Public(member.clone())
        }
        KlibIrSignature::Accessor(member) if !linker.links_privately(callee) => {
            KlibDeclarationSignature::Accessor(member.clone())
        }
        KlibIrSignature::Public(_)
        | KlibIrSignature::Accessor(_)
        | KlibIrSignature::TypeParameter { .. } => return Ok(None),
    };
    let is_file_local = matches!(signature, KlibDeclarationSignature::FileLocal { .. });
    let inherited = match linker
        .sources
        .bodies
        .linked_origin(&linker.active_module, &signature)
    {
        KlibCalleeOrigin::Exact(KlibDependencyCallable {
            declaration: KlibDeclarationSignature::Public(member),
            ..
        }) => KlibIrSignature::Public(member),
        KlibCalleeOrigin::Exact(KlibDependencyCallable {
            declaration: KlibDeclarationSignature::Accessor(member),
            ..
        }) => KlibIrSignature::Accessor(member),
        // A member a class private to its file inherits from a public superclass: the fake
        // override has no serialized declaration, and the walk from its public-form id finds the
        // provider member.
        KlibCalleeOrigin::Missing => {
            return linker
                .sources
                .bodies
                .module_inherited_public_member(&linker.active_module, callee)
                .map_err(|detail| KlibBodyDeclineReason::SignatureMismatch(detail.to_owned()))
        }
        KlibCalleeOrigin::Exact(_) | KlibCalleeOrigin::Ambiguous => return Ok(None),
    };
    Ok(
        (is_file_local || (&inherited != callee && linker.links_privately(&inherited)))
            .then_some(inherited),
    )
}

/// What the emitted body of `identity` reaches: its serialized edges, with a call of a fake
/// override of a local class resolved to the inherited getter lowering links. A fake override no
/// unit can resolve keeps its serialized edge, and lowering reports it. The libraries keep the
/// answer, so each body's tree is traversed once for all the compilations that share them.
pub(crate) fn emitted_body(
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
) -> Result<std::sync::Arc<crate::klib_libraries::EmittedBody>, &'static str> {
    bodies.lowered_body(identity, || derive_emitted_body(bodies, identity))
}

/// [`emitted_body`] from the body's tree, whatever the libraries already keep for it.
pub(crate) fn derive_emitted_body(
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
) -> Result<crate::klib_libraries::EmittedBody, &'static str> {
    bodies.emitted_body(identity, super::super::EMITTED_CALL_FORMS, &|callee| {
        resolve_inherited_local_member(bodies, &identity.module, callee)
            .ok()
            .flatten()
    })
}

/// [`inherited_local_member`] for a body of `module`, over the libraries alone. The dependency
/// closure walks the calls a body lowers, so it resolves a fake override as lowering does.
pub(crate) fn resolve_inherited_local_member(
    bodies: &KlibDeclarationBodies,
    module: &str,
    callee: &KlibIrSignature,
) -> Inherited {
    LocalHierarchy { bodies, module }.resolve_inherited_local_member(callee)
}

struct LocalHierarchy<'b> {
    bodies: &'b KlibDeclarationBodies,
    module: &'b str,
}

impl LocalHierarchy<'_> {
    /// Resolve the file-local `callee` of the active module as a member function, property getter,
    /// or property setter its local class inherits.
    fn resolve_inherited_local_member(
        &self,
        callee: &KlibIrSignature,
    ) -> Result<Option<KlibIrSignature>, KlibBodyDeclineReason> {
        let module = self.module;
        let bodies = self.bodies;
        // A declaration the module defines carries a counter id, whatever its container chain:
        // only a call no declaration of the module defines can be a fake override.
        if bodies.module_local_function(module, callee).is_some() {
            return Ok(None);
        }
        let Some(KlibFileLocalOrigin {
            container: parent,
            id: callee_id,
        }) = bodies.module_file_local_origin(module, callee)
        else {
            return Ok(None);
        };
        if let Some((arena, class)) = bodies.module_local_class(module, &parent) {
            return self
                .resolve_inherited_function(arena, class, &parent, callee_id)
                .map(Some);
        }
        let Some(KlibFileLocalOrigin {
            container: class_signature,
            id: property_id,
        }) = bodies.module_file_local_origin(module, &parent)
        else {
            return Ok(None);
        };
        let Some((arena, class)) = bodies.module_local_class(module, &class_signature) else {
            return Ok(None);
        };
        self.resolve_inherited_accessor(arena, class, &class_signature, property_id, callee_id)
            .map(Some)
    }

    fn resolve_inherited_function(
        &self,
        arena: &KlibIrArena,
        class: &KlibIrClass,
        class_signature: &KlibIrSignature,
        callee_id: i64,
    ) -> Result<KlibIrSignature, KlibBodyDeclineReason> {
        let enclosing = self.enclosing_function_mangle(class_signature)?;
        let mut matching: Vec<Candidate> = Vec::new();
        let mut saw_unmodeled = false;
        let outer = enclosing.outer_counts();
        self.walk_supertypes(
            arena,
            class,
            &enclosing,
            |owner_arena, owner_class, bound| {
                for member in &owner_class.members {
                    let KlibIrMember::Function(declared) = member else {
                        continue;
                    };
                    let function = owner_arena.function(*declared);
                    if function.constructor
                        || crate::metadata::semantic::declaration_visibility(function.base.flags)
                            == crate::types::Visibility::Private
                    {
                        continue;
                    }
                    let Ok(mangled) = member_mangled(owner_arena, function, bound, &outer) else {
                        saw_unmodeled = true;
                        continue;
                    };
                    if mangled_id(&format!("{}{mangled}", enclosing.text)) == callee_id as u64 {
                        matching.push(Candidate {
                            signature: function.base.symbol.signature.clone(),
                            overridden: function
                                .overridden
                                .iter()
                                .map(|symbol| symbol.signature.clone())
                                .collect(),
                        });
                    }
                }
                Ok(())
            },
        )?;
        if matching.is_empty() && saw_unmodeled {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a fake override of a member function with an unmodeled signature",
            ));
        }
        most_specific_candidate(&matching)
    }

    fn resolve_inherited_accessor(
        &self,
        arena: &KlibIrArena,
        class: &KlibIrClass,
        class_signature: &KlibIrSignature,
        property_id: i64,
        callee_id: i64,
    ) -> Result<KlibIrSignature, KlibBodyDeclineReason> {
        let enclosing = self.enclosing_function_mangle(class_signature)?;
        let mut matching: Vec<Candidate> = Vec::new();
        let mut saw_unmodeled = false;
        self.walk_supertypes(arena, class, &enclosing, |owner_arena, owner_class, _| {
            for member in &owner_class.members {
                let KlibIrMember::Property(declared) = member else {
                    continue;
                };
                if crate::metadata::semantic::declaration_visibility(declared.base.flags)
                    == crate::types::Visibility::Private
                {
                    continue;
                }
                let getter = declared.getter.map(|id| owner_arena.function(id));
                let setter = declared.setter.map(|id| owner_arena.function(id));
                if getter.is_some_and(accessor_has_receiver_or_generics)
                    || setter.is_some_and(accessor_has_receiver_or_generics)
                {
                    saw_unmodeled = true;
                    continue;
                }
                let (expected_property_id, expected_getter_id) =
                    enclosed_ids(&enclosing.text, &declared.name);
                if expected_property_id != property_id as u64 {
                    continue;
                }
                if let Some(getter) = getter {
                    if crate::metadata::semantic::declaration_visibility(getter.base.flags)
                        != crate::types::Visibility::Private
                        && expected_getter_id == callee_id as u64
                    {
                        matching.push(Candidate {
                            signature: getter.base.symbol.signature.clone(),
                            overridden: getter
                                .overridden
                                .iter()
                                .map(|symbol| symbol.signature.clone())
                                .collect(),
                        });
                    }
                }
                if let Some(setter) = setter {
                    if crate::metadata::semantic::declaration_visibility(setter.base.flags)
                        != crate::types::Visibility::Private
                    {
                        match setter_mangled(owner_arena, &declared.name, setter) {
                            Ok(mangled)
                                if mangled_id(&format!("{}{mangled}", enclosing.text))
                                    == callee_id as u64 =>
                            {
                                matching.push(Candidate {
                                    signature: setter.base.symbol.signature.clone(),
                                    overridden: setter
                                        .overridden
                                        .iter()
                                        .map(|symbol| symbol.signature.clone())
                                        .collect(),
                                });
                            }
                            Ok(_) => {}
                            Err(_) => saw_unmodeled = true,
                        }
                    }
                }
            }
            Ok(())
        })?;
        if matching.is_empty() && saw_unmodeled {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a fake override of a property with a receiver, type parameters, or unmodeled setter type",
            ));
        }
        most_specific_candidate(&matching)
    }

    fn walk_supertypes(
        &self,
        arena: &KlibIrArena,
        class: &KlibIrClass,
        enclosing: &Enclosing,
        mut visit: impl FnMut(
            &KlibIrArena,
            &KlibIrClass,
            &Bindings,
        ) -> Result<(), KlibBodyDeclineReason>,
    ) -> Result<(), KlibBodyDeclineReason> {
        let mut pending = supertype_bindings(arena, class, &enclosing.bindings(), self);
        let mut seen = crate::fx_hash::HashSet::default();
        while let Some((owner, bound)) = pending.pop() {
            if !seen.insert(owner.clone()) {
                continue;
            }
            // A supertype this module does not serialize declares no member to inherit here.
            let Some((owner_arena, owner_class)) = self.class_of(&owner) else {
                continue;
            };
            visit(owner_arena, owner_class, &bound)?;
            pending.extend(supertype_bindings(owner_arena, owner_class, &bound, self));
        }
        Ok(())
    }

    /// The mangled signature of the declaration the local class `class` is declared in, found by
    /// following the classes that enclose it outward.
    fn enclosing_function_mangle(
        &self,
        class: &KlibIrSignature,
    ) -> Result<Enclosing, KlibBodyDeclineReason> {
        let module = self.module;
        let bodies = self.bodies;
        // The type-parameter containers kotlinc meets before the function: the property or getter
        // itself, then each local class outward.
        let mut containers = 1;
        let mut class = class.clone();
        loop {
            let Some((_, declared)) = self.class_of(&class) else {
                return Err(KlibBodyDeclineReason::UnsupportedOperation(
                    "a local class the module does not serialize",
                ));
            };
            if !declared.type_parameters.is_empty() {
                return Err(KlibBodyDeclineReason::UnsupportedOperation(
                    "a local class with type parameters",
                ));
            }
            containers += 1;
            let Some(origin) = bodies.module_file_local_origin(module, &class) else {
                return Err(KlibBodyDeclineReason::UnsupportedOperation(
                    "a local class whose enclosing declaration the signature table does not record",
                ));
            };
            let container = origin.container;
            if let Some((arena, function)) = bodies.module_public_function(module, &container) {
                return enclosing_function_mangle(
                    arena,
                    function,
                    &container,
                    containers,
                    &|sig| self.class_of(sig),
                )
                .map(|text| Enclosing {
                    text,
                    outer: Vec::new(),
                });
            }
            if let Some((arena, function)) = bodies.module_local_function(module, &container) {
                return self.local_member_enclosing(arena, function, containers);
            }
            if bodies.module_local_class(module, &container).is_none() {
                return Err(KlibBodyDeclineReason::UnsupportedOperation(
                    "a local class declared in a declaration that is no top-level function, local function or local class",
                ));
            }
            class = container;
        }
    }

    /// The enclosing text of a local class declared in `function`, a member of another local
    /// class: kotlinc writes just the function's own mangle, and names the type parameters of the
    /// class around it as containers met after the function.
    fn local_member_enclosing(
        &self,
        arena: &KlibIrArena,
        function: &crate::metadata::klib_ir::tree::KlibIrFunction,
        containers: usize,
    ) -> Result<Enclosing, KlibBodyDeclineReason> {
        let Some(receiver) = &function.dispatch_receiver else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a local class declared in a local function that is no member",
            ));
        };
        let KlibIrType::Simple { classifier, .. } = arena.ty(receiver.ty) else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a local member function whose dispatch receiver is no class",
            ));
        };
        let Some((_, owner)) = self.class_of(&classifier.signature) else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a local member function of a class the module does not serialize",
            ));
        };
        let text = local_function_mangle(arena, function, containers)?;
        // Each class passed so far declares no type parameter; then the function's own, then the
        // class that declares it.
        let mut outer = vec![Vec::new(); containers - 1];
        outer.push(
            function
                .type_parameters
                .iter()
                .map(|parameter| parameter.base.symbol.signature.clone())
                .collect(),
        );
        outer.push(
            owner
                .type_parameters
                .iter()
                .map(|parameter| parameter.base.symbol.signature.clone())
                .collect(),
        );
        Ok(Enclosing { text, outer })
    }

    /// The class the serialized `signature` names, among the classes of the active module.
    fn class_of(&self, signature: &KlibIrSignature) -> Option<(&KlibIrArena, &KlibIrClass)> {
        self.bodies.module_declared_class(self.module, signature)
    }
}

fn accessor_has_receiver_or_generics(
    function: &crate::metadata::klib_ir::tree::KlibIrFunction,
) -> bool {
    function.extension_receiver.is_some()
        || !function.context_parameters.is_empty()
        || !function.type_parameters.is_empty()
}

/// An inherited member whose enclosed mangle has the id of the call, with the declarations it
/// overrides.
struct Candidate {
    signature: KlibIrSignature,
    overridden: Vec<KlibIrSignature>,
}

/// The declaration at the bottom of the override group the candidates form: the one no other
/// candidate overrides, directly or through other candidates. Candidates that do not form one
/// group are ambiguous.
fn most_specific_candidate(
    candidates: &[Candidate],
) -> Result<KlibIrSignature, KlibBodyDeclineReason> {
    let overrides = |upper: &Candidate, lower: &Candidate| {
        let mut pending: Vec<&KlibIrSignature> = lower.overridden.iter().collect();
        let mut seen = crate::fx_hash::HashSet::default();
        while let Some(next) = pending.pop() {
            if !seen.insert(next) {
                continue;
            }
            if *next == upper.signature {
                return true;
            }
            if let Some(through) = candidates
                .iter()
                .find(|candidate| candidate.signature == *next)
            {
                pending.extend(through.overridden.iter());
            }
        }
        false
    };
    let mut bottoms = candidates.iter().filter(|candidate| {
        !candidates
            .iter()
            .any(|other| other.signature != candidate.signature && overrides(candidate, other))
    });
    match (bottoms.next(), bottoms.next()) {
        (Some(only), None) => Ok(only.signature.clone()),
        (None, _) => Err(KlibBodyDeclineReason::UnsupportedOperation(
            "a fake override that no inherited declaration matches",
        )),
        (Some(_), Some(_)) => Err(KlibBodyDeclineReason::SignatureMismatch(
            "a fake override names two inherited declarations".to_owned(),
        )),
    }
}

/// The serialized signatures of the direct supertypes of a class.
/// The mangled text of the declaration a local class is declared in, and the type parameters of
/// the declarations around that text's declaration, innermost first: entry `c - 1` lists those of
/// the type-parameter container `c` of the mangler.
struct Enclosing {
    text: String,
    outer: Vec<Vec<KlibIrSignature>>,
}

impl Enclosing {
    fn outer_counts(&self) -> Vec<usize> {
        self.outer.iter().map(Vec::len).collect()
    }

    /// The types the type parameters of the declarations around the local class stand for.
    fn bindings(&self) -> Bindings {
        let mut bound = Bindings::default();
        for (position, parameters) in self.outer.iter().enumerate() {
            for (index, signature) in parameters.iter().enumerate() {
                bound.insert(
                    signature.clone(),
                    enclosing_function::MangledType::outer_parameter(outer_parameter_id(
                        position + 1,
                        index,
                    )),
                );
            }
        }
        bound
    }
}

/// The direct supertypes of `class` with the types their type parameters stand for there, `bound`
/// naming what the type parameters `class` sees stand for.
fn supertype_bindings(
    arena: &KlibIrArena,
    class: &KlibIrClass,
    bound: &Bindings,
    hierarchy: &LocalHierarchy<'_>,
) -> Vec<(KlibIrSignature, Bindings)> {
    class
        .supertypes
        .iter()
        .rev()
        .filter_map(|&supertype| {
            let KlibIrType::Simple {
                classifier,
                arguments,
                ..
            } = arena.ty(supertype)
            else {
                return None;
            };
            let mut stands_for = Bindings::default();
            if let Some((_, owner)) = hierarchy.class_of(&classifier.signature) {
                for (parameter, argument) in owner.type_parameters.iter().zip(arguments) {
                    // An argument that cannot be modeled leaves its parameter unbound, so a member
                    // naming it is reported as unmodeled.
                    if let Ok(modeled) = model_argument(arena, argument, bound) {
                        stands_for.insert(parameter.base.symbol.signature.clone(), modeled);
                    }
                }
            }
            Some((classifier.signature.clone(), stands_for))
        })
        .collect()
}

/// The ids of the non-extension, non-generic property `name` and of its getter as a fake override
/// of a class enclosed by a function mangled `enclosing`.
fn enclosed_ids(enclosing: &str, name: &str) -> (u64, u64) {
    let shape = PropertyShape::<KotlinType> {
        name,
        contexts: Vec::new(),
        receiver: None,
        type_parameters: Vec::new(),
        expect: false,
        placement: Placement::Ordinary,
    };
    let container = || DeclarationContainer::<KotlinType> {
        package: &[],
        classes: &[] as &[ClassScope<'_, KotlinType>],
        native_interop_library: false,
    };
    let property = property_mangled(container(), &shape)
        .expect("a property without a receiver or type parameters has a mangled signature");
    let (_, getter) = accessor_mangled(container(), &shape, Accessor::Getter)
        .expect("a getter without a receiver or type parameters has a mangled signature");
    (
        mangled_id(&format!("{enclosing}{property}")),
        mangled_id(&format!("{enclosing}{getter}")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn getter(slot: u32) -> KlibIrSignature {
        KlibIrSignature::FileLocal { file: 0, slot }
    }

    fn candidate(slot: u32, overridden: &[u32]) -> Candidate {
        Candidate {
            signature: getter(slot),
            overridden: overridden.iter().map(|&slot| getter(slot)).collect(),
        }
    }

    #[test]
    fn an_override_chain_resolves_to_its_most_specific_candidate() {
        // `Derived.text` overrides `Middle.text`, which overrides `Base.text`; the scan meets them
        // in any order.
        let derived = candidate(3, &[2]);
        let middle = candidate(2, &[1]);
        let base = candidate(1, &[]);
        for group in [
            [&base, &middle, &derived],
            [&derived, &base, &middle],
            [&middle, &derived, &base],
        ] {
            let group: Vec<Candidate> = group
                .iter()
                .map(|member| candidate(slot_of(member), &slots(&member.overridden)))
                .collect();
            assert_eq!(most_specific_candidate(&group).unwrap(), getter(3));
        }
    }

    #[test]
    fn unrelated_candidates_are_ambiguous() {
        let group = [candidate(1, &[]), candidate(2, &[])];
        assert_eq!(
            most_specific_candidate(&group),
            Err(KlibBodyDeclineReason::SignatureMismatch(
                "a fake override names two inherited declarations".to_owned()
            ))
        );
    }

    #[test]
    fn no_candidate_is_no_match() {
        assert!(matches!(
            most_specific_candidate(&[]),
            Err(KlibBodyDeclineReason::UnsupportedOperation(_))
        ));
    }

    #[test]
    fn enclosing_member_property_getter_mangle_matches_serialized_accessor() {
        use crate::metadata::id_signature::{
            accessor_signature, class_signature, Accessor, PropertyShape,
        };
        use crate::metadata::klib_ir::tree::{
            KlibIrClass, KlibIrDeclarationBase, KlibIrFunction, KlibIrNullability, KlibIrParameter,
            KlibIrTypeParameter,
        };
        use crate::metadata::klib_ir::{KlibIrSymbol, KlibIrSymbolKind};

        let holder_scope = ClassScope {
            name: "Holder",
            type_parameters: Vec::new(),
            expect: false,
        };
        let classes = [holder_scope];
        let container = DeclarationContainer::<KotlinType> {
            package: &[String::from("lib")],
            classes: &classes,
            native_interop_library: false,
        };
        let accessor = accessor_signature(
            container,
            &PropertyShape {
                name: "instance",
                contexts: Vec::new(),
                receiver: None,
                type_parameters: Vec::new(),
                expect: false,
                placement: Placement::Ordinary,
            },
            Accessor::Getter,
        )
        .expect("accessor signature");

        let holder_sig = KlibIrSignature::Public(class_signature(
            DeclarationContainer::<KotlinType> {
                package: &[String::from("lib")],
                classes: &[],
                native_interop_library: false,
            },
            &ClassScope {
                name: "Holder",
                type_parameters: Vec::new(),
                expect: false,
            },
        ));
        let mut arena = KlibIrArena::default();
        let holder_ty = arena.push_type(KlibIrType::Simple {
            classifier: KlibIrSymbol {
                kind: KlibIrSymbolKind::Class,
                signature: holder_sig.clone(),
            },
            nullability: KlibIrNullability::NotSpecified,
            arguments: Vec::new(),
            annotations: Vec::new(),
            abbreviation: None,
        });
        let holder = KlibIrClass {
            base: KlibIrDeclarationBase {
                symbol: KlibIrSymbol {
                    kind: KlibIrSymbolKind::Class,
                    signature: holder_sig.clone(),
                },
                origin: String::new(),
                flags: 0,
                annotations: Vec::new(),
            },
            name: String::from("Holder"),
            this_receiver: None,
            type_parameters: Vec::new(),
            supertypes: Vec::new(),
            members: Vec::new(),
            value_class_representation: None,
            sealed_subclasses: Vec::new(),
        };
        let generic_holder = KlibIrClass {
            type_parameters: vec![KlibIrTypeParameter {
                base: holder.base.clone(),
                name: String::from("T"),
                supertypes: Vec::new(),
            }],
            ..holder.clone()
        };
        let getter = KlibIrFunction {
            base: KlibIrDeclarationBase {
                symbol: KlibIrSymbol {
                    kind: KlibIrSymbolKind::Function,
                    signature: KlibIrSignature::Accessor(accessor.clone()),
                },
                origin: String::new(),
                flags: 0,
                annotations: Vec::new(),
            },
            name: String::from("<get-instance>"),
            constructor: false,
            dispatch_receiver: Some(KlibIrParameter {
                base: holder.base.clone(),
                name: String::from("<this>"),
                ty: holder_ty,
                vararg_element_type: None,
                default_value: None,
            }),
            extension_receiver: None,
            context_parameters: Vec::new(),
            regular_parameters: Vec::new(),
            type_parameters: Vec::new(),
            return_type: holder_ty,
            body: None,
            overridden: Vec::new(),
            companion_extension_class: None,
            prepared_inline_file: None,
        };
        let accessor_sig = KlibIrSignature::Accessor(accessor.clone());
        let lookup = |sig: &KlibIrSignature| (*sig == holder_sig).then_some((&arena, &holder));

        let mangle = enclosing_function_mangle(&arena, &getter, &accessor_sig, 2, &lookup)
            .expect("member getter enclosing mangle");
        assert_eq!(mangle, "<get-instance>(){}");

        let wrong_name =
            KlibIrSignature::Accessor(crate::metadata::id_signature::KlibAccessorIdSignature::new(
                accessor.property().clone(),
                String::from("<set-instance>"),
                accessor.member_id(),
                accessor.mask(),
            ));
        assert!(matches!(
            enclosing_function_mangle(&arena, &getter, &wrong_name, 2, &lookup),
            Err(KlibBodyDeclineReason::SignatureMismatch(_))
        ));

        let wrong_id =
            KlibIrSignature::Accessor(crate::metadata::id_signature::KlibAccessorIdSignature::new(
                accessor.property().clone(),
                String::from("<get-instance>"),
                accessor.member_id() ^ 1,
                accessor.mask(),
            ));
        assert!(matches!(
            enclosing_function_mangle(&arena, &getter, &wrong_id, 2, &lookup),
            Err(KlibBodyDeclineReason::SignatureMismatch(_))
        ));

        let generic_lookup =
            |sig: &KlibIrSignature| (*sig == holder_sig).then_some((&arena, &generic_holder));
        assert!(matches!(
            enclosing_function_mangle(&arena, &getter, &accessor_sig, 2, &generic_lookup),
            Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a local class declared in a member of a generic class"
            ))
        ));
    }

    fn slot_of(candidate: &Candidate) -> u32 {
        match candidate.signature {
            KlibIrSignature::FileLocal { slot, .. } => slot,
            _ => unreachable!("the fixture uses file-local getters"),
        }
    }

    fn slots(signatures: &[KlibIrSignature]) -> Vec<u32> {
        signatures
            .iter()
            .map(|signature| match signature {
                KlibIrSignature::FileLocal { slot, .. } => *slot,
                _ => unreachable!("the fixture uses file-local getters"),
            })
            .collect()
    }
}
