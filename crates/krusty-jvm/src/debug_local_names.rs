//! JVM spelling of backend-neutral common-IR debug-local provenance.

use krusty::ir::{
    ExprId, FunId, IrCatchBinding, IrCatchName, IrDebugLocalProvenance, IrFile, IrInlineLocalRole,
    IrLambdaOrigin,
};

/// Physical JVM names for specialized lambda implementation copies.
///
/// A lambda origin keeps kotlinc's `$lambda$N` spelling. Common IR retains only semantic expansion
/// provenance; the JVM computes the suffix that makes each copied implementation unique.
pub(super) fn lambda_implementation_names(
    ir: &IrFile,
    facade: &str,
    modes: crate::ir_emit::LambdaModes,
    specialized_suspend_classes: &crate::suspend::SpecializedLambdaClasses,
) -> Vec<(u32, String)> {
    let lambda_classes = crate::ir_emit::LambdaClassLookup::Lowering(modes);
    ir.functions
        .iter()
        .enumerate()
        .filter_map(|(index, function)| {
            let id = index as u32;
            if realized_lambda_class_method(ir, id, specialized_suspend_classes) {
                return None;
            }
            let specialization = ir.specialized_functions.get(&id)?;
            let origin = ir.lambda_origins.get(&id);
            let mut name = origin.map_or_else(|| function.name.clone(), lambda_implementation_name);
            let ordinal = crate::ir_emit::lambda_class_names::specialization_ordinal(
                ir,
                id,
                facade,
                lambda_classes,
            )
            .expect("a specialized implementation retains its sibling position");
            let (_, caller) = crate::ir_emit::lambda_class_names::specialization_location(
                ir,
                specialization,
                facade,
                lambda_classes,
            )
            .expect("a specialized implementation retains its JVM caller location");
            name = format!("{name}${caller}${ordinal}");
            Some((id, name))
        })
        .collect()
}

/// Give source lambda implementations their source-owned JVM spellings before lifting reparents
/// them. The lifted-name pass may then qualify those names with the final caller. A later
/// specialization pass must never revisit these source functions and erase that qualification.
pub(crate) fn realize_source_lambda_implementation_names(ir: &mut IrFile) {
    let names = ir
        .lambda_origins
        .iter()
        .filter(|(function, _)| !ir.specialized_functions.contains_key(function))
        .map(|(&function, origin)| (function, lambda_implementation_name(origin)))
        .collect::<Vec<_>>();
    for (function, name) in names {
        ir.functions[function as usize].name = name;
    }
}

/// A lambda already moved onto a concrete class owns an exact target method name (`invoke` or
/// `invokeSuspend`). Only emitter-planned lambdas still need a generated implementation spelling.
fn realized_lambda_class_method(
    ir: &IrFile,
    function: FunId,
    specialized_suspend_classes: &crate::suspend::SpecializedLambdaClasses,
) -> bool {
    specialized_suspend_classes.owns_method(function)
        || ir.classes.iter().any(|class| {
            class
                .lambda
                .as_ref()
                .is_some_and(|lambda| lambda.invoke == function)
        })
}

/// Apply generated-specialization spellings after lambda/suspend realization and lifted naming
/// have fixed each copied implementation's physical caller and final method name.
pub(crate) fn realize_lambda_implementation_names(
    ir: &mut IrFile,
    facade: &str,
    modes: crate::ir_emit::LambdaModes,
    specialized_suspend_classes: &crate::suspend::SpecializedLambdaClasses,
) {
    let names = lambda_implementation_names(ir, facade, modes, specialized_suspend_classes);
    for (function, name) in names {
        ir.functions[function as usize].name = name;
    }
}

pub(super) fn lambda_implementation_name(origin: &IrLambdaOrigin) -> String {
    let enclosing = if origin.implementation_name.is_empty() {
        "_init_"
    } else {
        origin.implementation_name.as_str()
    };
    format!("{enclosing}$lambda${}", origin.implementation_ordinal)
}

/// The name of the inline-depth marker a spliced lambda body opens with.
///
/// kotlinc spells it `$i$a$-<inline callee>-<the lambda's own class>`. The lambda is inlined and no
/// such class is emitted, so this string is the only place the name exists. The class is the one
/// the JVM naming pass realized from the lambda's `class_provenance` (`Kt$f$r$1` for a lambda
/// bound to `val r`, `Kt$f$2` in a suspend function whose continuation takes the first position).
/// `None` when that provenance was never realized: the name is not reconstructed from the owner.
pub(super) fn spliced_lambda_marker_name(
    ir: &IrFile,
    callee: &str,
    implementation: FunId,
) -> Option<String> {
    // A debug-table name is an UNQUALIFIED name (JVMS 4.2.2): `/` is illegal in one, and a class
    // loader rejects the whole class over it. The class contributes its simple name only.
    let class = ir.lambda_class_names.get(&implementation)?.segment_ref();
    (!class.is_empty()).then(|| format!("$i$a$-{callee}-{class}"))
}

