//! Exact serialized member references normalized before dependency template lowering.

use super::declaration_bodies::ir_signature;
use super::{KlibCalleeOrigin, KlibLibraries};
use crate::fx_hash::{HashMap, HashSet};
use crate::libraries::{KlibDeclarationSignature, KlibDependencyCallable};
use crate::metadata::id_signature::{package_function_signature, MetadataClass, MetadataContainer};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbolKind};
use crate::symbol_source::SymbolSource;
use crate::types::Ty;
use std::sync::Mutex;

/// The dispatch classifier named by a reference and its applied declaring superclass/interface.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KlibReferenceDispatch {
    pub receiver: Ty,
    pub declaring_receiver: Ty,
}

/// One reference's canonical declaration, without inventing a declaration on its dispatch class.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KlibReferenceBinding {
    pub declaration: KlibDependencyCallable,
    pub dispatch: Option<KlibReferenceDispatch>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum KlibReferenceOrigin {
    Exact(KlibReferenceBinding),
    Missing,
    Ambiguous,
}

/// Identity bindings shared by compilations over the same archive generation.
///
/// A reference is bound the first time it is asked for, against the libraries as they opened, and
/// the binding is kept for every compilation sharing the generation. Opening binds nothing: it
/// records which references the prepared-inline copies name, because only those and the ones a
/// call expands from an ordinary body are bound at all. An ordinary body's reference is named by
/// a tree that is decoded by the time the body is lowered, so asking binds without decoding one.
#[derive(Default)]
pub struct KlibReferenceBindings {
    inline: HashSet<(String, KlibDeclarationSignature)>,
    expanded: Option<ExpandedBindings>,
}

/// The bindings made so far, against the libraries as they opened.
struct ExpandedBindings {
    libraries: std::sync::Arc<KlibLibraries>,
    bound: Mutex<HashMap<(String, KlibDeclarationSignature), KlibReferenceOrigin>>,
}

impl KlibReferenceBindings {
    /// Record the references of the prepared-inline copies of `libraries`. `opened` is
    /// `libraries` as it opened, which is the state every binding is made against.
    pub(super) fn freeze(libraries: &KlibLibraries, opened: std::sync::Arc<KlibLibraries>) -> Self {
        Self {
            inline: libraries
                .inline_bodies
                .callable_references()
                .into_iter()
                .collect(),
            expanded: Some(ExpandedBindings {
                libraries: opened,
                bound: Mutex::default(),
            }),
        }
    }

    /// The binding of `reference`, made on first use. The same reference is always answered with
    /// the same binding, and a reference no body names is missing.
    pub fn get(&self, module: &str, reference: &KlibDeclarationSignature) -> KlibReferenceOrigin {
        let key = (module.to_owned(), reference.clone());
        let Some(expanded) = &self.expanded else {
            return KlibReferenceOrigin::Missing;
        };
        let mut bound = expanded
            .bound
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(origin) = bound.get(&key) {
            return origin.clone();
        }
        if !self.inline.contains(&key)
            && !expanded
                .libraries
                .bodies
                .expansion_names(module, &ir_signature(reference))
        {
            return KlibReferenceOrigin::Missing;
        }
        let origin = normalize_reference(&expanded.libraries, module, reference);
        bound.insert(key, origin.clone());
        origin
    }

    /// How many references have been bound.
    #[cfg(test)]
    pub(crate) fn bound_count(&self) -> usize {
        self.expanded.as_ref().map_or(0, |expanded| {
            expanded
                .bound
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len()
        })
    }
}

pub(super) fn normalize_reference(
    libraries: &KlibLibraries,
    module: &str,
    reference: &KlibDeclarationSignature,
) -> KlibReferenceOrigin {
    // A real declaration remains itself. Only an explicitly serialized fake override uses its
    // overridden-symbol edges; missing synthesized declarations use the shared core hierarchy.
    let edges = match libraries.bodies.callee_origin(module, reference) {
        KlibCalleeOrigin::Exact(identity) => {
            let Some((_, function)) = libraries.bodies.function(&identity) else {
                return KlibReferenceOrigin::Missing;
            };
            if function.base.origin != "FAKE_OVERRIDE" {
                return KlibReferenceOrigin::Exact(KlibReferenceBinding {
                    declaration: identity,
                    dispatch: None,
                });
            }
            if function
                .overridden
                .iter()
                .any(|symbol| symbol.kind != KlibIrSymbolKind::Function)
            {
                return KlibReferenceOrigin::Missing;
            }
            Some(
                function
                    .overridden
                    .iter()
                    .map(|symbol| symbol.signature.clone())
                    .collect::<HashSet<_>>(),
            )
        }
        KlibCalleeOrigin::Ambiguous => return KlibReferenceOrigin::Ambiguous,
        KlibCalleeOrigin::Missing => {
            // No library serializes the member, so it is a fake override of the declaration it
            // inherits. Where the shared hierarchy names the applied rung that declares it, the
            // binding carries that dispatch; otherwise it binds the inherited declaration alone.
            return match hierarchy_binding(libraries, module, reference, None) {
                KlibReferenceOrigin::Missing => {
                    match libraries.bodies.linked_origin(module, reference) {
                        KlibCalleeOrigin::Exact(declaration) => {
                            KlibReferenceOrigin::Exact(KlibReferenceBinding {
                                declaration,
                                dispatch: None,
                            })
                        }
                        KlibCalleeOrigin::Ambiguous => KlibReferenceOrigin::Ambiguous,
                        KlibCalleeOrigin::Missing => KlibReferenceOrigin::Missing,
                    }
                }
                bound => bound,
            };
        }
    };
    hierarchy_binding(libraries, module, reference, edges)
}

