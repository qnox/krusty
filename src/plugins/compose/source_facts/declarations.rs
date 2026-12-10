//! The composable functions of a file the pass transforms, as one shape: a package function, or a
//! member of a top-level class, whose dispatch receiver is the last value kotlinc's `$changed`
//! tracks.

use super::ParameterStability;
use crate::fx_hash::HashSet;
use crate::ir::{FunId, IrFile};
use crate::types::{Ty, TyKind};

/// The class a composable member function is declared in.
pub(super) struct MemberOf {
    /// The class's simple name, which the durable key path and the trace string spell.
    pub(super) simple: String,
    /// The type of the member's dispatch receiver.
    pub(super) receiver: Ty,
}

/// One composable function, whatever declares it.
pub(super) struct Declaration {
    pub(super) function: FunId,
    pub(super) name: String,
    /// The declared value parameters, an extension receiver excluded.
    pub(super) params: Vec<(String, Ty)>,
    pub(super) ret: Ty,
    pub(super) receiver: Option<Ty>,
    /// The span of the signature, starting at its `fun` keyword.
    pub(super) signature_span: crate::diag::Span,
    pub(super) source_order: u32,
    pub(super) context_count: usize,
    /// The vararg parameter's index among `params` and its whole source range.
    pub(super) vararg: Option<(usize, crate::diag::Span)>,
    pub(super) inline: bool,
    pub(super) suspend: bool,
    pub(super) generic: bool,
    /// Set for a member of a class.
    pub(super) member: Option<MemberOf>,
}

impl Declaration {
    pub(super) fn package(declaration: &crate::ir::IrPackageFunction) -> Self {
        Self {
            function: declaration.function,
            name: declaration.name.clone(),
            params: declaration.params.clone(),
            ret: declaration.ret,
            receiver: declaration.receiver,
            signature_span: declaration.signature_span,
            source_order: declaration.source_order,
            context_count: declaration.context_count,
            vararg: declaration.vararg_index.map(|index| {
                let span = declaration
                    .parameter_spans
                    .get(index)
                    .expect("a vararg parameter retains its source range");
                (index, *span)
            }),
            inline: declaration.inline,
            suspend: declaration.suspend,
            generic: !declaration.type_params.is_empty(),
            member: None,
        }
    }

    /// The member `function` of a top-level class, or `None` for a shape the pass does not cover:
    /// one whose class or parameters carry more than the source declared.
    fn member(ir: &IrFile, class: &crate::ir::IrClass, function: FunId) -> Option<Self> {
        let declared = &ir.functions[function as usize];
        let receiver = declared.dispatch_receiver?;
        if ir.extension_receiver_fns.contains(&function) || ir.open_methods.contains(&function) {
            return None;
        }
        let identities = &ir.facts(function).params.as_ref()?.identities;
        let params = declared
            .params
            .iter()
            .zip(identities)
            .map(|(&ty, identity)| Some((identity.source_name.clone()?, ty)))
            .collect::<Option<Vec<_>>>()?;
        let parameters = ir.declared_parameters(function);
        Some(Self {
            function,
            name: ir
                .facts(function)
                .source_name
                .clone()
                .unwrap_or_else(|| declared.name.clone()),
            generic: declared.ret.mentions_type_variable()
                || params.iter().any(|(_, ty)| ty.mentions_type_variable()),
            params,
            ret: declared.ret,
            receiver: None,
            signature_span: ir.facts(function).signature_span?,
            source_order: ir.facts(function).source_order?,
            context_count: parameters.context_count,
            vararg: parameters.vararg.map(|vararg| {
                let spans = ir
                    .facts(function)
                    .parameter_spans
                    .as_deref()
                    .expect("a member function retains its parameters' source ranges");
                (
                    vararg.index,
                    *spans
                        .get(vararg.index)
                        .expect("a vararg parameter retains its source range"),
                )
            }),
            inline: ir.inline_fns.contains(&function),
            suspend: false,
            member: Some(MemberOf {
                simple: class.fq_name.nested_segment_ref().to_string(),
                receiver: Ty::obj_name(receiver),
            }),
        })
    }

    /// The declaration shapes the restart-group transform does not handle yet. `stabilities` is what
    /// kotlinc infers of each tracked value's type, the receiver's first, or why it is not decided.
    pub(super) fn unsupported_shape(
        &self,
        stabilities: &[Result<ParameterStability, &'static str>],
    ) -> Option<&'static str> {
        if self.context_count != 0 {
            Some("a composable function with a context parameter")
        } else if let Some(&Err(what)) = stabilities.iter().find(|stability| stability.is_err()) {
            Some(what)
        } else if self.inline {
            Some("an inline composable function")
        } else if self.suspend {
            Some("a suspend composable function")
        } else if self.generic {
            Some("a generic composable function")
        } else {
            None
        }
    }
}

/// The composable functions of `ir` the pass transforms, in the order it records them: the
/// package functions, then the members of the top-level classes.
pub(super) fn composable_declarations(
    ir: &IrFile,
    composable_functions: &HashSet<FunId>,
) -> Vec<Declaration> {
    let package = ir
        .package_functions
        .iter()
        .filter(|declaration| composable_functions.contains(&declaration.function))
        .map(Declaration::package);
    let members = ir
        .classes
        .iter()
        .filter(|class| plain_top_level_class(class))
        .flat_map(|class| {
            class
                .methods
                .iter()
                .filter(|function| composable_functions.contains(function))
                .filter_map(|&function| Declaration::member(ir, class, function))
        });
    package.chain(members).collect()
}