/// The debug name of the local `declaration` declares in code emitted into the class `owner`: an
/// inline-depth marker's, or any other local's as [`name`] spells it.
pub(super) fn declared_name(ir: &IrFile, declaration: ExprId) -> Option<String> {
    match ir.debug_local_provenance(declaration) {
        Some(provenance) if provenance.is_inline_marker() => marker_name(ir, declaration),
        _ => name(ir, declaration),
    }
}

/// The realized JVM name of an expanded inline callable's frame (`@JvmName` if written, else the
/// realized IR name including value-class mangling and internal module suffix, falling back to
/// `fallback` when the marker has no local declaration).
fn realized_callee_frame_name<'a>(
    ir: &'a IrFile,
    callee: Option<FunId>,
    fallback: &'a str,
) -> &'a str {
    let Some(function) = callee else {
        return fallback;
    };
    let written = crate::module_calls::applied_jvm_name(ir.function_annotations.get(&function))
        .ok()
        .flatten();
    let realized = ir
        .functions
        .get(function as usize)
        .map(|_| ir.name_before_part_suffix(function))
        .filter(|name| !name.is_empty());
    written.or(realized).unwrap_or(fallback)
}

/// The name of the frame kotlinc 2.5 opens for the adapter of a callable reference to an inline
/// function placed as an inline lambda: `$i$f$<enclosing function>$<target>`, each spelled as a
/// frame marker spells its callee.
pub(super) fn inline_reference_frame_name(
    ir: &IrFile,
    enclosing: FunId,
    target: Option<FunId>,
    source_target: &str,
) -> String {
    format!(
        "$i$f${}${}",
        realized_callee_frame_name(ir, Some(enclosing), ""),
        realized_callee_frame_name(ir, target, source_target),
    )
}

/// The name of an inline-depth marker local, or `None` for any other local and for a lambda
/// marker whose class provenance was never realized.
fn marker_name(ir: &IrFile, declaration: ExprId) -> Option<String> {
    let source_callee = ir.value_names.get(&declaration)?;
    match ir.debug_local_provenance(declaration)? {
        IrDebugLocalProvenance::FunctionFrameMarker { callee } => Some(format!(
            "$i$f${}",
            realized_callee_frame_name(ir, callee, source_callee)
        )),
        IrDebugLocalProvenance::AccessorFrameMarker { accessor } => Some(format!(
            "$i$f${}",
            realized_callee_frame_name(ir, Some(accessor), source_callee)
        )),
        IrDebugLocalProvenance::LambdaFrameMarker {
            callee,
            implementation,
            depth,
            default_entry,
        } => {
            // kotlinc inlines a call that omits arguments through the callee's `$default` entry
            // and names the lambda frames of that expansion after it.
            let base = realized_callee_frame_name(ir, callee, source_callee);
            let callee = if default_entry {
                format!("{base}$default")
            } else {
                base.to_owned()
            };
            let mut name = spliced_lambda_marker_name(ir, &callee, implementation)?;
            for _ in 0..depth {
                name.push_str("$iv");
            }
            Some(name)
        }
        IrDebugLocalProvenance::DestructuredParameterComponent { .. }
        | IrDebugLocalProvenance::InlineValue { .. }
        | IrDebugLocalProvenance::InlineLambdaReceiver { .. }
        | IrDebugLocalProvenance::InlineLambdaParameter { .. }
        | IrDebugLocalProvenance::InlineLambdaContextParameter { .. }
        | IrDebugLocalProvenance::InlineLambdaContinuation { .. }
        | IrDebugLocalProvenance::InlineCallableReferenceParameter { .. }
        | IrDebugLocalProvenance::DeadDefaultBranch
        | IrDebugLocalProvenance::DefaultLambdaBranch
        | IrDebugLocalProvenance::DefaultLambdaParameter { .. } => None,
    }
}

fn value_class_carrier_name() -> String {
    super::parameter_names::local_variable(
        &krusty::ir::IrParameterIdentity::generated(
            krusty::ir::IrGeneratedParameterRole::ValueClassCarrier,
            None,
        ),
        "",
    )
    .expect("a value-class carrier parameter is named")
}

