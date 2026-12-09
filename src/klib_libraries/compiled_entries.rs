//! The compiled entry of a function a compiler plugin transformed before its library serialized it.
//!
//! Metadata states a declaration as the source wrote it, and its signature is mangled from that
//! shape. A plugin that appends parameters to the compiled function (Compose's `$composer`,
//! `$changed` and `$default`) transforms the IR before it is serialized, so the library's IR
//! declares the function under the signature mangled from the transformed parameter list, and a
//! call links to that one. This module recovers the pairing from the serialized IR itself: the
//! compiled declaration of a metadata function is the one IR function of its package and name
//! whose receiver, context and value parameter types are the declaration's and which takes extra
//! trailing parameters spelled with a leading `$`, which no source identifier is. A function type
//! may have gained parameters of its own in the transformation, so two function types agree when
//! both are function types. A pairing that is not unique is no pairing.

use std::sync::{Arc, OnceLock};

use crate::fx_hash::HashMap;
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::semantic_types::annotation_classifier;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrExprId, KlibIrExprKind, KlibIrFunction, KlibIrNullability,
    KlibIrType, KlibIrTypeArgument, KlibIrTypeId, KlibIrVariance,
};
use crate::metadata::klib_ir::{
    KlibIrConstant, KlibIrModuleTrees, KlibIrSignature, KlibIrSymbolKind,
};
use crate::metadata::semantic::{KotlinFunction, KotlinType};
use crate::types::Ty;

/// The identity a function's library serialized it under, and the parameters its compiled entry
/// takes after the function's source parameters.
pub(super) struct CompiledEntry {
    pub(super) signature: KlibPublicIdSignature,
    pub(super) synthetic_parameters: Box<[Ty]>,
    /// The applier scheme the plugin recorded on the compiled function.
    pub(super) target_scheme: Option<Box<str>>,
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