/// A class the members of which the pass transforms: a source class of the file that is neither
/// nested, local, generic, an object, an interface nor any other special kind.
fn plain_top_level_class(class: &crate::ir::IrClass) -> bool {
    class.is_source_declared
        && !class.is_local_class
        && !class.is_anonymous_object
        && class.fq_name.nested_owner().is_none()
        && class.type_params.is_empty()
        && class.captured_type_params.is_empty()
        && !(class.is_interface
            || class.is_object
            || class.is_enum
            || class.is_enum_entry
            || class.is_annotation
            || class.is_value
            || class.is_inner_class
            || class.is_script
            || class.is_compiler_generated)
}

/// How kotlinc's durable keys and traces name a package function: its source name, that name
/// qualified with the package, and its `signatureString`, which spells a composable function-type
/// parameter as the frontend's type for it, `ComposableFunction<arity>`, whether the function is
/// composable or not.
pub(super) struct FunctionNames {
    pub(super) name: String,
    pub(super) qualified: String,
    pub(super) signature: String,
}

impl FunctionNames {
    /// The names of `declaration`, whose declared parameters' composable arities are `lambdas`.
    pub(super) fn of(
        ir: &IrFile,
        declaration: &Declaration,
        package: &str,
        lambdas: &[Option<u32>],
    ) -> Self {
        let name = ir
            .facts(declaration.function)
            .source_name
            .clone()
            .unwrap_or_else(|| declaration.name.clone());
        let scope = match (package.is_empty(), &declaration.member) {
            (true, None) => String::new(),
            (false, None) => format!("{package}."),
            (true, Some(member)) => format!("{}.", member.simple),
            (false, Some(member)) => format!("{package}.{}.", member.simple),
        };
        let qualified = format!("{scope}{name}");
        let signature = signature_string(
            &name,
            declaration.receiver,
            declaration
                .params
                .iter()
                .map(|&(_, ty)| ty)
                .zip(lambdas.iter().copied()),
            declaration.ret,
        );
        FunctionNames {
            name,
            qualified,
            signature,
        }
    }
}

/// kotlinc's `signatureString` of a function named `name`: its extension receiver ahead of the
/// name, then each value parameter (a composable function type spelled `ComposableFunction<arity>`)
/// and the return type.
pub(super) fn signature_string(
    name: &str,
    receiver: Option<Ty>,
    values: impl Iterator<Item = (Ty, Option<u32>)>,
    ret: Ty,
) -> String {
    format!(
        "{}{name}({}){}",
        receiver
            .map(|receiver| format!("{}.", simple_type_name(receiver)))
            .unwrap_or_default(),
        values
            .map(|(ty, lambda)| match lambda {
                Some(arity) => format!("ComposableFunction{arity}"),
                None => simple_type_name(ty),
            })
            .collect::<Vec<_>>()
            .join(","),
        simple_type_name(ret)
    )
}

/// `IrType.asString()` of a declared type: its classifier's simple name.
pub(super) fn simple_type_name(ty: Ty) -> String {
    match ty.non_null().kind() {
        // A function type is the class kotlinc names by its arity.
        TyKind::Fun(signature) => format!(
            "{}Function{}",
            if signature.suspend { "Suspend" } else { "" },
            signature.params.len()
        ),
        TyKind::Unit => "Unit".to_string(),
        TyKind::Nothing => "Nothing".to_string(),
        TyKind::TyParam(name, _) => name.as_str().to_string(),
        _ => ty
            .kotlin_class_internal()
            .map(|classifier| classifier.nested_segment_ref().to_string())
            .unwrap_or_default(),
    }
}

/// The runtime annotations that change how kotlinc's plugin groups a composable function, or fix
/// the applier its inference would otherwise find.
pub(super) const GROUP_ANNOTATIONS: [(&str, &str); 6] = [
    (
        "androidx/compose/runtime/NonRestartableComposable",
        "a `@NonRestartableComposable` function",
    ),
    (
        "androidx/compose/runtime/NonSkippableComposable",
        "a `@NonSkippableComposable` function",
    ),
    (
        "androidx/compose/runtime/ReadOnlyComposable",
        "a `@ReadOnlyComposable` function",
    ),
    (
        "androidx/compose/runtime/ExplicitGroupsComposable",
        "an `@ExplicitGroupsComposable` function",
    ),
    (
        "androidx/compose/runtime/ComposableTarget",
        "a `@ComposableTarget` function",
    ),
    (
        "androidx/compose/runtime/ComposableOpenTarget",
        "a `@ComposableOpenTarget` function",
    ),
];

/// A runtime annotation on `function` whose grouping the restart-group transform does not apply
/// yet.
pub(super) fn unsupported_group_annotation(ir: &IrFile, function: FunId) -> Option<&'static str> {
    // Most of them are SOURCE-retained, so they are among the function's checked source facts
    // rather than its emitted annotations.
    let retained = ir
        .function_annotations
        .get(&function)
        .into_iter()
        .flat_map(|annotations| annotations.applications().map(|applied| applied.internal));
    let source = ir
        .function_source_annotations
        .get(&function)
        .into_iter()
        .flatten()
        .copied();
    let applied = retained.chain(source).collect::<Vec<_>>();
    GROUP_ANNOTATIONS.iter().find_map(|&(annotation, what)| {
        applied
            .contains(&crate::types::type_name(annotation))
            .then_some(what)
    })
}