/// Render one source/debug local at the JVM boundary. Common lowering records source spelling,
/// inline depth, and stable lambda identity; only this module owns kotlinc's `$this$`, `$iv`, and
/// receiver-name `_u24` conventions.
pub(super) fn name(ir: &IrFile, declaration: ExprId) -> Option<String> {
    render(
        ir,
        ir.value_names.get(&declaration).map(String::as_str),
        ir.debug_local_provenance(declaration),
    )
}

/// A name as kotlinc spells it inside a debug local: every character other than a letter, a digit
/// or `_` becomes `_u` and its hexadecimal code (`$` is `_u24`, `-` is `_u2d`).
pub(super) fn escaped(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for character in name.chars() {
        if character.is_alphanumeric() || character == '_' {
            escaped.push(character);
        } else {
            escaped.push_str(&format!("_u{:x}", u32::from(character)));
        }
    }
    escaped
}

/// Render a `catch` parameter's debug local. An unused parameter (`catch (_: E)`) takes kotlinc's
/// `<unused var>` (`SpecialNames.UNDERSCORE_FOR_UNUSED_VAR`).
pub(super) fn catch_parameter(ir: &IrFile, binding: &IrCatchBinding) -> Option<String> {
    let source = match &binding.name {
        IrCatchName::Source(name) => name.as_str(),
        IrCatchName::Unused => "<unused var>",
    };
    render(ir, Some(source), binding.provenance)
}

/// Render one debug local from the two facts common IR carries for every binding: the source
/// spelling it was declared with, and its provenance.
///
/// A `catch` parameter is declared by its `IrCatch` rather than by a `Variable` node, so it has no
/// declaration expression the two tables could be keyed by and hands the same facts over directly.
pub(super) fn render(
    ir: &IrFile,
    source: Option<&str>,
    provenance: Option<IrDebugLocalProvenance>,
) -> Option<String> {
    match provenance {
        // kotlinc's inliner renames an expanded value by suffixing the name it already had, one
        // `$iv` per expansion, without mangling it (`a b$iv`, `p$q$iv`, `<unused var>$iv`); only
        // a receiver name built from a callable is mangled for a JVM local.
        Some(IrDebugLocalProvenance::InlineValue {
            role,
            depth,
            callee,
        }) => {
            let value_class_receiver_impl = callee
                .is_some_and(|function| ir.jvm_value_class_receiver_impls.contains(&function));
            let mut rendered = match role {
                // The receiver is spelled by its role, so a use that records no source name for
                // it (a property accessor's) still names it. A value-class member/accessor has
                // already been lowered to a static taking its carrier parameter `arg0`.
                IrInlineLocalRole::DispatchReceiver => {
                    if value_class_receiver_impl {
                        value_class_carrier_name()
                    } else {
                        "this_".to_string()
                    }
                }
                IrInlineLocalRole::Value | IrInlineLocalRole::DefaultedValue => source?.to_owned(),
                // kotlinc spells the expanded callable's own `this` `this_`, and the receiver it
                // extends `$this$<callable>` — the source name is the callable's in the second case
                // and unused in the first.
                IrInlineLocalRole::ExtensionReceiver => format!("$this${}", escaped(source?)),
                // kotlinc inlines the callable's `$default` stub, which names the receiver after it.
                IrInlineLocalRole::DefaultBodyExtensionReceiver => {
                    format!("$this${}", escaped(&format!("{}$default", source?)))
                }
                // A member's `$default` stub is static: it takes the dispatch receiver as `$this`
                // and the receiver it extends as `$receiver` — except on a value class, whose
                // carrier is already `arg0` and whose extension receiver keeps `$this$<callable>`.
                IrInlineLocalRole::DefaultBodyDispatchReceiver => {
                    if value_class_receiver_impl {
                        value_class_carrier_name()
                    } else {
                        "$this".to_string()
                    }
                }
                IrInlineLocalRole::DefaultBodyMemberExtensionReceiver => {
                    if value_class_receiver_impl {
                        format!("$this${}", escaped(source?))
                    } else {
                        "$receiver".to_string()
                    }
                }
            };
            for _ in 0..depth {
                rendered.push_str("$iv");
            }
            Some(rendered)
        }
        Some(IrDebugLocalProvenance::InlineLambdaReceiver { implementation }) => {
            let origin = ir.lambda_origins.get(&implementation)?;
            // kotlinc spells the receiver after the lambda's lifted name.
            let name = ir
                .lifted_names
                .get(&implementation)
                .cloned()
                .unwrap_or_else(|| lambda_implementation_name(origin));
            Some(format!("$this${}", escaped(&name)))
        }
        // A spliced lambda's value parameter keeps its source spelling; only cloning the splice
        // into a further expansion suffixes it, one `$iv` per enclosing expansion.
        Some(
            IrDebugLocalProvenance::InlineLambdaParameter { depth }
            | IrDebugLocalProvenance::DefaultLambdaParameter { depth }
            | IrDebugLocalProvenance::DestructuredParameterComponent { depth },
        ) => {
            let mut rendered = source?.to_owned();
            for _ in 0..depth {
                rendered.push_str("$iv");
            }
            Some(rendered)
        }
        Some(IrDebugLocalProvenance::InlineLambdaContextParameter {
            implementation,
            parameter,
            depth,
        }) => {
            let types = &ir.functions.get(implementation as usize)?.params;
            let mut name =
                super::parameter_names::anonymous_context_local_names(ir, implementation, types)?
                    .get(parameter as usize)?
                    .clone()?;
            for _ in 0..depth {
                name.push_str("$iv");
            }
            Some(name)
        }
        // kotlinc names it as it names every suspend function's continuation parameter.
        Some(IrDebugLocalProvenance::InlineLambdaContinuation { depth }) => {
            let mut rendered = "$completion".to_string();
            for _ in 0..depth {
                rendered.push_str("$iv");
            }
            Some(rendered)
        }
        Some(IrDebugLocalProvenance::InlineCallableReferenceParameter { ordinal }) => Some(
            super::parameter_names::inline_callable_reference_parameter(ordinal),
        ),
        // A marker is named by [`marker_name`], which knows the class it is emitted into.
        Some(
            IrDebugLocalProvenance::DeadDefaultBranch
            | IrDebugLocalProvenance::DefaultLambdaBranch
            | IrDebugLocalProvenance::FunctionFrameMarker { .. }
            | IrDebugLocalProvenance::AccessorFrameMarker { .. }
            | IrDebugLocalProvenance::LambdaFrameMarker { .. },
        ) => None,
        None => source.map(str::to_owned),
    }
}