    /// The identity `declaration` is serialized under, given `signature`, the one its metadata
    /// mangles to. A function the IR declares under `signature` itself takes none of a plugin's
    /// parameters; one it does not declare is paired with the IR function of its package and name
    /// that takes extra trailing parameters and mangles, with them, to its own signature.
    pub(super) fn resolve(
        &self,
        declaration: &KotlinFunction,
        signature: KlibPublicIdSignature,
    ) -> CompiledEntry {
        let plain = |signature| CompiledEntry {
            signature,
            synthetic_parameters: Box::default(),
            target_scheme: None,
        };
        let Some(library) = &self.library else {
            return plain(signature);
        };
        if library
            .trees
            .function(&KlibIrSignature::Public(signature.clone()))
            .is_some()
        {
            return plain(signature);
        }
        let key = (
            signature.package().segments().into(),
            signature.declaration().segments().into(),
        );
        let mut paired = library
            .by_path()
            .get(&key)
            .into_iter()
            .flatten()
            .filter_map(|candidate| library.entry(declaration, candidate));
        match (paired.next(), paired.next()) {
            (Some(entry), None) => entry,
            _ => plain(signature),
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

    /// `candidate` as the compiled entry of `declaration`: the same function with the same
    /// receiver, context and value parameter types, followed by appended `$` parameters.
    fn entry(
        &self,
        declaration: &KotlinFunction,
        candidate: &KlibPublicIdSignature,
    ) -> Option<CompiledEntry> {
        let (arena, function) = self
            .trees
            .function(&KlibIrSignature::Public(candidate.clone()))?;
        if function.constructor
            || function.name != declaration.name
            || function.context_parameters.len() != declaration.context_count
            || function.extension_receiver.is_some() != declaration.receiver.is_some()
        {
            return None;
        }
        let (contexts, values) = declaration.params.split_at(declaration.context_count);
        let (own, appended) = function.regular_parameters.split_at_checked(values.len())?;
        if appended.is_empty()
            || !appended
                .iter()
                .all(|parameter| parameter.name.starts_with('$'))
        {
            return None;
        }
        let declared = declaration
            .receiver
            .iter()
            .zip(function.extension_receiver.iter())
            .chain(contexts.iter().zip(&function.context_parameters))
            .chain(values.iter().zip(own));
        for (meta, parameter) in declared {
            // A vararg parameter keeps its array type on both sides.
            if !agrees(meta, arena, parameter.ty) {
                return None;
            }
        }
        let synthetic_parameters = appended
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
        Some(CompiledEntry {
            signature: candidate.clone(),
            synthetic_parameters,
            target_scheme: target_scheme(arena, function),
        })
    }
}

/// Whether the metadata type `meta` and the serialized type `id` are one declared type.
fn agrees(meta: &KotlinType, arena: &KlibIrArena, id: KlibIrTypeId) -> bool {
    let KlibIrType::Simple {
        classifier,
        nullability,
        arguments,
        ..
    } = arena.ty(id)
    else {
        return false;
    };
    let nullable = *nullability == KlibIrNullability::MarkedNullable;
    match (meta, classifier.kind) {
        (KotlinType::Param { nullable: meta, .. }, KlibIrSymbolKind::TypeParameter) => {
            *meta == nullable
        }
        (
            KotlinType::Class {
                internal,
                args,
                nullable: meta_nullable,
                ..
            },
            KlibIrSymbolKind::Class,
        ) => {
            let KlibIrSignature::Public(class) = &classifier.signature else {
                return false;
            };
            let package = class.package().segments().join("/");
            let path = class.declaration().segments().join(".");
            let named = if package.is_empty() {
                path
            } else {
                format!("{package}/{path}")
            };
            // The transformation widens a function type's parameters, and the nullability of
            // one a default value is declared for.
            if is_function_class(internal) && is_function_class(&named) {
                return function_agrees(internal, args, &named, arena, arguments);
            }
            *meta_nullable == nullable
                && *internal == named
                && args.len() == arguments.len()
                && args
                    .iter()
                    .zip(arguments)
                    .all(|(meta, argument)| argument_agrees(meta, arena, argument))
        }
        _ => false,
    }
}

/// Whether the serialized function type `arguments` is the metadata function type `args` after the
/// transformation: the declared parameters lead, some parameters the transformation added follow
/// them, and the result is the declared one. Two callbacks of different shapes therefore stay
/// apart. A suspend function type is spelled differently by metadata and IR, so it is compared by
/// its class alone.
fn function_agrees(
    internal: &str,
    args: &[KotlinType],
    named: &str,
    arena: &KlibIrArena,
    arguments: &[KlibIrTypeArgument],
) -> bool {
    let suspend = |name: &str| name.starts_with("kotlin/coroutines/SuspendFunction");
    if suspend(internal) || suspend(named) {
        return suspend(internal) == suspend(named);
    }
    let ([declared @ .., result], [.., serialized_result]) = (args, arguments) else {
        return false;
    };
    let Some(extras) = arguments.len().checked_sub(args.len()) else {
        return false;
    };
    let (leading, rest) = arguments.split_at(declared.len());
    let added = &rest[..extras];
    declared
        .iter()
        .zip(leading)
        .all(|(meta, argument)| argument_agrees(meta, arena, argument))
        && (extras == 0 || added_slots(arena, added))
        && argument_agrees(result, arena, serialized_result)
}

/// Whether `added` is what the transformation puts before a function type's result: one slot
/// (the composer, a class other than `Int`) followed by the non-null `Int` words of change flags. Requiring that shape
/// keeps a declared parameter from being read as an added one.
fn added_slots(arena: &KlibIrArena, added: &[KlibIrTypeArgument]) -> bool {
    let simple = |argument: &KlibIrTypeArgument| match argument {
        KlibIrTypeArgument::Type {
            variance: KlibIrVariance::Invariant,
            ty,
        } => match arena.ty(*ty) {
            KlibIrType::Simple {
                classifier,
                nullability,
                ..
            } => Some((
                classifier,
                *nullability == KlibIrNullability::MarkedNullable,
            )),
            _ => None,
        },
        _ => None,
    };
    let [first, words @ ..] = added else {
        return false;
    };
    !words.is_empty()
        && simple(first).is_some()
        && words.iter().all(|word| {
            simple(word).is_some_and(|(classifier, nullable)| {
                !nullable
                    && matches!(&classifier.signature, KlibIrSignature::Public(class)
                        if class.package().segments().join("/") == "kotlin"
                            && class.declaration().segments().join(".") == "Int")
            })
        })
}

fn argument_agrees(meta: &KotlinType, arena: &KlibIrArena, argument: &KlibIrTypeArgument) -> bool {
    match (meta, argument) {
        (KotlinType::Star, KlibIrTypeArgument::Star) => true,
        (
            KotlinType::InProjection(inner),
            KlibIrTypeArgument::Type {
                variance: KlibIrVariance::In,
                ty,
            },
        )
        | (
            KotlinType::OutProjection(inner),
            KlibIrTypeArgument::Type {
                variance: KlibIrVariance::Out,
                ty,
            },
        ) => agrees(inner, arena, *ty),
        (
            _,
            KlibIrTypeArgument::Type {
                variance: KlibIrVariance::Invariant,
                ty,
            },
        ) => agrees(meta, arena, *ty),
        _ => false,
    }
}

/// A `FunctionN` or `SuspendFunctionN` class, which a transformation may widen.
fn is_function_class(internal: &str) -> bool {
    internal.starts_with("kotlin/Function")
        || internal.starts_with("kotlin/coroutines/SuspendFunction")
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
