//! Which `@Metadata` function a JVM method realizes.
//!
//! kotlinc omits a function's `method_signature` when the descriptor is the default it computes, so
//! a reader pairs each metadata function with its method by aligning the metadata parameter types
//! with the descriptor. A type parameter aligns as the bound it erases to, found among the
//! function's own type parameters and those of its enclosing classifiers.

use super::value_class_erasure::{
    meta_descriptor_position, meta_param_exact, metadata_carrier_matches, metadata_parameter_class,
    metadata_value_class_bound_carrier, MetadataFormals,
};
use super::{meta_param_compat, ClassMeta};
use crate::types::{type_name, Ty, TyKind, TypeName};

/// Whether metadata callable `c` corresponds to a JVM method with these descriptor parameter types. An
/// EXTENSION's receiver — a separate attribute, emitted as the leading JVM parameter — must match, then
/// the value parameters align in order. Returns `(kept-param end, exact-match count)` — `end` is the count
/// of SOURCE parameters (where the synthetic tail — a `suspend` Continuation, a `$default` mask — begins),
/// and `exact` counts the value params matching by EQUAL erased descriptor (not through the loose
/// type-variable rule), so the caller prefers the most-specific overload (`plusAssign(element: T)` binds
/// the `Object` descriptor, `plusAssign(elements: Iterable)` the `Iterable` one).
pub(super) fn function_parameter_erasure_matches(
    signature: &crate::types::FnSig,
    composable: bool,
    descriptor: Ty,
) -> bool {
    // A suspend function value implements Function(N+1): the additional JVM argument is its
    // Continuation. A receiver is already the first semantic parameter, so it needs no separate
    // adjustment (`suspend R.() -> T` has one semantic parameter and erases to Function2).
    let semantic = signature.params.len() + usize::from(signature.suspend);
    // A composable function value counts its parameters alongside the composer parameter itself
    // (`changedParamCount(parameters, 1)`), so ten parameters need two `$changed` words.
    let expected = if composable {
        semantic + 1 + compose_changed_word_count(semantic, 1)
    } else {
        semantic
    };
    // The descriptor carries the physical interface the semantic function type erases to
    // (`Function22` is the last numbered one; wider function values erase to `FunctionN`, whose
    // `invoke` takes a vararg). The mapping runs forward from the declared signature, so the
    // answer never depends on the interface class being present on the classpath.
    descriptor.non_null().obj_internal()
        == Some(type_name(
            &crate::jvm::names::function_interface_internal_name(expected),
        ))
}

/// Descriptor slot of the metadata parameter at `index`, where `parameters()` yields the context
/// parameters first and the value parameters after them. Kotlin signs a context extension
/// `(contexts…, receiver, values…)`, so only parameters PAST the context prefix are pushed along by
/// the receiver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DescriptorShape {
    Direct,
    DefaultBridge,
}

#[derive(Clone, Copy, Debug)]
struct AbiTailContext {
    suspend: bool,
    composable: bool,
    has_defaults: bool,
    source_arity: usize,
}

/// Strip the trailing `kotlin/coroutines/Continuation` slot when a callable is `suspend`.
fn strip_suspend_continuation(suspend: bool, tail: &[Ty]) -> Option<&[Ty]> {
    if !suspend {
        return Some(tail);
    }
    let (continuation, rest) = tail.split_first()?;
    continuation
        .obj_internal()
        .is_some_and(|name| name.matches("kotlin/coroutines/Continuation"))
        .then_some(rest)
}

/// Number of `$changed` `Int` words Compose appends for `parameters` value slots plus
/// `extra_slots` (`1` for the `$composer` slot of a `@Composable` function value, `0` for a
/// top-level `@Composable` function).
fn compose_changed_word_count(parameters: usize, extra_slots: usize) -> usize {
    (parameters + extra_slots).div_ceil(10).max(1)
}