/// Whether the lambda declares a destructured value parameter, including all-ignored components.
pub(super) fn destructures_parameter(ir: &IrFile, implementation: u32) -> bool {
    ir.function_parameter_identities(implementation)
        .is_some_and(|parameters| {
            parameters
                .iter()
                .any(|parameter| parameter.role == krusty::ir::IrParameterRole::DestructuredValue)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{IrExpr, IrFunction};
    use krusty::types::Ty;

    fn local(ir: &mut IrFile, source_name: &str) -> ExprId {
        let index = declaration_index(ir);
        let declaration = ir.add_expr(IrExpr::Variable {
            index,
            ty: Ty::String,
            init: None,
            named: true,
        });
        ir.value_names.insert(declaration, source_name.to_string());
        declaration
    }

    fn declaration_index(ir: &IrFile) -> u32 {
        u32::try_from(ir.exprs.len()).expect("test expression index")
    }

    #[test]
    fn inline_value_depth_is_jvm_owned_and_keeps_the_spelling() {
        let mut ir = IrFile::default();
        let declaration = local(&mut ir, "cost$raw");
        ir.set_debug_local_provenance(
            declaration,
            IrDebugLocalProvenance::inline_value(IrInlineLocalRole::Value, 2),
        );
        assert_eq!(name(&ir, declaration).as_deref(), Some("cost$raw$iv$iv"));
    }

    #[test]
    fn inline_extension_receiver_uses_the_jvm_receiver_convention() {
        let mut ir = IrFile::default();
        let declaration = local(&mut ir, "map");
        ir.set_debug_local_provenance(
            declaration,
            IrDebugLocalProvenance::inline_value(IrInlineLocalRole::ExtensionReceiver, 1),
        );
        assert_eq!(name(&ir, declaration).as_deref(), Some("$this$map$iv"));
    }

    #[test]
    fn inline_default_body_extension_receiver_is_named_after_the_default_stub() {
        let mut ir = IrFile::default();
        let declaration = local(&mut ir, "inlineFoo2");
        ir.set_debug_local_provenance(
            declaration,
            IrDebugLocalProvenance::inline_value(
                IrInlineLocalRole::DefaultBodyExtensionReceiver,
                1,
            ),
        );
        assert_eq!(
            name(&ir, declaration).as_deref(),
            Some("$this$inlineFoo2_u24default$iv")
        );
    }

    /// The callable's OWN `this` is a different value from the receiver it extends, and kotlinc
    /// spells it differently. A member inline extension binds both, so one spelling cannot serve.
    #[test]
    fn inline_dispatch_receiver_is_spelled_as_the_callables_own_this() {
        let mut ir = IrFile::default();
        let declaration = local(&mut ir, "send");
        ir.set_debug_local_provenance(
            declaration,
            IrDebugLocalProvenance::inline_value(IrInlineLocalRole::DispatchReceiver, 1),
        );
        assert_eq!(name(&ir, declaration).as_deref(), Some("this_$iv"));
    }

    /// A property accessor's expansion records no source name for its dispatch receiver; the role
    /// alone spells it.
    #[test]
    fn inline_dispatch_receiver_needs_no_source_name() {
        let mut ir = IrFile::default();
        let declaration = local(&mut ir, "unused");
        ir.value_names.remove(&declaration);
        ir.set_debug_local_provenance(
            declaration,
            IrDebugLocalProvenance::inline_value(IrInlineLocalRole::DispatchReceiver, 1),
        );
        assert_eq!(name(&ir, declaration).as_deref(), Some("this_$iv"));
    }

    fn lambda(ir: &mut IrFile, class_name: Option<&str>) -> FunId {
        let implementation = ir.add_fun(IrFunction {
            name: "$fir_lambda".into(),
            param_checks: Vec::new(),
            params: vec![Ty::String],
            ret: Ty::Int,
            body: None,
            is_static: true,
            dispatch_receiver: None,
        });
        ir.lambda_origins.insert(
            implementation,
            IrLambdaOrigin {
                identity: 0,
                lexical_owner: None,
                enclosing_name: "findResource".into(),
                binding_name: None,
                ordinal: 0,
                implementation_name: "findResource".into(),
                implementation_ordinal: 0,
                receiver_parameter: None,
                label: None,
                form: krusty::ir::IrLambdaForm::Literal,
                explicit_suspend: false,
                restricted_receiver: false,
                enhanced_result: false,
                result_spelling: Default::default(),
                class_provenance: None,
                deep_copy: false,
            },
        );
        if let Some(class_name) = class_name {
            ir.lambda_class_names
                .insert(implementation, krusty::types::type_name(class_name));
        }
        implementation
    }

    fn marker(ir: &mut IrFile, callee: &str, provenance: IrDebugLocalProvenance) -> ExprId {
        let declaration = local(ir, callee);
        ir.set_debug_local_provenance(declaration, provenance);
        declaration
    }

    /// A marker is a frame boundary rather than a value: it has no source spelling of its own, so
    /// the plain renderer leaves it to [`marker_name`], and that one names nothing else.
    #[test]
    fn only_the_marker_renderer_names_a_marker() {
        let mut ir = IrFile::default();
        let function = marker(
            &mut ir,
            "twice",
            IrDebugLocalProvenance::FunctionFrameMarker { callee: None },
        );
        let value = local(&mut ir, "x");
        assert_eq!(name(&ir, function), None);
        assert_eq!(marker_name(&ir, value), None);
    }

    /// An inline function's marker keeps its spelling however deep the expansion it opens is
    /// cloned; a lambda's gains a frame suffix for each enclosing expansion, as a value's does.
    #[test]
    fn a_function_marker_never_nests_and_a_lambda_marker_does() {
        let mut ir = IrFile::default();
        let implementation = lambda(&mut ir, Some("LpKt$g$1"));
        let function = marker(
            &mut ir,
            "twice",
            IrDebugLocalProvenance::FunctionFrameMarker { callee: None }.nested_inline(),
        );
        let spliced = marker(
            &mut ir,
            "twice",
            IrDebugLocalProvenance::LambdaFrameMarker {
                callee: None,
                implementation,
                depth: 0,
                default_entry: false,
            }
            .nested_inline(),
        );
        assert_eq!(marker_name(&ir, function).as_deref(), Some("$i$f$twice"));
        assert_eq!(
            marker_name(&ir, spliced).as_deref(),
            Some("$i$a$-twice-LpKt$g$1$iv")
        );
    }

    /// A lambda a call supplies to a callee it leaves arguments to the defaults of runs inside the
    /// callee's `$default` entry, which kotlinc names its frame after.
    #[test]
    fn a_lambda_marker_of_a_defaulted_call_names_the_default_entry() {
        let mut ir = IrFile::default();
        let implementation = lambda(&mut ir, Some("LpKt$g$1"));
        let spliced = marker(
            &mut ir,
            "scaled",
            IrDebugLocalProvenance::LambdaFrameMarker {
                callee: None,
                implementation,
                depth: 0,
                default_entry: true,
            },
        );
        assert_eq!(
            marker_name(&ir, spliced).as_deref(),
            Some("$i$a$-scaled$default-LpKt$g$1")
        );
    }

    /// The lambda's class is the naming walk's, realized by the JVM naming pass. A packaged class
    /// contributes only its simple name: a debug-table name may not contain `/`. A lambda whose
    /// provenance was never realized has no name — it is not rebuilt from the owner.
    #[test]
    fn a_spliced_lambda_marker_uses_only_a_realized_class() {
        let mut ir = IrFile::default();
        let named = lambda(&mut ir, Some("lib/Catalog$findResource$r$1"));
        let unnamed = lambda(&mut ir, None);
        assert_eq!(
            spliced_lambda_marker_name(&ir, "firstOrNull", named).as_deref(),
            Some("$i$a$-firstOrNull-Catalog$findResource$r$1")
        );
        assert_eq!(
            spliced_lambda_marker_name(&ir, "firstOrNull", unnamed),
            None
        );
    }

    #[test]
    fn inline_lambda_receiver_uses_the_stable_implementation_origin() {
        let mut ir = IrFile::default();
        let implementation = ir.add_fun(IrFunction {
            name: "$fir_lambda".into(),
            param_checks: Vec::new(),
            params: vec![Ty::String],
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
        });
        ir.lambda_origins.insert(
            implementation,
            IrLambdaOrigin {
                identity: 0,
                lexical_owner: None,
                enclosing_name: "nested".into(),
                binding_name: None,
                ordinal: 0,
                implementation_name: "nested".into(),
                implementation_ordinal: 0,
                receiver_parameter: Some(0),
                label: None,
                form: krusty::ir::IrLambdaForm::Literal,
                explicit_suspend: false,
                restricted_receiver: false,
                enhanced_result: false,
                result_spelling: Default::default(),
                class_provenance: None,
                deep_copy: false,
            },
        );
        let declaration = ir.add_expr(IrExpr::Variable {
            index: 0,
            ty: Ty::String,
            init: None,
            named: true,
        });
        ir.set_debug_local_provenance(
            declaration,
            IrDebugLocalProvenance::InlineLambdaReceiver { implementation },
        );
        assert_eq!(
            name(&ir, declaration).as_deref(),
            Some("$this$nested_u24lambda_u240")
        );
    }

    #[test]
    fn a_realized_suspend_lambda_keeps_its_exact_override_name() {
        let mut ir = IrFile::default();
        let implementation = lambda(&mut ir, None);
        ir.lambda_origins.remove(&implementation);
        ir.specialized_functions.insert(
            implementation,
            krusty::ir::IrSpecializedFunction {
                source: implementation,
                caller_declaration: krusty::fir::DeclarationId::from_raw(0),
                caller: Some(krusty::ir::IrEnclosure::File),
                caller_is_default: false,
                caller_source_name: "box".to_string(),
                inline_callee: krusty::ir::IrInlineCallee::Module(
                    krusty::fir::CallableId::from_raw(0),
                ),
                inline_callee_source_name: "define".to_string(),
                inline_callee_default_entry: false,
                parent: None,
                consumed_inline_capture: false,
            },
        );
        ir.functions[implementation as usize].name = "invokeSuspend".to_string();
        ir.suspend_funs.push(implementation);
        let mut class = krusty::ir::IrClass::synthetic(krusty::types::type_name("LpKt$use$1"));
        class.methods.push(implementation);
        let class = ir.add_class(class);
        let mut specialized_suspend_classes = crate::suspend::SpecializedLambdaClasses::default();
        specialized_suspend_classes.record(implementation, class);

        realize_lambda_implementation_names(
            &mut ir,
            "LpKt",
            crate::ir_emit::LambdaModes::default(),
            &specialized_suspend_classes,
        );

        assert_eq!(ir.functions[implementation as usize].name, "invokeSuspend");
    }

    #[test]
    fn late_specialization_naming_does_not_overwrite_a_lifted_source_name() {
        let mut ir = IrFile::default();
        let implementation = lambda(&mut ir, None);
        ir.functions[implementation as usize].name = "outer$nested$lambda$0".to_string();

        realize_lambda_implementation_names(
            &mut ir,
            "LpKt",
            crate::ir_emit::LambdaModes::default(),
            &crate::suspend::SpecializedLambdaClasses::default(),
        );

        assert_eq!(
            ir.functions[implementation as usize].name,
            "outer$nested$lambda$0"
        );
    }

    #[test]
    fn accessor_frame_marker_uses_realized_jvm_name_unless_jvm_name_is_written() {
        let mut ir = IrFile::default();
        let internal_getter = ir.add_fun(IrFunction {
            name: "getMutableItems$main".into(),
            param_checks: Vec::new(),
            params: Vec::new(),
            ret: Ty::String,
            body: None,
            is_static: false,
            dispatch_receiver: None,
        });
        let internal_marker = marker(
            &mut ir,
            "getMutableItems",
            IrDebugLocalProvenance::AccessorFrameMarker {
                accessor: internal_getter,
            },
        );
        assert_eq!(
            marker_name(&ir, internal_marker).as_deref(),
            Some("$i$f$getMutableItems$main")
        );

        let named_getter = ir.add_fun(IrFunction {
            name: "getMutableItems$main".into(),
            param_checks: Vec::new(),
            params: Vec::new(),
            ret: Ty::String,
            body: None,
            is_static: false,
            dispatch_receiver: None,
        });
        ir.function_annotations.insert(
            named_getter,
            krusty::ir::DeclarationAnnotations::new(vec![krusty::ir::RetainedAnnotation {
                retention: krusty::ir::AnnoRetention::Binary,
                annotation: krusty::ir::AppliedAnnotation {
                    internal: krusty::types::wk::jvm_name(),
                    values: vec![(
                        "name".into(),
                        krusty::ir::AnnoValue::Const(krusty::ir::IrConst::String(
                            "customGet".into(),
                        )),
                    )],
                    written_order: None,
                },
                facts: krusty::types::AnnotationSemanticFacts::default(),
            }]),
        );
        let named_marker = marker(
            &mut ir,
            "getMutableItems",
            IrDebugLocalProvenance::AccessorFrameMarker {
                accessor: named_getter,
            },
        );
        assert_eq!(
            marker_name(&ir, named_marker).as_deref(),
            Some("$i$f$customGet")
        );
    }

    #[test]
    fn value_class_receiver_impl_spells_inlined_receiver_locals_from_callee_provenance() {
        let mut ir = IrFile::default();
        let vc_accessor = 10;
        let ordinary_inline = 11;
        ir.jvm_value_class_receiver_impls.insert(vc_accessor);

        let depth1 = local(&mut ir, "unused");
        ir.value_names.remove(&depth1);
        ir.set_debug_local_provenance(
            depth1,
            IrDebugLocalProvenance::inline_value_for(
                IrInlineLocalRole::DispatchReceiver,
                1,
                vc_accessor,
            ),
        );
        assert_eq!(name(&ir, depth1).as_deref(), Some("arg0$iv"));

        let nested_vc_in_ordinary = local(&mut ir, "unused");
        ir.value_names.remove(&nested_vc_in_ordinary);
        ir.set_debug_local_provenance(
            nested_vc_in_ordinary,
            IrDebugLocalProvenance::inline_value_for(
                IrInlineLocalRole::DispatchReceiver,
                1,
                vc_accessor,
            )
            .nested_inline(),
        );
        assert_eq!(
            name(&ir, nested_vc_in_ordinary).as_deref(),
            Some("arg0$iv$iv")
        );

        let nested_ordinary_in_vc = local(&mut ir, "unused");
        ir.value_names.remove(&nested_ordinary_in_vc);
        ir.set_debug_local_provenance(
            nested_ordinary_in_vc,
            IrDebugLocalProvenance::inline_value_for(
                IrInlineLocalRole::DispatchReceiver,
                1,
                ordinary_inline,
            )
            .nested_inline(),
        );
        assert_eq!(
            name(&ir, nested_ordinary_in_vc).as_deref(),
            Some("this_$iv$iv")
        );

        let vc_default_dispatch = local(&mut ir, "unused");
        ir.value_names.remove(&vc_default_dispatch);
        ir.set_debug_local_provenance(
            vc_default_dispatch,
            IrDebugLocalProvenance::inline_value_for(
                IrInlineLocalRole::DefaultBodyDispatchReceiver,
                1,
                vc_accessor,
            ),
        );
        assert_eq!(name(&ir, vc_default_dispatch).as_deref(), Some("arg0$iv"));

        let ordinary_default_dispatch = local(&mut ir, "unused");
        ir.value_names.remove(&ordinary_default_dispatch);
        ir.set_debug_local_provenance(
            ordinary_default_dispatch,
            IrDebugLocalProvenance::inline_value_for(
                IrInlineLocalRole::DefaultBodyDispatchReceiver,
                1,
                ordinary_inline,
            ),
        );
        assert_eq!(
            name(&ir, ordinary_default_dispatch).as_deref(),
            Some("$this$iv")
        );

        let vc_default_ext = local(&mut ir, "ext");
        ir.set_debug_local_provenance(
            vc_default_ext,
            IrDebugLocalProvenance::inline_value_for(
                IrInlineLocalRole::DefaultBodyMemberExtensionReceiver,
                1,
                vc_accessor,
            ),
        );
        assert_eq!(name(&ir, vc_default_ext).as_deref(), Some("$this$ext$iv"));

        let ordinary_default_ext = local(&mut ir, "ext");
        ir.set_debug_local_provenance(
            ordinary_default_ext,
            IrDebugLocalProvenance::inline_value_for(
                IrInlineLocalRole::DefaultBodyMemberExtensionReceiver,
                1,
                ordinary_inline,
            ),
        );
        assert_eq!(
            name(&ir, ordinary_default_ext).as_deref(),
            Some("$receiver$iv")
        );
    }

    #[test]
    fn inline_frame_markers_follow_realized_jvm_names_when_callee_is_known() {
        let mut ir = IrFile::default();
        let implementation = lambda(&mut ir, Some("MainKt$test$1"));
        let add_fn = |ir: &mut IrFile, name: &str| {
            ir.add_fun(IrFunction {
                name: name.into(),
                param_checks: Vec::new(),
                params: Vec::new(),
                ret: Ty::Int,
                body: None,
                is_static: true,
                dispatch_receiver: None,
            })
        };

        let mangled = add_fn(&mut ir, "withZ-QiIUSjo");
        let defaulted = add_fn(&mut ir, "withDefaultZ-JyhAAKI");
        let member_impl = add_fn(&mut ir, "run-impl");
        let internal_fn = add_fn(&mut ir, "privWork$mymod");
        let jvm_named = add_fn(&mut ir, "srcInline$mymod");
        ir.function_annotations.insert(
            jvm_named,
            krusty::ir::DeclarationAnnotations::new(vec![krusty::ir::RetainedAnnotation {
                retention: krusty::ir::AnnoRetention::Binary,
                annotation: krusty::ir::AppliedAnnotation {
                    internal: krusty::types::wk::jvm_name(),
                    values: vec![(
                        "name".into(),
                        krusty::ir::AnnoValue::Const(krusty::ir::IrConst::String(
                            "renamedInline".into(),
                        )),
                    )],
                    written_order: None,
                },
                facts: krusty::types::AnnotationSemanticFacts::default(),
            }]),
        );

        let fn_marker = |ir: &mut IrFile, src: &str, callee: Option<FunId>| {
            marker(
                ir,
                src,
                IrDebugLocalProvenance::FunctionFrameMarker { callee },
            )
        };
        let lambda_marker =
            |ir: &mut IrFile, src: &str, callee: Option<FunId>, default_entry: bool| {
                marker(
                    ir,
                    src,
                    IrDebugLocalProvenance::LambdaFrameMarker {
                        callee,
                        implementation,
                        depth: 0,
                        default_entry,
                    },
                )
            };

        let f_mangled = fn_marker(&mut ir, "withZ", Some(mangled));
        let l_mangled = lambda_marker(&mut ir, "withZ", Some(mangled), false);
        let l_default = lambda_marker(&mut ir, "withDefaultZ", Some(defaulted), true);
        let f_impl = fn_marker(&mut ir, "run", Some(member_impl));
        let l_impl = lambda_marker(&mut ir, "run", Some(member_impl), false);
        let f_internal = fn_marker(&mut ir, "privWork", Some(internal_fn));
        let l_internal = lambda_marker(&mut ir, "privWork", Some(internal_fn), false);
        let f_jvm = fn_marker(&mut ir, "srcInline", Some(jvm_named));
        let l_jvm = lambda_marker(&mut ir, "srcInline", Some(jvm_named), false);
        let f_foreign = fn_marker(&mut ir, "foreignInline", None);

        assert_eq!(
            marker_name(&ir, f_mangled).as_deref(),
            Some("$i$f$withZ-QiIUSjo")
        );
        assert_eq!(
            marker_name(&ir, l_mangled).as_deref(),
            Some("$i$a$-withZ-QiIUSjo-MainKt$test$1")
        );
        assert_eq!(
            marker_name(&ir, l_default).as_deref(),
            Some("$i$a$-withDefaultZ-JyhAAKI$default-MainKt$test$1")
        );
        assert_eq!(marker_name(&ir, f_impl).as_deref(), Some("$i$f$run-impl"));
        assert_eq!(
            marker_name(&ir, l_impl).as_deref(),
            Some("$i$a$-run-impl-MainKt$test$1")
        );
        assert_eq!(
            marker_name(&ir, f_internal).as_deref(),
            Some("$i$f$privWork$mymod")
        );
        assert_eq!(
            marker_name(&ir, l_internal).as_deref(),
            Some("$i$a$-privWork$mymod-MainKt$test$1")
        );
        assert_eq!(
            marker_name(&ir, f_jvm).as_deref(),
            Some("$i$f$renamedInline")
        );
        assert_eq!(
            marker_name(&ir, l_jvm).as_deref(),
            Some("$i$a$-renamedInline-MainKt$test$1")
        );
        assert_eq!(
            marker_name(&ir, f_foreign).as_deref(),
            Some("$i$f$foreignInline")
        );
    }
}
