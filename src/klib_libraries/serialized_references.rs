//! Exact serialized member references normalized before dependency template lowering.

use super::{declaration_bodies::declaration_signature, KlibCalleeOrigin, KlibLibraries};
use crate::fx_hash::{HashMap, HashSet};
use crate::libraries::{KlibDeclarationSignature, KlibDependencyCallable};
use crate::metadata::id_signature::{package_function_signature, MetadataClass, MetadataContainer};
use crate::metadata::klib_ir::{tree::KlibIrArena, KlibIrSignature, KlibIrSymbolKind};
use crate::symbol_source::SymbolSource;
use crate::types::Ty;
use std::sync::RwLock;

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
/// A reference is bound while the compilation checks the body that names it, when the checked
/// body graph reaches that body: hierarchy selection and signature projection are finished
/// before lowering starts, and lowering only looks a binding up. Opening binds nothing, so no
/// tree is decoded for a reference nothing reaches. A binding is made against the libraries as
/// they opened and kept for every compilation that shares the generation.
#[derive(Default)]
pub struct KlibReferenceBindings {
    libraries: Option<std::sync::Arc<KlibLibraries>>,
    /// Each module's references, each bound once: the lock guards only the table of slots, and a
    /// slot is filled outside it, so threads binding different references run side by side while
    /// two binding the same one wait for the first.
    bound: RwLock<HashMap<String, HashMap<KlibDeclarationSignature, std::sync::Arc<Slot>>>>,
    /// The trees of each module whose references are all bound, by the address of their arena.
    /// `libraries` keeps every decoded tree alive, so an address names one tree for as long as
    /// these bindings do. A body graph reaches many declarations of one tree, in every
    /// compilation; this is what walks and looks up the tree's references only once.
    bound_trees: RwLock<HashMap<String, HashSet<usize>>>,
}

type Slot = std::sync::OnceLock<KlibReferenceOrigin>;

impl KlibReferenceBindings {
    /// Bindings made against `opened`, the libraries as they opened.
    pub(super) fn over(opened: std::sync::Arc<KlibLibraries>) -> Self {
        Self {
            libraries: Some(opened),
            bound: RwLock::default(),
            bound_trees: RwLock::default(),
        }
    }

    /// Bind the exact callable references of `arena`, a tree a body of `module` is read from:
    /// every call, construction and callable reference of its declaration and of what is nested
    /// in it. No inherited alias enters the declaration index or the narrower intrinsic-support
    /// call graph.
    pub(super) fn bind_tree(&self, module: &str, arena: &KlibIrArena) {
        let tree = std::ptr::from_ref(arena) as usize;
        if self
            .bound_trees
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(module)
            .is_some_and(|trees| trees.contains(&tree))
        {
            return;
        }
        self.bind(
            module,
            arena
                .callable_symbols_of_every_function()
                .filter_map(|symbol| declaration_signature(&symbol.signature)),
        );
        // Recorded only now that every slot is filled: a thread that skips the tree looks its
        // references up right away.
        self.bound_trees
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(module.to_owned())
            .or_default()
            .insert(tree);
    }

    /// How many trees have had their references bound.
    #[cfg(test)]
    pub(super) fn bound_tree_count(&self) -> usize {
        self.bound_trees
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .map(HashSet::len)
            .sum()
    }

    /// Bind the `references` that the bodies of `module` name, unless they are bound already.
    fn bind(&self, module: &str, references: impl IntoIterator<Item = KlibDeclarationSignature>) {
        let Some(libraries) = &self.libraries else {
            return;
        };
        let references: Vec<KlibDeclarationSignature> = references.into_iter().collect();
        // Almost every reference a body names is bound already, so the common case only reads: the
        // threads checking different files look the table up together, and only a reference no
        // thread has bound takes the write lock.
        let mut pending = Vec::new();
        let mut unseen = Vec::new();
        {
            let bound = self
                .bound
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let slots = bound.get(module);
            for reference in references {
                match slots.and_then(|slots| slots.get(&reference)) {
                    Some(slot) => {
                        if slot.get().is_none() {
                            pending.push((reference, std::sync::Arc::clone(slot)));
                        }
                    }
                    None => unseen.push(reference),
                }
            }
        }
        if !unseen.is_empty() {
            let mut bound = self
                .bound
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !bound.contains_key(module) {
                bound.insert(module.to_owned(), HashMap::default());
            }
            let slots = bound
                .get_mut(module)
                .expect("the module's table was just made");
            for reference in unseen {
                let slot = match slots.get(&reference) {
                    Some(slot) => std::sync::Arc::clone(slot),
                    None => {
                        let slot = std::sync::Arc::new(Slot::new());
                        slots.insert(reference.clone(), std::sync::Arc::clone(&slot));
                        slot
                    }
                };
                pending.push((reference, slot));
            }
        }
        for (reference, slot) in pending {
            slot.get_or_init(|| normalize_reference(libraries, module, &reference));
        }
    }

    /// Lookup only: hierarchy selection and signature projection finished when the body that
    /// names `reference` was bound. A reference no reached body names is missing.
    pub fn get(&self, module: &str, reference: &KlibDeclarationSignature) -> KlibReferenceOrigin {
        let slot = self
            .bound
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(module)
            .and_then(|slots| slots.get(reference))
            .cloned();
        slot.and_then(|slot| slot.get().cloned())
            .unwrap_or(KlibReferenceOrigin::Missing)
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
    let Some((owner, classifier)) = libraries
        .inventory
        .classifiers_of(signature.package())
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
            loaded,
        )) = libraries.inventory.dependency_function(identity)
        else {
            continue;
        };
        if owner == declaring_owner {
            continue;
        }
        let declaration = &loaded.declaration;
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