/// Validate a `$default` bridge's synthetic ABI tail (`[Continuation], mask0..maskK, marker`)
/// and return its bitmask word count `ceil(source_arity / 32).max(1)`.
pub(in crate::jvm) fn default_bridge_mask_count(
    suspend: bool,
    source_arity: usize,
    tail: &[Ty],
) -> Option<usize> {
    let rest = strip_suspend_continuation(suspend, tail)?;
    let mask_count = source_arity.div_ceil(32).max(1);
    (rest.len() == mask_count + 1
        && rest[..mask_count].iter().all(|ty| *ty == Ty::Int)
        && rest[mask_count].is_reference())
    .then_some(mask_count)
}

/// Whether the descriptor suffix past a callable's aligned source parameters is a valid ABI tail
/// (`Continuation` for `suspend`, `(Composer, $changed..., [$default...])` for `@Composable`, or
/// bitmasks + marker for a `$default` bridge). Any extra ordinary parameter disqualifies a shorter
/// overload so a `@JvmOverloads` wrapper cannot hijack a sibling declaration's metadata.
fn is_valid_abi_tail(ctx: AbiTailContext, tail: &[Ty], shape: DescriptorShape) -> bool {
    match shape {
        DescriptorShape::DefaultBridge => {
            default_bridge_mask_count(ctx.suspend, ctx.source_arity, tail).is_some()
        }
        DescriptorShape::Direct => {
            let Some(rest) = strip_suspend_continuation(ctx.suspend, tail) else {
                return false;
            };
            if rest.is_empty() {
                return true;
            }
            if !ctx.composable {
                return false;
            }
            let Some((composer, words)) = rest.split_first() else {
                return false;
            };
            if !composer
                .obj_internal()
                .is_some_and(|name| name.matches("androidx/compose/runtime/Composer"))
            {
                return false;
            }
            let changed_words = compose_changed_word_count(ctx.source_arity, 0);
            let default_words = if ctx.has_defaults {
                ctx.source_arity.div_ceil(31).max(1)
            } else {
                0
            };
            words.len() == changed_words + default_words && words.iter().all(|ty| *ty == Ty::Int)
        }
    }
}

