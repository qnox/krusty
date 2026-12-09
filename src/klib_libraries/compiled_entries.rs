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
//! be is given to the one it is the only candidate of. A declaration with no unique pairing is a
//! provider error.

use std::sync::{Arc, OnceLock};

use crate::fx_hash::{HashMap, HashSet};
use crate::metadata::id_signature::{
    compiled_function_signature, package_function_signature, CompiledSignatureTypes,
    KlibPublicIdSignature, MetadataContainer, SignatureTree, SignatureType, TypeView,
};
use crate::metadata::klib_ir::semantic_types::annotation_classifier;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrExprId, KlibIrExprKind, KlibIrFunction, KlibIrNullability,
    KlibIrType, KlibIrTypeArgument, KlibIrTypeId, KlibIrVariance,
};
use crate::metadata::klib_ir::{
    KlibIrConstant, KlibIrModuleTrees, KlibIrSignature, KlibIrSymbolKind,
};
use crate::metadata::semantic::{KotlinFunction, KotlinType, KotlinTypeParameterId};
use crate::types::Ty;

type Tree = SignatureTree<KotlinTypeParameterId>;

/// The identity a function's library serialized it under, and the parameters its compiled entry
/// takes after the function's source parameters.
pub(super) struct CompiledEntry {
    pub(super) signature: KlibPublicIdSignature,
    pub(super) synthetic_parameters: Box<[Ty]>,
    /// The applier scheme the plugin recorded on the compiled function.
    pub(super) target_scheme: Option<Box<str>>,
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
        let taken: HashSet<&KlibPublicIdSignature> = sources
            .iter()
            .zip(&settled)
            .filter_map(|(source, declared)| declared.then_some(source))
            .collect();
        let (unclaimed, mut candidates): (Vec<usize>, Vec<Vec<CompiledEntry>>) = declarations
            .iter()
            .zip(&sources)
            .zip(&settled)
            .map(|((declaration, source), declared)| {
                if *declared {
                    (0, Vec::new())
                } else {
                    library.candidates(container, declaration, source, &taken)
                }
            })
            .unzip();
        let mut entries: Vec<Option<CompiledEntry>> = declarations.iter().map(|_| None).collect();
        // A candidate only one declaration can be is that declaration's; the others give it up.
        while let Some(index) =
            (0..candidates.len()).find(|&index| !settled[index] && candidates[index].len() == 1)
        {
            let entry = candidates[index].remove(0);
            for (other, others) in candidates.iter_mut().enumerate() {
                if other != index {
                    others.retain(|candidate| candidate.signature != entry.signature);
                }
            }
            settled[index] = true;
            entries[index] = Some(entry);
        }
        // A function with no IR function of its name left to be its compiled entry is declared by
        // metadata alone, which is what it was published as before a plugin was involved.
        let undeclared = |index: usize| !settled[index] && unclaimed[index] == 0;
        match (0..settled.len()).find(|&index| !settled[index] && !undeclared(index)) {
            None => Ok(entries),
            Some(index) => Err(PairingError {
                index,
                detail: match candidates[index].len() {
                    0 => "no function the library's IR declares is its compiled entry".to_owned(),
                    count => format!(
                        "{count} functions the library's IR declares could each be its compiled entry"
                    ),
                },
            }),
        }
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

    /// The IR functions of `declaration`'s package and name that no metadata declaration owns, how
    /// many there are, and those of them that are its compiled entry.
    fn candidates(
        &self,
        container: MetadataContainer<'_>,
        declaration: &KotlinFunction,
        source: &KlibPublicIdSignature,
        taken: &HashSet<&KlibPublicIdSignature>,
    ) -> (usize, Vec<CompiledEntry>) {
        let key = (
            source.package().segments().into(),
            source.declaration().segments().into(),
        );
        let unclaimed: Vec<_> = self
            .by_path()
            .get(&key)
            .into_iter()
            .flatten()
            .filter(|candidate| !taken.contains(candidate))
            .collect();
        let entries = unclaimed
            .iter()
            .filter_map(|candidate| self.entry(container, declaration, candidate))
            .collect();
        (unclaimed.len(), entries)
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
        (&signature == candidate).then(|| CompiledEntry {
            signature: candidate.clone(),
            synthetic_parameters: types.appended,
            target_scheme: target_scheme(arena, function),
        })
    }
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
