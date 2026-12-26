//! The compiled entry of a function a compiler plugin transformed before its library serialized it.
//!
//! Metadata states a declaration as the source wrote it, and its signature is mangled from that
//! shape. A plugin that appends parameters to the compiled function (Compose's `$composer`,
//! `$changed` and `$default`) transforms the IR before it is serialized, so the library's IR
//! declares the function under the signature mangled from the transformed parameter list, and a
//! call links to that one.
//!
//! A pairing is authenticated by mangling: the metadata declaration is mangled with the types its
//! compiled form has (its own parameter types, widened where the plugin widened a function type,
//! followed by the parameters the IR function takes after them) and the result must be the
//! candidate's own signature. Candidates the library declares under a metadata declaration's own
//! signature are never another's compiled entry, and a candidate that two declarations could both
//! be is given to the one it is the only candidate of. A concrete declaration that cannot
//! authenticate any of the unclaimed functions at its declaration path is a provider error.

use std::borrow::Borrow;
use std::sync::{Arc, OnceLock};

use crate::fx_hash::{HashMap, HashSet};
use crate::libraries::{
    function_classifiers, CompiledConstructorEntry, KlibCompiledFunctionParameters,
};
use crate::metadata::id_signature::{
    compiled_constructor_signature, compiled_function_signature, constructor_signature,
    package_function_signature, CompiledSignatureTypes, KlibDeclarationPath, KlibPublicIdSignature,
    MetadataContainer, SignatureTree, SignatureType, TypeView,
};
use crate::metadata::klib_ir::semantic_types::annotation_classifier;
use crate::metadata::klib_ir::signature_type::KlibIrSignatureType;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrExprId, KlibIrExprKind, KlibIrFunction, KlibIrNullability,
    KlibIrType, KlibIrTypeArgument, KlibIrTypeId, KlibIrVariance,
};
use crate::metadata::klib_ir::{
    KlibIrConstant, KlibIrModuleTrees, KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind,
};
use crate::metadata::semantic::{
    declaration_modality, declaration_visibility, KotlinConstructor, KotlinFunction, KotlinType,
    KotlinTypeParameter, KotlinTypeParameterId,
};
use crate::types::{type_name, Ty};

#[cfg(test)]
mod formal_evidence_tests;
mod property_abi;
pub(super) use property_abi::CompiledPropertyAccessors;

type Tree = SignatureTree<KotlinTypeParameterId>;

/// The identity a function's library serialized it under, and the parameters its compiled entry
/// takes after the function's source parameters.
pub(super) struct CompiledEntry {
    pub(super) signature: KlibPublicIdSignature,
    pub(super) synthetic_parameters: Box<[Ty]>,
    /// The applier scheme the plugin recorded on the compiled function.
    pub(super) target_scheme: Option<Box<str>>,
    pub(super) compiled_parameters: Arc<KlibCompiledFunctionParameters>,
}

/// Why a metadata function has no compiled entry.
pub(super) struct PairingError {
    /// The function's position among the declarations paired together.
    pub(super) index: usize,
    pub(super) detail: String,
}

impl PairingError {
    fn new(index: usize, error: impl std::fmt::Display) -> Self {
        Self {
            index,
            detail: error.to_string(),
        }
    }
}

/// The serialized IR functions of one library, by which a metadata function finds its compiled
/// entry. A library without IR (a metadata-only archive) pairs nothing.
#[derive(Clone, Default)]
pub(super) struct CompiledEntries {
    library: Option<Arc<Library>>,
}

struct Library {
    trees: Arc<KlibIrModuleTrees>,
    /// The public function identities of each package and declaration path, built when the first
    /// function whose own signature the IR lacks asks for them.
    by_path: OnceLock<HashMap<KlibDeclarationPath, Vec<KlibPublicIdSignature>>>,
}

impl CompiledEntries {
    /// The functions `trees` serializes.
    pub(super) fn of(trees: Arc<KlibIrModuleTrees>) -> Self {
        Self {
            library: Some(Arc::new(Library {
                trees,
                by_path: OnceLock::new(),
            })),
        }
    }