/// JVM carrier of a metadata type parameter whose class bound is a value class.
///
/// The signature parameter stays the type parameter, so it has no classifier of its own. A value-class
/// class bound (`UInt` ahead of `Comparable<UInt>`) is what the descriptor erases to. Any other bound
/// keeps the ordinary reference alignment.
fn meta_callable_aligns(
    f: &crate::jvm::metadata::MetaFn,
    enclosing: &[crate::jvm::metadata::ScopedTypeParameter],
    desc_params: &[Ty],
    shape: DescriptorShape,
    value_underlying: &dyn Fn(TypeName) -> Option<Ty>,
    is_interface: &dyn Fn(TypeName) -> bool,
) -> Option<(usize, usize)> {
    let extension = f.is_extension();
    let context_count = f.context_count();
    // Context parameters LEAD the JVM descriptor, ahead of the extension receiver; metadata keeps
    // them out of `value_parameter` (field 13 instead), so the aligned descriptor span is
    // context + receiver + value params and the two groups are not contiguous.
    let end = usize::from(extension) + context_count + f.value_params.len();
    if end > desc_params.len() {
        return None;
    }
    let composable = f
        .annotations
        .iter()
        .any(|annotation| annotation.matches(crate::jvm::metadata::COMPOSABLE_ANNOTATION));
    let has_defaults = f
        .value_params
        .iter()
        .any(|parameter| parameter.has_default());
    if !is_valid_abi_tail(
        AbiTailContext {
            suspend: f.is_suspend(),
            composable,
            has_defaults,
            source_arity: end,
        },
        &desc_params[end..],
        shape,
    ) {
        return None;
    }
    let aligned =
        |index: usize| &desc_params[meta_descriptor_position(index, context_count, extension)];
    let receiver_ok = !extension || {
        let receiver = &desc_params[context_count];
        match f.receiver_class {
            Some(rc) => meta_param_compat(Some(rc), false, receiver, value_underlying),
            None => receiver.is_reference(),
        }
    };
    if !receiver_ok
        || !f
            .parameters()
            .enumerate()
            .map(|(index, m)| ((index, m), aligned(index)))
            .all(|((index, m), d)| {
                let signature_parameter = f
                    .generic_sig
                    .as_ref()
                    .and_then(|signature| signature.params.get(index))
                    .copied();
                if let Some(TyKind::Fun(signature)) =
                    signature_parameter.map(|ty| ty.non_null().kind())
                {
                    return function_parameter_erasure_matches(signature, m.composable_fun(), *d);
                }
                if let Some(carrier) = signature_parameter
                    .zip(f.generic_sig.as_ref())
                    .filter(|(parameter, _)| parameter.non_null().is_ty_param())
                    .and_then(|(parameter, signature)| {
                        metadata_value_class_bound_carrier(
                            parameter,
                            MetadataFormals {
                                callable: signature,
                                enclosing,
                            },
                            is_interface,
                            value_underlying,
                        )
                    })
                {
                    return metadata_carrier_matches(carrier, d, false, value_underlying);
                }
                let class =
                    metadata_parameter_class(signature_parameter, f, enclosing, is_interface);
                if class.is_none()
                    && signature_parameter
                        .is_some_and(|parameter| parameter.non_null().is_ty_param())
                {
                    // A type parameter no declaration in scope declares has no erasure to pair.
                    return false;
                }
                meta_param_compat(class.or(m.ty), m.nullable(), d, value_underlying)
            })
    {
        return None;
    }
    let exact = f
        .parameters()
        .enumerate()
        .map(|(index, m)| ((index, m), aligned(index)))
        .filter(|((index, m), d)| {
            let signature_parameter = f
                .generic_sig
                .as_ref()
                .and_then(|signature| signature.params.get(*index))
                .copied();
            if let Some(TyKind::Fun(signature)) = signature_parameter.map(|ty| ty.non_null().kind())
            {
                return function_parameter_erasure_matches(signature, m.composable_fun(), **d);
            }
            if let Some(carrier) = signature_parameter
                .zip(f.generic_sig.as_ref())
                .filter(|(parameter, _)| parameter.non_null().is_ty_param())
                .and_then(|(parameter, signature)| {
                    metadata_value_class_bound_carrier(
                        parameter,
                        MetadataFormals {
                            callable: signature,
                            enclosing,
                        },
                        is_interface,
                        value_underlying,
                    )
                })
            {
                return metadata_carrier_matches(carrier, d, true, value_underlying);
            }
            let class =
                metadata_parameter_class(signature_parameter, f, enclosing, is_interface).or(m.ty);
            meta_param_exact(class, m.nullable(), d, value_underlying)
        })
        .count();
    Some((end, exact))
}

