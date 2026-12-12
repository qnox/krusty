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
//! be is given to the one it is the only candidate of. A declaration left with several equally good
//! candidates is a provider error; one with none is declared by metadata alone.

use std::sync::{Arc, OnceLock};

use crate::fx_hash::{HashMap, HashSet};
use crate::libraries::{CompiledConstructorEntry, KlibCompiledFunctionParameters};
use crate::metadata::id_signature::{
    compiled_constructor_signature, compiled_function_signature, constructor_signature,
    package_function_signature, CompiledSignatureTypes, KlibPublicIdSignature, MetadataContainer,
    SignatureTree, SignatureType, TypeView,
};
use crate::metadata::klib_ir::signature_type::KlibIrSignatureType;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrFunction, KlibIrNullability, KlibIrType, KlibIrTypeArgument, KlibIrTypeId,
    KlibIrVariance,
};
use crate::metadata::klib_ir::{KlibIrModuleTrees, KlibIrSignature, KlibIrSymbolKind};
use crate::metadata::semantic::{
    KotlinConstructor, KotlinFunction, KotlinType, KotlinTypeParameterId,
};
use crate::types::Ty;

mod property_abi;
pub(super) use property_abi::CompiledPropertyAccessors;

type Tree = SignatureTree<KotlinTypeParameterId>;