    /// The compiled entry of each of `declarations`, which sit together in `container`: `None` for
    /// a function the IR declares under the signature its metadata mangles to, which takes none of
    /// a plugin's parameters.
    pub(super) fn pair(
        &self,
        container: MetadataContainer<'_>,
        declarations: &[impl Borrow<KotlinFunction>],
    ) -> Result<Vec<Option<CompiledEntry>>, PairingError> {
        let Some(library) = &self.library else {
            return Ok(declarations.iter().map(|_| None).collect());
        };
        let sources = declarations
            .iter()
            .enumerate()
            .map(|(index, declaration)| {
                package_function_signature(container, declaration.borrow())
                    .map_err(|error| PairingError::new(index, error))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut settled: Vec<bool> = sources
            .iter()
            .map(|source| {
                library
                    .trees
                    .function(&KlibIrSignature::Public(source.clone()))
                    .is_some()
            })
            .collect();
        // What the IR declares under a metadata declaration's own signature is that declaration's.
        let mut taken: HashSet<KlibPublicIdSignature> = sources
            .iter()
            .zip(&settled)
            .filter(|(_, declared)| **declared)
            .map(|(source, _)| source.clone())
            .collect();
        let mut candidates: Vec<Vec<CompiledEntry>> = declarations
            .iter()
            .zip(&sources)
            .zip(&settled)
            .map(|((declaration, source), declared)| {
                if *declared {
                    Vec::new()
                } else {
                    library.candidates(container, declaration.borrow(), source, &taken)
                }
            })
            .collect();
        let had_candidate = candidates
            .iter()
            .map(|entries| !entries.is_empty())
            .collect::<Vec<_>>();
        let mut entries =
            settle_candidates(&mut settled, &mut candidates, |entry| &entry.signature);
        taken.extend(
            entries
                .iter()
                .flatten()
                .map(|entry| entry.signature.clone()),
        );
        for (index, declaration) in declarations.iter().enumerate() {
            if settled[index] {
                continue;
            }
            if had_candidate[index] {
                return Err(unsettled_error(index, candidates[index].len(), "functions"));
            }
            let declaration = declaration.borrow();
            if !declaration.is_expect
                && !container.classes.iter().any(|class| class.expect)
                && !declaration.is_external
                && !declaration.modality.is_abstract()
                && library
                    .functions_at(&sources[index])
                    .iter()
                    .filter(|candidate| !taken.contains(candidate))
                    .any(|candidate| {
                        library.competing_declaration(
                            container,
                            declaration,
                            &sources[index],
                            candidate,
                        )
                    })
            {
                return Err(PairingError::new(
                    index,
                    "no unclaimed IR function of its declaration shape matches its compiled signature",
                ));
            }
        }
        for ((entry, source), declaration) in entries.iter_mut().zip(&sources).zip(declarations) {
            if entry.is_none() {
                *entry = library.same_signature_result(container, declaration.borrow(), source);
            }
        }
        Ok(entries)
    }

    /// The compiled entry of each of `constructors` of the class `container` ends with: the
    /// identity the library's IR serializes it under, `None` for one it declares under the
    /// identity its metadata mangles to. A plugin widens a constructor's function-typed parameter
    /// as it does a function's; it appends no parameter to a constructor.
    pub(super) fn pair_constructors(
        &self,
        container: MetadataContainer<'_>,
        constructors: &[KotlinConstructor],
    ) -> Result<Vec<Option<CompiledConstructorEntry>>, PairingError> {
        let Some(library) = &self.library else {
            return Ok(constructors.iter().map(|_| None).collect());
        };
        let sources = constructors
            .iter()
            .enumerate()
            .map(|(index, constructor)| {
                constructor_signature(container, constructor)
                    .map_err(|error| PairingError::new(index, error))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut settled: Vec<bool> = sources
            .iter()
            .map(|source| {
                library
                    .trees
                    .function(&KlibIrSignature::Public(source.clone()))
                    .is_some()
            })
            .collect();
        let taken: HashSet<KlibPublicIdSignature> = sources
            .iter()
            .zip(&settled)
            .filter(|(_, declared)| **declared)
            .map(|(source, _)| source.clone())
            .collect();
        let mut candidates: Vec<Vec<CompiledConstructorEntry>> = constructors
            .iter()
            .zip(&sources)
            .zip(&settled)
            .map(|((constructor, source), declared)| {
                if *declared {
                    Vec::new()
                } else {
                    library.constructor_candidates(container, constructor, source, &taken)
                }
            })
            .collect();
        let had_candidate = candidates
            .iter()
            .map(|entries| !entries.is_empty())
            .collect::<Vec<_>>();
        let entries = settle_candidates(&mut settled, &mut candidates, |entry| &entry.signature);
        match (0..settled.len()).find(|&index| !settled[index] && had_candidate[index]) {
            None => Ok(entries),
            Some(index) => Err(unsettled_error(
                index,
                candidates[index].len(),
                "constructors",
            )),
        }
    }
}

/// Settles each declaration whose candidates only it can take: a candidate that only one
/// declaration can be is that declaration's entry, and the others give it up. Returns each
/// declaration's settled entry; a declaration left in `settled == false` is ambiguous or lost its
/// candidates to another.
fn settle_candidates<E>(
    settled: &mut [bool],
    candidates: &mut [Vec<E>],
    signature: impl Fn(&E) -> &KlibPublicIdSignature,
) -> Vec<Option<E>> {
    let mut entries: Vec<Option<E>> = candidates.iter().map(|_| None).collect();
    while let Some(index) =
        (0..candidates.len()).find(|&index| !settled[index] && candidates[index].len() == 1)
    {
        let entry = candidates[index].remove(0);
        for (other, others) in candidates.iter_mut().enumerate() {
            if other != index {
                others.retain(|candidate| signature(candidate) != signature(&entry));
            }
        }
        settled[index] = true;
        entries[index] = Some(entry);
    }
    entries
}

fn unsettled_error(index: usize, remaining: usize, kind: &str) -> PairingError {
    let detail = match remaining {
        0 => "every matching compiled entry also matches another metadata declaration".to_owned(),
        count => {
            format!("{count} {kind} the library's IR declares could each be its compiled entry")
        }
    };
    PairingError::new(index, detail)
}

impl Library {
    /// The IR constructors of `source`'s class that no metadata constructor owns and that are the
    /// compiled entry of `constructor`.
    fn constructor_candidates(
        &self,
        container: MetadataContainer<'_>,
        constructor: &KotlinConstructor,
        source: &KlibPublicIdSignature,
        taken: &HashSet<KlibPublicIdSignature>,
    ) -> Vec<CompiledConstructorEntry> {
        self.functions_at(source)
            .iter()
            .filter(|candidate| !taken.contains(*candidate))
            .filter_map(|candidate| {
                let (arena, function) = self
                    .trees
                    .function(&KlibIrSignature::Public(candidate.clone()))?;
                let types = compiled_constructor_parameters(constructor, arena, function)?;
                let signature =
                    compiled_constructor_signature(container, constructor, &types).ok()?;
                (&signature == candidate).then(|| CompiledConstructorEntry {
                    signature,
                    parameters: function
                        .regular_parameters
                        .iter()
                        .map(|parameter| KlibIrSignatureType::read(arena, parameter.ty))
                        .collect(),
                })
            })
            .collect()
    }

    fn by_path(&self) -> &HashMap<KlibDeclarationPath, Vec<KlibPublicIdSignature>> {
        self.by_path.get_or_init(|| {
            let mut index = HashMap::<_, Vec<_>>::default();
            for signature in self.trees.function_signatures() {
                if let KlibIrSignature::Public(public) = signature {
                    index
                        .entry(public.declaration_path())
                        .or_default()
                        .push(public.clone());
                }
            }
            index
        })
    }

    fn functions_at(&self, source: &KlibPublicIdSignature) -> &[KlibPublicIdSignature] {
        self.by_path()
            .get(&source.declaration_path())
            .map_or(&[], Vec::as_slice)
    }

    /// A declaration with this path can compete for the source entry only when its independent
    /// declaration facts agree. The public signature index also contains private members and
    /// functions generated into IR by plugins, which may have no corresponding metadata.
    fn competing_declaration(
        &self,
        container: MetadataContainer<'_>,
        declaration: &KotlinFunction,
        source: &KlibPublicIdSignature,
        candidate: &KlibPublicIdSignature,
    ) -> bool {
        let Some((_, function)) = self
            .trees
            .function(&KlibIrSignature::Public(candidate.clone()))
        else {
            return false;
        };
        function_header_agrees(container, declaration, source, candidate, function)
    }

    /// The IR functions of `declaration`'s package and name that no metadata declaration owns and
    /// that are its compiled entry.
    fn candidates(
        &self,
        container: MetadataContainer<'_>,
        declaration: &KotlinFunction,
        source: &KlibPublicIdSignature,
        taken: &HashSet<KlibPublicIdSignature>,
    ) -> Vec<CompiledEntry> {
        self.functions_at(source)
            .iter()
            .filter(|candidate| !taken.contains(candidate))
            .filter_map(|candidate| self.entry(container, declaration, source, candidate))
            .collect()
    }

    /// Return types are absent from public function mangling. A producer can publish a
    /// transformed result under the exact signature of its source declaration.
    fn same_signature_result(
        &self,
        container: MetadataContainer<'_>,
        declaration: &KotlinFunction,
        signature: &KlibPublicIdSignature,
    ) -> Option<CompiledEntry> {
        if !has_callback_type_annotations(&declaration.ret) {
            return None;
        }
        let (arena, function) = self
            .trees
            .function(&KlibIrSignature::Public(signature.clone()))?;
        if !function_roles_agree_for_result(declaration, function) {
            return None;
        }
        let result = compiled_callback_type(
            &declaration.ret,
            arena,
            function.return_type,
            &DeclaredFormals::of_function(container, signature, declaration),
        )?;
        Some(CompiledEntry {
            signature: signature.clone(),
            compiled_parameters: Arc::new(KlibCompiledFunctionParameters::from_result_only(
                arena, function, result.raw,
            )),
            synthetic_parameters: Box::default(),
            target_scheme: target_scheme(arena, function),
        })
    }

    /// `candidate` as the compiled entry of `declaration`: the function's metadata mangled with the
    /// types `candidate` has is `candidate`'s own identity.
    fn entry(
        &self,
        container: MetadataContainer<'_>,
        declaration: &KotlinFunction,
        source: &KlibPublicIdSignature,
        candidate: &KlibPublicIdSignature,
    ) -> Option<CompiledEntry> {
        let (arena, function) = self
            .trees
            .function(&KlibIrSignature::Public(candidate.clone()))?;
        if !function_header_agrees(container, declaration, source, candidate, function) {
            return None;
        }
        let types = compiled_types(declaration, arena, function)?;
        let signature = compiled_function_signature(container, declaration, &types.mangled).ok()?;
        if &signature != candidate {
            return None;
        }
        let mut parameters = KlibCompiledFunctionParameters::from_paired_entry(
            arena,
            function,
            function.regular_parameters.len() - types.appended.len(),
        );
        if let Some(result) = compiled_callback_type(
            &declaration.ret,
            arena,
            function.return_type,
            &DeclaredFormals::of_function(container, candidate, declaration),
        ) {
            parameters = parameters.with_result(result.raw);
        }
        Some(CompiledEntry {
            signature: candidate.clone(),
            compiled_parameters: Arc::new(parameters),
            synthetic_parameters: types.appended,
            target_scheme: target_scheme(arena, function),
        })
    }
}

fn function_header_agrees(
    container: MetadataContainer<'_>,
    declaration: &KotlinFunction,
    source: &KlibPublicIdSignature,
    candidate: &KlibPublicIdSignature,
    function: &KlibIrFunction,
) -> bool {
    let flags = function.base.flags;
    let external = flags & crate::metadata::function_flags::IS_EXTERNAL != 0;
    let dispatch = !container.classes.is_empty() && !declaration.is_static;
    candidate.mask() == source.mask()
        && declaration_visibility(flags) == declaration.visibility
        && declaration_modality(flags) == declaration.modality
        && external == declaration.is_external
        && (declaration.is_synthesized || !function.base.generated_by_plugin())
        && function.dispatch_receiver.is_some() == dispatch
        && function.type_parameters.len() == declaration.formals.len()
        && function_roles_agree(declaration, function)
        && declaration
            .params
            .len()
            .checked_sub(declaration.context_count)
            .is_some_and(|source_values| function.regular_parameters.len() >= source_values)
}

fn function_roles_agree_for_result(declared: &KotlinFunction, serialized: &KlibIrFunction) -> bool {
    !serialized.constructor
        && serialized.name == declared.name
        && serialized.extension_receiver.is_some() == declared.receiver.is_some()
        && serialized.context_parameters.len() == declared.context_count
        && serialized.regular_parameters.len()
            == declared.params.len().saturating_sub(declared.context_count)
}

fn has_callback_type_annotations(ty: &KotlinType) -> bool {
    matches!(ty, KotlinType::Class { shape, .. } if !shape.type_annotations.is_empty())
}

/// A source function type whose exact compiled shape the producer published. The plugin
/// authenticates its generated frame, and the structural matcher checks the declared input and
/// result types independently of those new operands.
struct CompiledCallbackType {
    raw: KlibIrSignatureType,
    mangled: Tree,
}

fn compiled_callback_type(
    declared: &KotlinType,
    arena: &KlibIrArena,
    raw: KlibIrTypeId,
    formals: &DeclaredFormals<'_>,
) -> Option<CompiledCallbackType> {
    let KotlinType::Class { args, shape, .. } = declared else {
        return None;
    };
    if shape.type_annotations.is_empty() {
        return None;
    }
    let source_arity = args.len().checked_sub(1)?;
    let KlibIrType::Simple { arguments, .. } = arena.ty(raw) else {
        return None;
    };
    let (_, generated_and_result) = arguments.split_at_checked(source_arity)?;
    let (_, generated) = generated_and_result.split_last()?;
    let generated = generated
        .iter()
        .map(|argument| {
            let KlibIrTypeArgument::Type {
                variance: KlibIrVariance::Invariant,
                ty,
            } = argument
            else {
                return None;
            };
            crate::metadata::klib_ir::semantic_types::semantic_type(arena, &Default::default(), *ty)
                .ok()
        })
        .collect::<Option<Vec<_>>>()?;
    if !crate::plugins::compose::authenticates_compiled_function_type(
        &shape.type_annotations,
        source_arity,
        &generated,
    ) {
        return None;
    }
    // A type parameter requires evidence connecting its source and serialized formal: the
    // serialized formal must be the one of the declaration or of a class around it that the
    // metadata type parameter names. Without a type parameter, a widened concrete callback is
    // the full proof this provider can publish.
    let mut bound = Vec::new();
    if !bind_type_parameters(declared, arena, raw, &mut bound) {
        return None;
    }
    if bound.is_empty() {
        let physical = crate::metadata::klib_ir::semantic_types::semantic_type(
            arena,
            &Default::default(),
            raw,
        )
        .ok()?;
        if !physical.non_null().is_fun() {
            return None;
        }
    } else if !bound
        .iter()
        .all(|(parameter, symbol)| formals.declares(*parameter, symbol))
    {
        return None;
    }
    Some(CompiledCallbackType {
        mangled: expected(declared, false, arena, raw)?,
        raw: KlibIrSignatureType::read(arena, raw),
    })
}

/// The type parameters a declaration can name: its own, under its serialized signature when it is
/// a function, and those of the classes around it, under theirs.
pub(super) struct DeclaredFormals<'a> {
    container: MetadataContainer<'a>,
    own: Option<(&'a KlibPublicIdSignature, &'a [KotlinTypeParameter])>,
}

impl<'a> DeclaredFormals<'a> {
    pub(super) fn of_class_member(container: MetadataContainer<'a>) -> Self {
        Self {
            container,
            own: None,
        }
    }

    fn of_function(
        container: MetadataContainer<'a>,
        signature: &'a KlibPublicIdSignature,
        declaration: &'a KotlinFunction,
    ) -> Self {
        Self {
            container,
            own: Some((signature, &declaration.formals)),
        }
    }

    /// Whether the serialized type parameter `symbol` is the declared formal `parameter`.
    fn declares(&self, parameter: KotlinTypeParameterId, symbol: &KlibIrSymbol) -> bool {
        let KlibIrSignature::TypeParameter { owner, index } = &symbol.signature else {
            return false;
        };
        let index = *index as usize;
        let names = |path: &crate::metadata::id_signature::KlibNamePath| path.segments().to_vec();
        if let Some((signature, formals)) = self.own {
            if owner == signature {
                return formals
                    .get(index)
                    .is_some_and(|formal| formal.id == parameter);
            }
        }
        let package_agrees = names(owner.package()) == self.container.package;
        package_agrees
            && (1..=self.container.classes.len()).any(|depth| {
                let around = &self.container.classes[..depth];
                names(owner.declaration())
                    .iter()
                    .map(String::as_str)
                    .eq(around.iter().map(|class| class.name))
                    && around[depth - 1]
                        .type_params
                        .get(index)
                        .is_some_and(|formal| formal.id == parameter)
            })
    }
}

/// The serialized type parameter each type parameter `meta` names stands for in the serialized type
/// `id`, appended to `bindings`. A function type the plugin widened aligns its declared leading
/// arguments and result with the serialized ones around the arguments it added. `false` when the
/// two types do not align.
fn bind_type_parameters(
    meta: &KotlinType,
    arena: &KlibIrArena,
    id: KlibIrTypeId,
    bindings: &mut Vec<(KotlinTypeParameterId, KlibIrSymbol)>,
) -> bool {
    let KlibIrType::Simple {
        classifier,
        arguments,
        ..
    } = arena.ty(id)
    else {
        return !contains_parameter(meta);
    };
    match meta {
        KotlinType::Param { id: parameter, .. } => {
            if classifier.kind != KlibIrSymbolKind::TypeParameter {
                return false;
            }
            bindings.push((*parameter, classifier.clone()));
            true
        }
        KotlinType::Class { args, .. } => {
            let pairs: Vec<(&KotlinType, &KlibIrTypeArgument)> = if args.len() == arguments.len() {
                args.iter().zip(arguments).collect()
            } else if let ([leading @ .., result], [.., serialized_result]) =
                (args.as_slice(), arguments.as_slice())
            {
                if arguments.len() < args.len() {
                    return false;
                }
                leading
                    .iter()
                    .zip(arguments)
                    .chain(std::iter::once((result, serialized_result)))
                    .collect()
            } else {
                return false;
            };
            pairs.into_iter().all(|(meta, argument)| match argument {
                KlibIrTypeArgument::Type { ty, .. } => {
                    let inner = match meta {
                        KotlinType::InProjection(inner) | KotlinType::OutProjection(inner) => inner,
                        other => other,
                    };
                    bind_type_parameters(inner, arena, *ty, bindings)
                }
                KlibIrTypeArgument::Star => !contains_parameter(meta),
            })
        }
        KotlinType::InProjection(inner) | KotlinType::OutProjection(inner) => {
            bind_type_parameters(inner, arena, id, bindings)
        }
        KotlinType::Dynamic | KotlinType::Star => true,
    }
}

fn contains_parameter(meta: &KotlinType) -> bool {
    match meta {
        KotlinType::Param { .. } => true,
        KotlinType::Class { args, .. } => args.iter().any(contains_parameter),
        KotlinType::InProjection(inner) | KotlinType::OutProjection(inner) => {
            contains_parameter(inner)
        }
        KotlinType::Dynamic | KotlinType::Star => false,
    }
}

/// The types of an IR function paired with a metadata declaration.
struct CompiledTypes {
    mangled: CompiledSignatureTypes,
    /// The semantic types of the parameters after the declaration's own.
    appended: Box<[Ty]>,
}

fn function_roles_agree(declaration: &KotlinFunction, function: &KlibIrFunction) -> bool {
    !function.constructor
        && function.name == declaration.name
        && function.context_parameters.len() == declaration.context_count
        && function.extension_receiver.is_some() == declaration.receiver.is_some()
}

/// The types `function` has, where `declaration` has a type of its own, and the ones it takes after
/// them. `None` when `function` is not a function of `declaration`'s shape followed by any parameters
/// the plugin appended (a function that only takes a composable callback gains none).
fn compiled_types(
    declaration: &KotlinFunction,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Option<CompiledTypes> {
    if !function_roles_agree(declaration, function) {
        return None;
    }
    let (contexts, values) = declaration.params.split_at(declaration.context_count);
    let (own, appended) = function.regular_parameters.split_at_checked(values.len())?;
    let receiver = match (&declaration.receiver, &function.extension_receiver) {
        (Some(meta), Some(parameter)) => Some(expected(meta, false, arena, parameter.ty)?),
        _ => None,
    };
    let declared = contexts
        .iter()
        .zip(&function.context_parameters)
        .chain(values.iter().zip(own));
    let mut parameters = Vec::with_capacity(declaration.params.len() + appended.len());
    for (index, (meta, parameter)) in declared.enumerate() {
        let defaulted = declaration
            .param_defaults
            .get(index)
            .copied()
            .unwrap_or(false);
        parameters.push(expected(meta, defaulted, arena, parameter.ty)?);
    }
    for parameter in appended {
        parameters.push(serialized(arena, parameter.ty)?);
    }
    let appended = appended
        .iter()
        .map(|parameter| {
            crate::metadata::klib_ir::semantic_types::semantic_type(
                arena,
                &Default::default(),
                parameter.ty,
            )
            .ok()
        })
        .collect::<Option<Vec<_>>>()?
        .into_boxed_slice();
    Some(CompiledTypes {
        mangled: CompiledSignatureTypes {
            receiver,
            parameters,
        },
        appended,
    })
}

/// The types `function` has where `constructor` has a type of its own: a function type widened by
/// the parameters the plugin put before its result. `None` when `function` is not a constructor of
/// `constructor`'s shape.
fn compiled_constructor_parameters(
    constructor: &KotlinConstructor,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Option<Vec<Tree>> {
    if !function.constructor
        || !function.context_parameters.is_empty()
        || function.regular_parameters.len() != constructor.params.len()
    {
        return None;
    }
    constructor
        .params
        .iter()
        .zip(&function.regular_parameters)
        .enumerate()
        .map(|(index, (meta, parameter))| {
            let defaulted = constructor
                .param_defaults
                .get(index)
                .copied()
                .unwrap_or(false);
            expected(meta, defaulted, arena, parameter.ty)
        })
        .collect()
}

/// The serialized type `id` as a declared type of `meta`'s shape: the same classifiers and
/// nullability, with a function type widened by the parameters the plugin put before its result.
/// A parameter with a default value may have become nullable. `None` where the two disagree.
fn expected(
    meta: &KotlinType,
    nullable_default: bool,
    arena: &KlibIrArena,
    id: KlibIrTypeId,
) -> Option<Tree> {
    let view = meta.view().ok()?;
    if matches!(view, TypeView::Dynamic) {
        return matches!(arena.ty(id), KlibIrType::Dynamic { .. }).then_some(Tree::Dynamic);
    }
    let KlibIrType::Simple {
        classifier,
        nullability,
        arguments,
        ..
    } = arena.ty(id)
    else {
        return None;
    };
    let nullable = *nullability == KlibIrNullability::MarkedNullable;
    let agrees = |declared: bool| declared == nullable || (nullable_default && !declared);
    match (view, classifier.kind) {
        (
            TypeView::Parameter {
                id,
                nullable: declared,
            },
            KlibIrSymbolKind::TypeParameter,
        ) => agrees(declared).then_some(Tree::Parameter { id, nullable }),
        (
            TypeView::Class {
                arguments: declared,
                nullable: declared_nullable,
                ..
            },
            KlibIrSymbolKind::Class,
        ) => {
            if !agrees(declared_nullable) {
                return None;
            }
            let KotlinType::Class {
                internal, shape, ..
            } = meta
            else {
                return None;
            };
            let declared_name = type_name(internal);
            let KlibIrSignature::Public(serialized_class) = &classifier.signature else {
                return None;
            };
            let serialized_name =
                crate::metadata::klib_ir::semantic_types::classifier_name(serialized_class).ok()?;
            let arguments = match (
                function_classifiers::classifier(declared_name),
                function_classifiers::classifier(serialized_name),
            ) {
                (Some(declared_kind), Some(serialized_kind))
                    if (shape.suspend || declared_kind.is_suspend())
                        == serialized_kind.is_suspend()
                        && declared_kind.is_reflective() == serialized_kind.is_reflective() =>
                {
                    function_arguments(&declared, arena, arguments)?
                }
                (None, None)
                    if declared_name == serialized_name && declared.len() == arguments.len() =>
                {
                    declared
                        .iter()
                        .zip(arguments)
                        .map(|(meta, argument)| expected_argument(meta, arena, argument))
                        .collect::<Option<_>>()?
                }
                _ => return None,
            };
            Some(Tree::Class {
                fq_name: class_name(&classifier.signature)?,
                arguments,
                nullable,
            })
        }
        _ => None,
    }
}

/// A function type's arguments after the plugin widened it: the declared parameters lead, the
/// parameters the plugin added follow them, and the result is the declared one.
fn function_arguments(
    declared: &[&KotlinType],
    arena: &KlibIrArena,
    serialized: &[KlibIrTypeArgument],
) -> Option<Vec<Tree>> {
    let ([leading @ .., result], [.., serialized_result]) = (declared, serialized) else {
        return None;
    };
    let added = serialized.len().checked_sub(declared.len())?;
    let mut arguments = Vec::with_capacity(serialized.len());
    for (meta, argument) in leading.iter().zip(serialized) {
        arguments.push(expected_argument(meta, arena, argument)?);
    }
    for argument in &serialized[leading.len()..leading.len() + added] {
        arguments.push(serialized_argument(arena, argument)?);
    }
    arguments.push(expected_argument(result, arena, serialized_result)?);
    Some(arguments)
}

fn expected_argument(
    meta: &KotlinType,
    arena: &KlibIrArena,
    argument: &KlibIrTypeArgument,
) -> Option<Tree> {
    match (meta.view().ok()?, argument) {
        (TypeView::Star, KlibIrTypeArgument::Star) => Some(Tree::Star),
        (
            TypeView::In(inner),
            KlibIrTypeArgument::Type {
                variance: KlibIrVariance::In,
                ty,
            },
        ) => Some(Tree::In(Box::new(expected(inner, false, arena, *ty)?))),
        (
            TypeView::Out(inner),
            KlibIrTypeArgument::Type {
                variance: KlibIrVariance::Out,
                ty,
            },
        ) => Some(Tree::Out(Box::new(expected(inner, false, arena, *ty)?))),
        (
            _,
            KlibIrTypeArgument::Type {
                variance: KlibIrVariance::Invariant,
                ty,
            },
        ) => expected(meta, false, arena, *ty),
        _ => None,
    }
}

/// A serialized type no metadata declares, such as a parameter a plugin appended. It cannot name
/// a type parameter, which only a declaration's own types can.
fn serialized(arena: &KlibIrArena, id: KlibIrTypeId) -> Option<Tree> {
    let KlibIrType::Simple {
        classifier,
        nullability,
        arguments,
        ..
    } = arena.ty(id)
    else {
        return None;
    };
    (classifier.kind == KlibIrSymbolKind::Class).then_some(())?;
    Some(Tree::Class {
        fq_name: class_name(&classifier.signature)?,
        arguments: arguments
            .iter()
            .map(|argument| serialized_argument(arena, argument))
            .collect::<Option<_>>()?,
        nullable: *nullability == KlibIrNullability::MarkedNullable,
    })
}

fn serialized_argument(arena: &KlibIrArena, argument: &KlibIrTypeArgument) -> Option<Tree> {
    match argument {
        KlibIrTypeArgument::Star => Some(Tree::Star),
        KlibIrTypeArgument::Type { variance, ty } => {
            let ty = serialized(arena, *ty)?;
            Some(match variance {
                KlibIrVariance::Invariant => ty,
                KlibIrVariance::In => Tree::In(Box::new(ty)),
                KlibIrVariance::Out => Tree::Out(Box::new(ty)),
            })
        }
    }
}

/// The package and class names a class signature names, joined with `.` as the mangler spells a
/// class.
fn class_name(signature: &KlibIrSignature) -> Option<String> {
    let KlibIrSignature::Public(class) = signature else {
        return None;
    };
    let mut segments = class
        .package()
        .segments()
        .iter()
        .chain(class.declaration().segments());
    let mut name = segments.next()?.clone();
    for segment in segments {
        name.push('.');
        name.push_str(segment);
    }
    Some(name)
}

#[cfg(test)]
mod classifier_authentication_tests {
    use super::*;
    use crate::metadata::klib_ir::KlibIrSymbol;

    #[test]
    fn equal_mangled_class_spellings_do_not_identify_the_same_classifier() {
        let mut arena = KlibIrArena::default();
        let package_class = type_name("fixture/Outer/Inner");
        let nested_class = KotlinType::class("fixture/Outer.Inner");
        let serialized = arena.push_type(KlibIrType::Simple {
            classifier: KlibIrSymbol {
                kind: KlibIrSymbolKind::Class,
                signature: KlibIrSignature::Public(KlibPublicIdSignature::classifier(
                    package_class,
                )),
            },
            nullability: KlibIrNullability::NotSpecified,
            arguments: Vec::new(),
            annotations: Vec::new(),
            abbreviation: None,
        });
        assert!(expected(&nested_class, false, &arena, serialized).is_none());
    }
}

/// The applier scheme recorded by the annotations of the compiled function.
fn target_scheme(arena: &KlibIrArena, function: &KlibIrFunction) -> Option<Box<str>> {
    crate::libraries::applier_target::compiled_target_scheme(|class, _| {
        function.base.annotations.iter().find_map(|annotation| {
            if annotation_classifier(annotation)? != class {
                return None;
            }
            // Each annotation of a scheme has one parameter, which is a string.
            let argument = single_argument(&annotation.access.arguments)?;
            match &arena.expr(argument).kind {
                KlibIrExprKind::Const(KlibIrConstant::String(text)) => Some(text.clone()),
                _ => None,
            }
        })
    })
}

/// The one argument an annotation with a single parameter supplies, in either argument layout.
fn single_argument(arguments: &KlibIrArguments) -> Option<KlibIrExprId> {
    match arguments {
        KlibIrArguments::Flat(arguments) => match arguments.as_slice() {
            [Some(argument)] => Some(*argument),
            _ => None,
        },
        KlibIrArguments::Split {
            dispatch_receiver: None,
            extension_receiver: None,
            values,
        } => match values.as_slice() {
            [Some(argument)] => Some(*argument),
            _ => None,
        },
        KlibIrArguments::Split { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::single_argument;
    use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrArguments, KlibIrExprKind};

    #[test]
    fn a_single_argument_is_read_from_either_layout() {
        let mut arena = KlibIrArena::default();
        let argument = arena.push_expr(
            None,
            KlibIrExprKind::Const(crate::metadata::klib_ir::KlibIrConstant::Null),
        );
        assert_eq!(
            single_argument(&KlibIrArguments::Flat(vec![Some(argument)])),
            Some(argument)
        );
        assert_eq!(
            single_argument(&KlibIrArguments::Split {
                dispatch_receiver: None,
                extension_receiver: None,
                values: vec![Some(argument)],
            }),
            Some(argument)
        );
        assert_eq!(single_argument(&KlibIrArguments::Flat(vec![None])), None);
        assert_eq!(single_argument(&KlibIrArguments::Flat(Vec::new())), None);
    }
}