/// Pick the metadata function whose signature corresponds to the JVM method with `desc_params`, returning
/// `(kept-param end, index into `meta.fns`)`. Disambiguates OVERLOADS sharing a JVM name
/// (`any()` vs `any(predicate)`, `IntArray.any` vs `CharArray.any`) by receiver + value-parameter match,
/// preferring the longest alignment.
pub(super) fn aligned_meta_index(
    meta: &ClassMeta,
    fn_name: &str,
    desc_params: &[Ty],
    desc_ret: &Ty,
    shape: DescriptorShape,
    value_underlying: &dyn Fn(TypeName) -> Option<Ty>,
    is_interface: &dyn Fn(TypeName) -> bool,
) -> Option<(usize, usize)> {
    meta.fns_named(fn_name)
        .filter_map(|i| {
            let f = meta.fn_at(i as usize);
            let alignment = meta_callable_aligns(
                f,
                &meta.enclosing_formals,
                desc_params,
                shape,
                value_underlying,
                is_interface,
            );
            crate::trace_compiler!(
                "resolve",
                "metadata alignment {fn_name} desc={desc_params:?} candidate_value_classes={:?} candidate_signature={:?} alignment={alignment:?}",
                f.value_params.iter().map(|parameter| parameter.ty).collect::<Vec<_>>(),
                f.generic_sig.as_ref().map(|signature| &signature.params),
            );
            let (end, exact) = alignment?;
            // A return that is a type parameter has no class of its own: it erases to the bound it is
            // declared with, as a parameter does. Without that, two overloads that differ only in
            // such a return (`fun <T : Any> f(s: S<T>, init: () -> T): T` beside
            // `fun <T> f(s: S<T>, init: () -> M<T>): M<T>`) tie on the shared descriptor parameters,
            // and the later one claims the `Object`-returning method, taking its names and defaults.
            let ret_class = f.ret_class.or_else(|| {
                metadata_parameter_class(
                    f.generic_sig.as_ref().map(|signature| signature.ret),
                    f,
                    &meta.enclosing_formals,
                    is_interface,
                )
            });
            let ret_match = ret_class.is_some_and(|class| {
                meta_param_compat(Some(class), f.ret_nullable(), desc_ret, value_underlying)
            });
            // Compatibility is loose (a declared `MutableBox` is compatible with an `Object`
            // descriptor), so the overload whose erased return IS the descriptor's wins a tie.
            let ret_exact = meta_param_exact(ret_class, f.ret_nullable(), desc_ret, value_underlying);
            Some((end, exact, ret_exact, ret_match, i))
        })
        .max_by_key(|(end, exact, ret_exact, ret_match, _)| (*end, *exact, *ret_exact, *ret_match))
        .map(|(end, _, _, _, i)| (end, i as usize))
}

pub(super) fn aligned_meta_callable<'a>(
    meta: &'a ClassMeta,
    fn_name: &str,
    desc_params: &[Ty],
    desc_ret: &Ty,
    shape: DescriptorShape,
    value_underlying: &dyn Fn(TypeName) -> Option<Ty>,
    is_interface: &dyn Fn(TypeName) -> bool,
) -> Option<(usize, &'a crate::jvm::metadata::MetaFn)> {
    aligned_meta_index(
        meta,
        fn_name,
        desc_params,
        desc_ret,
        shape,
        value_underlying,
        is_interface,
    )
    .map(|(end, i)| (end, meta.fn_at(i)))
}

#[cfg(test)]
mod tests {
    use super::function_parameter_erasure_matches;
    use crate::types::{Ty, TyKind};

    /// The erased `FunctionN` value of a function type with `arguments` parameters.
    fn erased(arguments: usize) -> Ty {
        Ty::obj(&crate::jvm::names::function_interface_internal_name(
            arguments,
        ))
    }

    fn matches(parameters: usize, composable: bool, erased_arguments: usize) -> bool {
        let TyKind::Fun(signature) = Ty::fun(vec![Ty::Int; parameters], Ty::Unit).kind() else {
            unreachable!()
        };
        function_parameter_erasure_matches(signature, composable, erased(erased_arguments))
    }

    #[test]
    fn suspend_receiver_function_metadata_matches_its_function_interface_erasure() {
        let TyKind::Fun(metadata) = Ty::fun_with_shape(
            vec![Ty::obj("kotlin/sequences/SequenceScope")],
            Ty::Unit,
            0,
            true,
            true,
        )
        .kind() else {
            unreachable!()
        };

        assert!(function_parameter_erasure_matches(
            metadata,
            false,
            erased(2),
        ));
    }