/// The member of `reference`'s classifier hierarchy it names, with the applied superclass or
/// interface that declares it. `edges`, when present, are the overridden declarations a
/// serialized fake override names, and restrict the candidates to them.
fn hierarchy_binding(
    libraries: &KlibLibraries,
    module: &str,
    reference: &KlibDeclarationSignature,
    edges: Option<HashSet<KlibIrSignature>>,
) -> KlibReferenceOrigin {
    let KlibDeclarationSignature::Public(signature) = reference else {
        return KlibReferenceOrigin::Missing;
    };
    let [owner_segment, name] = signature.declaration().segments() else {
        // Nested or parameterized reference containers need their own checked scope projection.
        return KlibReferenceOrigin::Missing;
    };
    let reachable = libraries.bodies.body_provider_modules(module);
    let Some((owner, classifier)) =
        libraries
            .inventory
            .all_classifiers()
            .find(|(_, classifier)| {
                classifier.signature.package() == signature.package()
                    && classifier.signature.declaration().segments()
                        == &signature.declaration().segments()[..1]
                    && classifier
                        .module
                        .as_ref()
                        .is_some_and(|module| reachable.contains(module))
            })
    else {
        return KlibReferenceOrigin::Missing;
    };
    if !classifier.shape.type_params().is_empty() {
        return KlibReferenceOrigin::Missing;
    }
    let receiver = Ty::obj_name(owner);
    let candidates =
        crate::symbol_resolver::member_declarations_in_hierarchy(libraries, receiver, name);
    let mut bound = None;
    for candidate in candidates.functions() {
        let Some(realization) = candidate
            .callable
            .external_identity
            .and_then(|id| libraries.external_callable(id))
        else {
            continue;
        };
        let Some(identity) = realization.dependency_callable.as_ref() else {
            continue;
        };
        if edges.as_ref().is_some_and(|edges| {
            let KlibDeclarationSignature::Public(declaration) = &identity.declaration else {
                return true;
            };
            !edges.contains(&KlibIrSignature::Public(declaration.clone()))
        }) {
            continue;
        }
        let Some((
            crate::libraries::CallablePlacement::Member {
                owner: declaring_owner,
                ..
            },
            signed,
        )) = libraries.inventory.dependency_function(identity)
        else {
            continue;
        };
        if owner == declaring_owner {
            continue;
        }
        let declaration = &signed.declaration;
        let result = realization
            .callable
            .generic_sig
            .as_ref()
            .map_or(realization.callable.ret, |generic| generic.ret);
        if !declaration.params.is_empty()
            || declaration.receiver.is_some()
            || declaration.context_count != 0
            || !declaration.formals.is_empty()
            || declaration.is_static
            || declaration.is_suspend
            || result.mentions_ty_param()
        {
            continue;
        }
        let classes = [MetadataClass {
            name: owner_segment,
            type_params: &[],
            expect: classifier.expect,
        }];
        let Ok(projected) = package_function_signature(
            MetadataContainer {
                package: classifier.signature.package().segments(),
                classes: &classes,
                native_interop_library: classifier.native_interop_library,
            },
            declaration,
        ) else {
            continue;
        };
        if projected != *signature {
            continue;
        }
        match libraries
            .bodies
            .callee_origin(module, &identity.declaration)
        {
            KlibCalleeOrigin::Ambiguous => return KlibReferenceOrigin::Ambiguous,
            KlibCalleeOrigin::Exact(canonical) if canonical == *identity => {}
            KlibCalleeOrigin::Missing | KlibCalleeOrigin::Exact(_) => continue,
        }
        // Core member specialization already carries this exact applied hierarchy rung. Do not
        // walk the hierarchy again and risk choosing another application of the same parent.
        let Some(declaring_receiver) = candidate
            .receiver
            .filter(|applied| applied.kotlin_class_internal() == Some(declaring_owner))
        else {
            continue;
        };
        let binding = KlibReferenceBinding {
            declaration: identity.clone(),
            dispatch: Some(KlibReferenceDispatch {
                receiver,
                declaring_receiver,
            }),
        };
        if bound.as_ref().is_some_and(|previous| previous != &binding) {
            return KlibReferenceOrigin::Ambiguous;
        }
        bound = Some(binding);
    }
    bound.map_or(KlibReferenceOrigin::Missing, KlibReferenceOrigin::Exact)
}