/// The identity a function's library serialized it under, and the parameters its compiled entry
/// takes after the function's source parameters.
pub(super) struct CompiledEntry {
    pub(super) signature: KlibPublicIdSignature,
    pub(super) synthetic_parameters: Box<[Ty]>,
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

/// A package and a declaration path within it, as a signature names them.
type DeclarationPath = (Box<[String]>, Box<[String]>);

struct Library {
    trees: Arc<KlibIrModuleTrees>,
    /// The public function identities of each package and declaration path, built when the first
    /// function whose own signature the IR lacks asks for them.
    by_path: OnceLock<HashMap<DeclarationPath, Vec<KlibPublicIdSignature>>>,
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
        declarations: &[KotlinFunction],
    ) -> Result<Vec<Option<CompiledEntry>>, PairingError> {
        let Some(library) = &self.library else {
            return Ok(declarations.iter().map(|_| None).collect());
        };
        let sources = declarations
            .iter()
            .enumerate()
            .map(|(index, declaration)| {
                package_function_signature(container, declaration)
                    .map_err(|error| PairingError::new(index, error))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let settled: Vec<bool> = sources
            .iter()
            .map(|source| {
                library
                    .trees
                    .function(&KlibIrSignature::Public(source.clone()))
                    .is_some()
            })
            .collect();
        // What the IR declares under a metadata declaration's own signature is that declaration's.
        let taken: HashSet<&KlibPublicIdSignature> = sources
            .iter()
            .zip(&settled)
            .filter_map(|(source, declared)| declared.then_some(source))
            .collect();
        let candidates: Vec<Vec<CompiledEntry>> = declarations
            .iter()
            .zip(&sources)
            .zip(&settled)
            .map(|((declaration, source), declared)| {
                if *declared {
                    Vec::new()
                } else {
                    library.candidates(container, declaration, source, &taken)
                }
            })
            .collect();
        let mut entries =
            settle(settled, candidates, |entry| &entry.signature).map_err(|(index, count)| {
                PairingError {
                    index,
                    detail: format!(
                    "{count} functions the library's IR declares could each be its compiled entry"
                ),
                }
            })?;
        for ((entry, source), declaration) in entries.iter_mut().zip(&sources).zip(declarations) {
            if entry.is_none() {
                *entry = library.same_signature_result(declaration.borrow(), source);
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
        let settled: Vec<bool> = sources
            .iter()
            .map(|source| {
                library
                    .trees
                    .function(&KlibIrSignature::Public(source.clone()))
                    .is_some()
            })
            .collect();
        let taken: HashSet<&KlibPublicIdSignature> = sources
            .iter()
            .zip(&settled)
            .filter_map(|(source, declared)| declared.then_some(source))
            .collect();
        let candidates = constructors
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
        settle(settled, candidates, |entry| &entry.signature).map_err(|(index, count)| {
            PairingError {
                index,
                detail: format!(
                "{count} constructors the library's IR declares could each be its compiled entry"
            ),
            }
        })
    }
}

/// Gives each declaration the one candidate that is its own. A candidate only one declaration can
/// be is that declaration's; the others give it up. A declaration none of whose candidates is its
/// compiled entry is declared by metadata alone, as it was published before a plugin was involved:
/// a library's own metadata and IR disagree about such a declaration for reasons that are not a
/// plugin's. Only one with several equally good candidates has no pairing: its index and their
/// number.
fn settle<T>(
    mut settled: Vec<bool>,
    mut candidates: Vec<Vec<T>>,
    signature: impl Fn(&T) -> &KlibPublicIdSignature,
) -> Result<Vec<Option<T>>, (usize, usize)> {
    let mut entries: Vec<Option<T>> = candidates.iter().map(|_| None).collect();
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
    match (0..settled.len()).find(|&index| !settled[index] && candidates[index].len() > 1) {
        None => Ok(entries),
        Some(index) => Err((index, candidates[index].len())),
    }
}

impl Library {
    fn by_path(&self) -> &HashMap<DeclarationPath, Vec<KlibPublicIdSignature>> {
        self.by_path.get_or_init(|| {
            let mut index = HashMap::<_, Vec<_>>::default();
            for signature in self.trees.function_signatures() {
                if let KlibIrSignature::Public(public) = signature {
                    index
                        .entry((
                            public.package().segments().into(),
                            public.declaration().segments().into(),
                        ))
                        .or_default()
                        .push(public.clone());
                }
            }
            index
        })
    }

    /// The IR functions of `declaration`'s package and name that no metadata declaration owns and
    /// that are its compiled entry.
    fn candidates(
        &self,
        container: MetadataContainer<'_>,
        declaration: &KotlinFunction,
        source: &KlibPublicIdSignature,
        taken: &HashSet<&KlibPublicIdSignature>,
    ) -> Vec<CompiledEntry> {
        let key = (
            source.package().segments().into(),
            source.declaration().segments().into(),
        );
        self.by_path()
            .get(&key)
            .into_iter()
            .flatten()
            .filter(|candidate| !taken.contains(candidate))
            .filter_map(|candidate| self.entry(container, declaration, candidate))
            .collect()
    }

    /// The IR constructors of `source`'s class that no metadata constructor owns and that are the
    /// compiled entry of `constructor`.
    fn constructor_candidates(
        &self,
        container: MetadataContainer<'_>,
        constructor: &KotlinConstructor,
        source: &KlibPublicIdSignature,
        taken: &HashSet<&KlibPublicIdSignature>,
    ) -> Vec<CompiledConstructorEntry> {
        let key = (
            source.package().segments().into(),
            source.declaration().segments().into(),
        );
        self.by_path()
            .get(&key)
            .into_iter()
            .flatten()
            .filter(|candidate| !taken.contains(candidate))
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

    /// Return types are absent from public function mangling. A producer can publish a
    /// transformed result under the exact signature of its source declaration.
    fn same_signature_result(
        &self,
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
        let result = compiled_callback_type(&declaration.ret, arena, function.return_type)?;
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
        candidate: &KlibPublicIdSignature,
    ) -> Option<CompiledEntry> {
        let (arena, function) = self
            .trees
            .function(&KlibIrSignature::Public(candidate.clone()))?;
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
        if let Some(result) = compiled_callback_type(&declaration.ret, arena, function.return_type)
        {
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
    // A type parameter requires evidence connecting its source and serialized formal. Without
    // such a binding, a widened concrete callback is the full proof this provider can publish.
    let physical =
        crate::metadata::klib_ir::semantic_types::semantic_type(arena, &Default::default(), raw)
            .ok()?;
    if !physical.non_null().is_fun() {
        return None;
    }
    Some(CompiledCallbackType {
        mangled: expected(declared, false, arena, raw)?,
        raw: KlibIrSignatureType::read(arena, raw),
    })
}

/// The types of an IR function paired with a metadata declaration.
struct CompiledTypes {
    mangled: CompiledSignatureTypes,
    /// The semantic types of the parameters after the declaration's own.
    appended: Box<[Ty]>,
}

/// The types `function` has, where `declaration` has a type of its own, and the ones it takes after
/// them. `None` when `function` is not a function of `declaration`'s shape followed by any parameters
/// the plugin appended (a function that only takes a composable callback gains none).
fn compiled_types(
    declaration: &KotlinFunction,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Option<CompiledTypes> {
    if function.constructor
        || function.name != declaration.name
        || function.context_parameters.len() != declaration.context_count
        || function.extension_receiver.is_some() != declaration.receiver.is_some()
    {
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
    match (meta.view().ok()?, classifier.kind) {
        (
            TypeView::Parameter {
                id,
                nullable: declared,
            },
            KlibIrSymbolKind::TypeParameter,
        ) => agrees(declared).then_some(Tree::Parameter { id, nullable }),
        (
            TypeView::Class {
                fq_name,
                arguments: declared,
                nullable: declared_nullable,
            },
            KlibIrSymbolKind::Class,
        ) => {
            if !agrees(declared_nullable) {
                return None;
            }
            let serialized_name = class_name(&classifier.signature)?;
            let arguments = match (function_kind(&fq_name), function_kind(&serialized_name)) {
                (Some(declared_kind), Some(serialized_kind))
                    if declared_kind == serialized_kind =>
                {
                    function_arguments(&declared, arena, arguments)?
                }
                (None, None)
                    if *fq_name == *serialized_name && declared.len() == arguments.len() =>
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
                fq_name: serialized_name,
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

/// Which kind of function type a class is: ordinary, or suspend.
#[derive(Clone, Copy, Eq, PartialEq)]
enum FunctionKind {
    Ordinary,
    Suspend,
}

fn function_kind(name: &str) -> Option<FunctionKind> {
    let arity = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
    };
    if arity("kotlin.Function") {
        Some(FunctionKind::Ordinary)
    } else if arity("kotlin.coroutines.SuspendFunction") {
        Some(FunctionKind::Suspend)
    } else {
        None
    }
}