    /// Each row is the `Function` kotlinc 2.4.21's Compose plugin erases `@Composable (Int × n) ->
    /// Unit` to: `n` parameters, the composer, and one changed word per ten slots of the
    /// parameters and the composer.
    #[test]
    fn composable_function_metadata_matches_the_producers_erasure() {
        for (parameters, erased_arguments) in [
            (0, 2),
            (1, 3),
            (8, 10),
            (9, 11),
            (10, 13),
            (11, 14),
            (18, 21),
            (19, 22),
            (20, 24),
        ] {
            assert!(
                matches(parameters, true, erased_arguments),
                "{parameters} parameters erase to Function{erased_arguments}"
            );
            // Neither a neighbouring width nor the plain function value of the same parameters
            // is the composable erasure. Past `Function22` every width is `FunctionN`, so only
            // the widest class below it is a wrong width there.
            assert!(
                !matches(parameters, true, (erased_arguments - 1).min(22)) || erased_arguments > 23
            );
            assert!(!matches(parameters, true, erased_arguments + 1) || erased_arguments > 22);
            assert!(!matches(parameters, false, erased_arguments));
        }
    }

    /// A receiver counts as one of the parameters: `@Composable Int.(Int × n) -> Unit` is
    /// `Function11`, `Function13` and `Function14` for `n` of 8, 9 and 10.
    #[test]
    fn composable_receiver_function_counts_its_receiver_slot() {
        let TyKind::Fun(receiver) =
            Ty::fun_with_shape(vec![Ty::Int; 10], Ty::Unit, 0, true, false).kind()
        else {
            unreachable!()
        };

        assert!(function_parameter_erasure_matches(
            receiver,
            true,
            erased(13),
        ));
        assert!(!function_parameter_erasure_matches(
            receiver,
            true,
            erased(12),
        ));
    }

    /// The stdlib's builtins and the `kotlin.StandardKt` facade without any
    /// `kotlin/jvm/functions` class, as the compiler's test runtime ships them.
    fn classpath_without_function_interfaces() -> Option<std::path::PathBuf> {
        let jar = crate::toolchain::stdlib_jar()?;
        let directory =
            crate::jvm::classpath::test_support::test_temp_dir("no-function-interfaces");
        let mut archive = zip::ZipArchive::new(std::fs::File::open(jar).ok()?).ok()?;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).ok()?;
            let name = entry.name().ok()?.into_owned();
            let wanted = name.ends_with(".kotlin_builtins")
                || (name.starts_with("kotlin/StandardKt") && name.ends_with(".class"));
            if !wanted {
                continue;
            }
            let target = directory.join(&name);
            std::fs::create_dir_all(target.parent()?).ok()?;
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut bytes).ok()?;
            std::fs::write(target, bytes).ok()?;
        }
        Some(directory)
    }

    #[test]
    fn an_inline_only_function_keeps_its_declared_visibility_without_function_interfaces() {
        use crate::libraries::Callables;
        use crate::symbol_source::{SymbolNamespace, SymbolSource};
        use crate::types::{type_name, Visibility};
        let Some(directory) = classpath_without_function_interfaces() else {
            return;
        };
        let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![directory]));
        let libraries = crate::jvm::jvm_libraries::JvmLibraries::new(classpath).expect("provider");
        let symbols = libraries.symbols(SymbolNamespace::Package(type_name("kotlin")), "run");
        let visibilities: Vec<Visibility> = match &symbols.callables {
            Callables::Functions(_) | Callables::Both { .. } => symbols
                .callables
                .functions()
                .iter()
                .map(|function| function.visibility)
                .collect(),
            _ => Vec::new(),
        };
        assert_eq!(
            visibilities,
            vec![Visibility::Public; 2],
            "run(block) and T.run(block) are public in Kotlin; no private JVM method stands in for either"
        );
    }

    #[test]
    fn abi_tail_validation_enforces_exact_shape_for_direct_suspend_composable_and_default() {
        use super::{
            default_bridge_mask_count, is_valid_abi_tail, AbiTailContext, DescriptorShape,
        };

        let continuation = Ty::obj("kotlin/coroutines/Continuation");
        let composer = Ty::obj("androidx/compose/runtime/Composer");
        let marker = Ty::obj("java/lang/Object");
        let plain = |source_arity| AbiTailContext {
            suspend: false,
            composable: false,
            has_defaults: false,
            source_arity,
        };
        let suspend = |source_arity| AbiTailContext {
            suspend: true,
            composable: false,
            has_defaults: false,
            source_arity,
        };
        let composable = |source_arity, has_defaults| AbiTailContext {
            suspend: false,
            composable: true,
            has_defaults,
            source_arity,
        };

        assert!(is_valid_abi_tail(plain(1), &[], DescriptorShape::Direct));
        assert!(
            !is_valid_abi_tail(plain(1), &[Ty::Int], DescriptorShape::Direct),
            "ordinary trailing JVM parameters must not match a shorter direct overload"
        );
        assert!(
            !is_valid_abi_tail(plain(1), &[composer, Ty::Int], DescriptorShape::Direct),
            "a non-composable declaration must not align to a Composer tail"
        );

        assert!(is_valid_abi_tail(
            composable(1, false),
            &[composer, Ty::Int],
            DescriptorShape::Direct
        ));
        assert!(is_valid_abi_tail(
            composable(10, false),
            &[composer, Ty::Int],
            DescriptorShape::Direct
        ));
        assert!(is_valid_abi_tail(
            composable(11, false),
            &[composer, Ty::Int, Ty::Int],
            DescriptorShape::Direct
        ));
        assert!(!is_valid_abi_tail(
            composable(1, false),
            &[composer, Ty::Int, Ty::Int],
            DescriptorShape::Direct
        ));
        assert!(is_valid_abi_tail(
            composable(10, true),
            &[composer, Ty::Int, Ty::Int],
            DescriptorShape::Direct
        ));
        assert!(is_valid_abi_tail(
            composable(32, true),
            &[
                composer,
                Ty::Int,
                Ty::Int,
                Ty::Int,
                Ty::Int,
                Ty::Int,
                Ty::Int
            ],
            DescriptorShape::Direct
        ));
        assert!(
            !is_valid_abi_tail(composable(1, false), &[composer], DescriptorShape::Direct),
            "composable ABI tail requires exact $changed/$default int words"
        );

        assert!(is_valid_abi_tail(
            suspend(1),
            &[continuation],
            DescriptorShape::Direct
        ));
        assert!(!is_valid_abi_tail(suspend(1), &[], DescriptorShape::Direct));
        assert!(!is_valid_abi_tail(
            suspend(1),
            &[Ty::Int],
            DescriptorShape::Direct
        ));

        assert_eq!(
            default_bridge_mask_count(false, 4, &[Ty::Int, marker]),
            Some(1)
        );
        assert_eq!(
            default_bridge_mask_count(true, 4, &[continuation, Ty::Int, marker]),
            Some(1)
        );
        assert_eq!(
            default_bridge_mask_count(false, 33, &[Ty::Int, Ty::Int, marker]),
            Some(2)
        );
        assert!(is_valid_abi_tail(
            plain(4),
            &[Ty::Int, marker],
            DescriptorShape::DefaultBridge
        ));
        assert!(is_valid_abi_tail(
            plain(32),
            &[Ty::Int, marker],
            DescriptorShape::DefaultBridge
        ));
        assert!(is_valid_abi_tail(
            plain(33),
            &[Ty::Int, Ty::Int, marker],
            DescriptorShape::DefaultBridge
        ));
        assert!(!is_valid_abi_tail(
            plain(33),
            &[Ty::Int, marker],
            DescriptorShape::DefaultBridge
        ));
        assert!(!is_valid_abi_tail(
            plain(4),
            &[Ty::Int, Ty::Int],
            DescriptorShape::DefaultBridge
        ));

        assert!(is_valid_abi_tail(
            suspend(4),
            &[continuation, Ty::Int, marker],
            DescriptorShape::DefaultBridge
        ));
        assert!(!is_valid_abi_tail(
            suspend(4),
            &[Ty::Int, marker],
            DescriptorShape::DefaultBridge
        ));
    }
}
