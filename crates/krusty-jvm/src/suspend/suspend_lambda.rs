//! kotlinc's `SuspendLambdaLowering`: a suspend lambda compiles to a class of its own, which
//! extends `SuspendLambda`, implements the lambda's `FunctionN` and is its own continuation.
//!
//! The lifted lambda function becomes the class's `invokeSuspend(Object $result)`. Its captured
//! values are the class's final `$name` fields (the captured `this` is `this$0`), which the
//! constructor stores before `SuspendLambda(arity, completion)`. The lambda's own parameters are kept
//! in spill-named fields (`L$0`, `I$0`, …, one counter per normalized kind) that `create` or
//! `invoke` fill on a fresh copy of the lambda. The body reads each back into a local at its top,
//! and the emitter marks each read with `mark(10)`. Only parameters the body reads get a field.
//! The expression that built the lambda value constructs the class with a null completion instead.
//!
//! The state machine is kotlinc's transformer's, in its lambda mode, when the class is written.
//! The lambdas taken so far are the shapes the transformer takes for a named function: every
//! suspension point is a plain call and no inline body is spliced in. The others keep today's
//! lowering, a lifted function with a continuation class of its own, until their steps land.

use super::bytecode_machine::{eligible_points, owned_suspensions, Route, Routed, Subject};
use super::cps::{
    spliced_inline_suspensions, SuspendLambdaCapture, SuspendLambdaClass, SuspendLambdaMachine,
    SuspendLambdaParameters, TransformedMachine,
};
use super::cps_returns::ensure_fallthrough_return;
use super::lambda_placement::recorded_placement;
use super::{append_continuation, box_returns, continuation_ty, int_ty};
use crate::lambda_classes::{site, suspend_site_requires_reification, Site};
use krusty::fx_hash::HashSet;
use krusty::ir::{
    ClassId, ExprId, IrConst, IrCtorArg, IrExpr, IrField, IrFile, IrParameterRole, IrTypeOp,
};
use krusty::types::{type_name, Ty, TyKind, TypeName};

mod captured_copies;
#[cfg(test)]
mod constructor_prefix_tests;

const SUSPEND_LAMBDA: &str = "kotlin/coroutines/jvm/internal/SuspendLambda";
const RESTRICTED_SUSPEND_LAMBDA: &str = "kotlin/coroutines/jvm/internal/RestrictedSuspendLambda";

/// The value a captured field holds.
struct Capture {
    name: String,
    ty: Ty,
    crossinline: bool,
}

/// One of the lambda's own parameters.
struct Parameter {
    ty: Ty,
    /// The local-variable name its read-back takes.
    name: Option<String>,
    /// The name Kotlin metadata records, for a value parameter: neither the receiver nor a
    /// context parameter.
    metadata_name: Option<String>,
    /// The field it is kept in, when the body reads it.
    field: Option<SpillName>,
}

/// A parameter's field: its kind's descriptor, its index within the kind, and whether it is
/// private (a lambda's extension receiver is).
struct SpillName {
    descriptor: String,
    index: usize,
    private: bool,
}

impl SpillName {
    fn field_name(&self) -> String {
        format!("{}${}", &self.descriptor[..1], self.index)
    }
}

/// Route the lifted body of a suspend lambda to kotlinc's transformer, making the lambda a class of
/// its own, when it is one of the shapes the transformer takes.
pub(super) fn route(
    ir: &mut IrFile,
    lambda_values: &HashSet<u32>,
    fid: u32,
    body: ExprId,
    mut route: Route<'_, '_, '_>,
) -> Routed {
    // A function no lambda value names has no class site. Answer that from the file's lambda values
    // rather than walking every emitted root once per suspend function.
    if !lambda_values.contains(&fid) {
        krusty::trace_compiler!("suspend", "suspend lambda fid={fid}: no lambda value");
        return Routed::NotEligible;
    }
    let Some(mut site) = site(ir, fid) else {
        krusty::trace_compiler!("suspend", "suspend lambda fid={fid}: no class site");
        return Routed::NotEligible;
    };
    if builds_unrealized_suspend_lambda(ir, body) {
        krusty::trace_compiler!(
            "suspend",
            "suspend lambda fid={fid}: a nested suspend lambda keeps its lifted function"
        );
        return Routed::NotEligible;
    }
    if eligible_points(ir, fid, body, &route, Subject::SuspendLambda).is_none() {
        return Routed::NotEligible;
    }
    let Some((captures, parameters, member_parameters)) = layout(ir, fid, body, &site) else {
        krusty::trace_compiler!("suspend", "suspend lambda fid={fid}: no field layout");
        return Routed::NotEligible;
    };
    let Some(suspensions) = owned_suspensions(ir, fid, body, &mut route, Subject::SuspendLambda)
    else {
        return Routed::Failed;
    };
    let placed = spliced_inline_suspensions(ir, body, route.suspend_set);
    let unit_return = route.context.orig_rets[fid as usize] == Ty::Unit;
    let specialized = ir.specialized_functions.contains_key(&fid);
    if specialized {
        site.class = super::specialized_lambda_classes::placeholder(route.facade, fid);
    }
    let requires_reification = !specialized && suspend_site_requires_reification(ir, fid, &site);
    let Some(origin) = ir.lambda_origins.get(&fid) else {
        krusty::trace_compiler!("suspend", "suspend lambda fid={fid}: no source form");
        return Routed::Failed;
    };
    let (form, explicit_suspend, enhanced_result) =
        (origin.form, origin.explicit_suspend, origin.enhanced_result);
    let result_spelling = origin.result_spelling.clone();
    let deep_copy = origin.deep_copy;
    let superclass = if origin.restricted_receiver {
        type_name(RESTRICTED_SUSPEND_LAMBDA)
    } else {
        type_name(SUSPEND_LAMBDA)
    };
    let class = declare_class(ir, &site, &captures, &parameters, superclass);
    if requires_reification {
        // kotlinc constructs the declaration's class behind `needClassReification`.
        ir.reified_anonymous_declarations.insert(class);
    }
    let internal = site.class;
    if specialized {
        route.outputs.specialized_lambda_classes.record(fid, class);
    }

    // The body moves into `invokeSuspend`: `this` takes value 0 and `$result` value 1.
    let expressions = krusty::ir::value_namespace_expressions(ir, body);
    // The body belongs to the new class: what it reaches of the enclosing class's private members
    // it reaches from outside.
    for &expression in &expressions {
        ir.expression_owners.insert(expression, internal);
    }
    krusty::ir::shift_value_indices(ir, body, 0, 2);
    let first_parameter = captures.len() as u32 + 2;
    for &expression in &expressions {
        let IrExpr::GetValue(value) = ir.exprs[expression as usize] else {
            continue;
        };
        if (2..first_parameter).contains(&value) {
            let this = ir.add_expr(IrExpr::GetValue(0));
            ir.exprs[expression as usize] = IrExpr::GetField {
                receiver: this,
                class,
                index: value - 2,
            };
        }
    }
    // A shared holder or a `crossinline` capture is read through its own value, not copied.
    let captured_types: Vec<Option<Ty>> = captures
        .iter()
        .enumerate()
        .map(|(index, capture)| {
            let shared = ir
                .shared_capture_parameters
                .contains_key(&(fid, index as u32));
            (!shared && !capture.crossinline).then_some(capture.ty)
        })
        .collect();
    captured_copies::copy_captures_for_inline_expansions(
        ir,
        body,
        class,
        &captured_types,
        first_parameter + parameters.len() as u32,
    );
    // The lambda is its own continuation: `coroutineContext` reads `this`'s context.
    super::intrinsic_probes::bind_own_continuation(
        ir,
        body,
        0,
        route.outputs.intrinsic_probe_continuations,
    );
    let fake_continuations = super::bytecode_machine::fake_continuation_reads(ir, body, false);
    let parameter_reads = read_parameters(ir, class, body, first_parameter, &captures, &parameters);
    for suspension in &suspensions {
        // The lambda is the continuation its suspension points pass on. A point inside a lambda the
        // method inliner places reads it as the continuation that lambda captures.
        let continuation = if placed.contains(&suspension.call) {
            ir.add_expr(IrExpr::CurrentContinuation)
        } else {
            let this = ir.add_expr(IrExpr::GetValue(0));
            // The lambda reaches a `Continuation` slot narrowed to it; a slot the declaration
            // types otherwise takes the lambda as it is.
            let slot =
                super::call_operand_realization::continuation_parameter_type(ir, suspension.call);
            if slot == continuation_ty() {
                ir.add_expr(IrExpr::type_op(IrTypeOp::Cast, this, slot))
            } else {
                this
            }
        };
        if !append_continuation(
            ir,
            suspension.call,
            continuation,
            route.outputs.default_call_operands,
        ) {
            return Routed::Failed;
        }
    }
    if !box_returns(ir, body) {
        return Routed::Failed;
    }
    // kotlinc maps a `Unit` lambda's implicit return to the body's closing `}`.
    ensure_fallthrough_return(ir, fid, body, unit_return);
    adopt_lifted_callables(ir, fid, class);
    become_invoke_suspend(ir, fid, internal);
    enclose_in_invoke_suspend(ir, fid);
    ir.classes[class as usize].methods.push(fid);
    ir.note_class_method(class, fid);

    // The lambda value is a fresh instance with no completion. Its type is the class's: a
    // consumer that needs its `FunctionN` casts it, one that takes `Any` does not.
    // A copy in an enclosing inline-lambda template builds it from that template's captures.
    for node in std::iter::once(site.node).chain(site.template_copies.iter().copied()) {
        let IrExpr::Lambda { captures, .. } = &ir.exprs[node as usize] else {
            unreachable!("a suspend lambda site builds a lambda value");
        };
        let mut arguments = captures.clone();
        arguments.push(ir.add_expr(IrExpr::Const(IrConst::Null)));
        ir.exprs[node as usize] = IrExpr::New {
            internal,
            args: arguments,
            ctor_params: None,
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        };
        ir.set_logical_type(node, Ty::obj_name(internal));
    }

    let mut declared_spill_fields: Vec<(String, usize)> = Vec::new();
    for field in parameters
        .iter()
        .filter_map(|parameter| parameter.field.as_ref())
    {
        match declared_spill_fields
            .iter_mut()
            .find(|(descriptor, _)| *descriptor == field.descriptor)
        {
            Some((_, max)) => *max = (*max).max(field.index),
            None => declared_spill_fields.push((field.descriptor.clone(), field.index)),
        }
    }
    let mut next_field = 1 + captures.len() as u32;
    route.machines.record_suspend_lambda(
        internal,
        SuspendLambdaClass {
            invoke_suspend: fid,
            function_type: site.function_type,
            captures: captures
                .iter()
                .enumerate()
                .map(|(index, capture)| SuspendLambdaCapture {
                    field: index as u32,
                    ty: capture.ty,
                    crossinline: capture.crossinline,
                })
                .collect(),
            member_parameters,
            parameters: parameters
                .iter()
                .map(|parameter| {
                    let field = parameter.field.as_ref().map(|_| {
                        next_field += 1;
                        next_field - 1
                    });
                    (parameter.ty, field)
                })
                .collect(),
            metadata_names: parameters
                .iter()
                .filter_map(|parameter| parameter.metadata_name.clone())
                .collect(),
            type_parameters: ir.lambda_type_parameters(fid).to_vec(),
            form,
            explicit_suspend,
            enhanced_result,
            result_spelling,
            deep_copy,
        },
    );
    route.machines.record_transformed(
        fid,
        TransformedMachine {
            continuation_class: internal.render(),
            suspensions,
            fake_continuations,
            block_continuations: Vec::new(),
            lambda: Some(SuspendLambdaMachine {
                parameter_reads,
                declared_spill_fields,
            }),
        },
    );
    Routed::Taken
}

/// Whether the suspend lambda `fid` takes one of its own parameters as a value class's carrier. The
/// value-class pass lowers a suspend lambda's body for the class kotlinc writes, whose erased
/// `FunctionN.invoke` unboxes the box it receives; an `invokedynamic` over the lifted function would
/// hand it the box instead, so the emitter must not build one.
pub(crate) fn takes_value_class_carrier(ir: &IrFile, fid: u32) -> bool {
    if !ir.suspend_funs.contains(&fid) {
        return false;
    }
    let Some(&own_from) = ir.lambda_own_params_from.get(&fid) else {
        return false;
    };
    let Some((_, declared, _)) = ir.vc_declared_sigs.get(&fid) else {
        return false;
    };
    let physical = &ir.functions[fid as usize].params;
    declared
        .iter()
        .zip(physical)
        .skip(own_from as usize)
        .any(|(declared, physical)| {
            declared.non_null().obj_internal().is_some_and(|class| {
                crate::value_classes::is_boxed_value_class(ir, class)
                    && physical.non_null().kotlin_class_internal() != Some(class)
            })
        })
}

/// `fids` with every lambda before the function whose body declares it, and otherwise in their
/// order. An enclosing body is reshaped when its own machine is built, which can copy the lambda
/// node that builds a nested lambda's value; realizing the nested lambda's class first leaves one
/// node to replace, and the enclosing body then builds an ordinary object.
///
/// Also returns every function some lambda value in the file names, the only ones [`route`] can
/// take. Lowering copies or replaces lambda values but never makes one name another function, so
/// the set taken before the first route admits every function a later root walk can find.
pub(super) fn innermost_first(ir: &IrFile, fids: Vec<u32>) -> (Vec<u32>, HashSet<u32>) {
    let lambda_values = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Lambda { impl_fn, .. } => Some(*impl_fn),
            _ => None,
        })
        .collect();
    let mut enclosing = krusty::fx_hash::HashMap::default();
    for (function, declaration) in ir.functions.iter().enumerate() {
        let Some(body) = declaration.body else {
            continue;
        };
        for expression in krusty::ir::value_namespace_expressions(ir, body) {
            if let IrExpr::Lambda { impl_fn, .. } = ir.exprs[expression as usize] {
                enclosing.entry(impl_fn).or_insert(function as u32);
            }
        }
    }
    let depth = |mut fid: u32| {
        let mut depth = 0usize;
        let mut seen = HashSet::default();
        while let Some(&outer) = enclosing.get(&fid) {
            if !seen.insert(outer) {
                break;
            }
            depth += 1;
            fid = outer;
        }
        depth
    };
    let mut ordered = fids;
    ordered.sort_by_key(|&fid| std::cmp::Reverse(depth(fid)));
    (ordered, lambda_values)
}

/// The class's captured values and the lambda's own parameters, when every one of them has the
/// identity its field or local needs, and the parameter identities of the members the class
/// declares over them.
fn layout(
    ir: &IrFile,
    fid: u32,
    body: ExprId,
    site: &Site,
) -> Option<(Vec<Capture>, Vec<Parameter>, SuspendLambdaParameters)> {
    let function = &ir.functions[fid as usize];
    let parameter_info = ir.facts(fid).params.as_ref()?;
    let identities = &parameter_info.identities;
    let own_from = site.captures.len();
    if ir.lambda_own_params_from.get(&fid).copied() != Some(own_from as u32)
        || identities.len() != function.params.len()
    {
        return None;
    }
    let captured_receivers = &parameter_info.captured_receivers;
    let recorded = identities[..own_from].iter().all(|identity| {
        if let Some((owner, parameter)) = identity.constructor_receiver() {
            return crate::capture_names::constructor_receiver(ir, owner, parameter).is_some();
        }
        match identity.role {
            IrParameterRole::CapturedValue { .. } => identity.source_name.is_some(),
            IrParameterRole::CapturedReceiver { ordinal } => {
                (ordinal as usize) < captured_receivers.len()
            }
            _ => false,
        }
    });
    if !recorded {
        return None;
    }
    let member_parameters = SuspendLambdaParameters::new(
        identities[..own_from].to_vec(),
        identities.len() - own_from,
        captured_receivers.clone(),
        crate::lifted_names::lifting_root(ir, fid),
    );
    let mut captures = Vec::with_capacity(own_from);
    for (parameter, identity) in member_parameters.captures().iter().enumerate() {
        let name =
            crate::capture_names::suspend_lambda_capture(ir, &member_parameters, identity).field;
        let ty = match ir.shared_capture_parameters.get(&(fid, parameter as u32)) {
            Some(element) => crate::shared_captures::holder_ty(element),
            None => function.params[parameter],
        };
        let crossinline = matches!(
            identity.role,
            IrParameterRole::CapturedValue { capture, .. } if capture.crossinline_parameter.is_some()
        );
        captures.push(Capture {
            name,
            ty,
            crossinline,
        });
    }
    let expressions = krusty::ir::value_namespace_expressions(ir, body);
    let read = |value: usize| {
        expressions
            .iter()
            .any(|&e| matches!(ir.exprs[e as usize], IrExpr::GetValue(v) if v as usize == value))
    };
    // A capture is a field now; nothing may assign it.
    if expressions.iter().any(
        |&e| matches!(ir.exprs[e as usize], IrExpr::SetValue { var, .. } if (var as usize) < own_from),
    ) {
        return None;
    }
    let mut counts: Vec<(String, usize)> = Vec::new();
    let mut parameters = Vec::new();
    // An anonymous context parameter is spelled as kotlinc labels it (`$context-Box`), numbered
    // when its label repeats within the lambda's own parameters.
    let mut context_labels = crate::anonymous_context_labels::disambiguated(
        identities
            .iter()
            .enumerate()
            .skip(own_from)
            .map(|(parameter, identity)| {
                matches!(
                    identity.role,
                    IrParameterRole::AnonymousContextParameter { .. }
                )
                .then_some(function.params[parameter])
            })
            .collect(),
    )
    .into_iter();
    for (parameter, identity) in identities.iter().enumerate().skip(own_from) {
        let ty = function.params[parameter];
        let receiver = identity.role == IrParameterRole::ExtensionReceiver;
        let context_label = context_labels.next().flatten();
        let name = match (&identity.source_name, receiver) {
            (Some(name), _) => Some(name.clone()),
            (None, false) if context_label.is_some() => context_label,
            (None, true) => Some(crate::parameter_names::lambda_receiver(
                ir.lambda_origins
                    .get(&fid)
                    .expect("a suspend lambda class is a source lambda's"),
            )),
            (None, false) if identity.role == IrParameterRole::DestructuredValue => {
                Some(crate::parameter_names::DESTRUCTURED.to_string())
            }
            (None, false) => None,
        };
        let field = if read(parameter) {
            name.as_ref()?;
            let descriptor = normalized_descriptor(ty);
            let index = match counts.iter_mut().find(|(kind, _)| *kind == descriptor) {
                Some((_, count)) => {
                    *count += 1;
                    *count - 1
                }
                None => {
                    counts.push((descriptor.clone(), 1));
                    0
                }
            };
            Some(SpillName {
                descriptor,
                index,
                private: receiver,
            })
        } else {
            None
        };
        let value_parameter = !matches!(
            identity.role,
            IrParameterRole::ExtensionReceiver
                | IrParameterRole::ContextValue
                | IrParameterRole::AnonymousContextParameter { .. }
                | IrParameterRole::ContextReceiver { .. }
        );
        // A value parameter no declaration names (a destructuring one) has no metadata name to
        // record yet, so the lambda keeps the IR machine.
        let metadata_name = match value_parameter {
            true => Some(crate::parameter_names::metadata(identity)?.to_owned()),
            false => None,
        };
        parameters.push(Parameter {
            ty,
            name,
            metadata_name,
            field,
        });
    }
    Some((captures, parameters, member_parameters))
}

/// kotlinc's `Type.normalize()` descriptor: every reference is `Object`, and the sub-int
/// primitives are `int`.
fn normalized_descriptor(ty: Ty) -> String {
    match krusty::jvm::physical_type::ir_ty_to_jvm(&ty) {
        Ty::Boolean | Ty::Char | Ty::Byte | Ty::Short | Ty::Int => "I".to_string(),
        primitive @ (Ty::Long | Ty::Float | Ty::Double) => {
            krusty::jvm::names::type_descriptor(primitive)
        }
        _ => "Ljava/lang/Object;".to_string(),
    }
}

/// The type a parameter's field is declared with: `Object` for every reference, the primitive
/// itself otherwise.
fn field_ty(ty: Ty) -> Ty {
    match krusty::jvm::physical_type::ir_ty_to_jvm(&ty) {
        primitive @ (Ty::Boolean
        | Ty::Char
        | Ty::Byte
        | Ty::Short
        | Ty::Int
        | Ty::Long
        | Ty::Float
        | Ty::Double) => primitive,
        _ => Ty::nullable(Ty::obj("kotlin/Any")),
    }
}

/// Declare the lambda class: `label`, the parameters' fields and the captured values' fields, and
/// a constructor over the captured values and the completion.
fn declare_class(
    ir: &mut IrFile,
    site: &Site,
    captures: &[Capture],
    parameters: &[Parameter],
    superclass: TypeName,
) -> ClassId {
    let TyKind::Fun(signature) = site.function_type.non_null().kind() else {
        unreachable!("a suspend lambda has a function type");
    };
    let mut class = krusty::ir::IrClass::synthetic(site.class);
    class.superclass = superclass;
    class.enclosure = ir.callable_reference_enclosures.get(&site.node).copied();
    let arity = signature.params.len() + 1;
    class
        .interfaces
        .push(&krusty::jvm::names::function_interface_internal_name(arity));
    for capture in captures {
        class
            .fields
            .push(IrField::new(capture.name.clone(), capture.ty).with_is_final(true));
    }
    class
        .fields
        .push(IrField::new("label".to_string(), int_ty()).with_is_private(false));
    for parameter in parameters {
        if let Some(field) = &parameter.field {
            class.fields.push(
                IrField::new(field.field_name(), field_ty(parameter.ty))
                    .with_is_private(field.private),
            );
        }
    }
    // The constructor stores the captured values, then calls `SuspendLambda(arity, completion)`.
    for (index, capture) in captures.iter().enumerate() {
        class.ctor_args.push(constructor_argument(capture.ty));
        class
            .pre_super_param_fields
            .push((index as u32, index as u32));
    }
    class
        .ctor_args
        .push(constructor_argument(continuation_ty()));
    class.constructor_prefix_count = captures.len() as u32;
    let arity = ir.add_expr(IrExpr::Const(IrConst::Int(arity as i32)));
    let completion = ir.add_expr(IrExpr::GetValue(captures.len() as u32 + 1));
    class.super_args = vec![arity, completion];
    class.super_ctor_params = vec![Ty::Int, continuation_ty()];
    ir.add_generated_class(class)
}

fn constructor_argument(ty: Ty) -> IrCtorArg {
    IrCtorArg {
        name: None,
        context_kind: krusty::types::ContextParameterKind::None,
        ty,
        declared_ty: None,
        is_field: false,
        field_index: None,
        has_default: false,
        is_vararg: false,
        type_param: None,
        check: None,
        anonymous_super_forward: None,
        capture: None,
        provenance: krusty::ir::IrCtorParameterProvenance::Value,
        capture_identity: None,
    }
}

/// Read each parameter the body uses back from its field into its local, at the top of the body,
/// and return those declarations in order.
fn read_parameters(
    ir: &mut IrFile,
    class: ClassId,
    body: ExprId,
    first_parameter: u32,
    captures: &[Capture],
    parameters: &[Parameter],
) -> Vec<ExprId> {
    let mut field = captures.len() as u32 + 1;
    let mut reads = Vec::new();
    for (ordinal, parameter) in parameters.iter().enumerate() {
        if parameter.field.is_none() {
            continue;
        }
        let this = ir.add_expr(IrExpr::GetValue(0));
        let stored = ir.add_expr(IrExpr::GetField {
            receiver: this,
            class,
            index: field,
        });
        field += 1;
        let init = if field_ty(parameter.ty) == Ty::nullable(Ty::obj("kotlin/Any")) {
            ir.add_expr(IrExpr::type_op(IrTypeOp::Cast, stored, parameter.ty))
        } else {
            stored
        };
        let read = ir.add_expr(IrExpr::Variable {
            index: first_parameter + ordinal as u32,
            ty: parameter.ty,
            init: Some(init),
            named: true,
        });
        if let Some(name) = &parameter.name {
            ir.value_names.insert(read, name.clone());
        }
        reads.push(read);
    }
    if let IrExpr::Block { stmts, .. } = &mut ir.exprs[body as usize] {
        stmts.splice(0..0, reads.iter().copied());
    }
    reads
}

/// Make the lifted lambda function the class's `invokeSuspend(Object $result): Object`.
/// The lambda is a scope of its own: what its body declares is enclosed by the `invokeSuspend` it
/// became, kotlinc's `EnclosingMethod` for a class declared in a suspend lambda.
fn enclose_in_invoke_suspend(ir: &mut IrFile, fid: u32) {
    let lambda = krusty::ir::IrEnclosure::Lambda(fid);
    let invoke_suspend = krusty::ir::IrEnclosure::Function(fid);
    let enclosures = ir
        .classes
        .iter_mut()
        .filter_map(|class| class.enclosure.as_mut())
        .chain(ir.callable_reference_enclosures.values_mut());
    for enclosure in enclosures.filter(|enclosure| **enclosure == lambda) {
        *enclosure = invoke_suspend;
    }
    ir.facts_mut(fid).written_in = None;
}

/// Whether `body`, or a body an inline call splices into it, builds the value of a suspend lambda
/// that kept its lifted function. Lambdas are taken innermost first, so such a lambda was not taken;
/// its function and the continuation class re-entering it stay where the enclosing body is, which a
/// class of the enclosing lambda's own would leave out of reach.
fn builds_unrealized_suspend_lambda(ir: &IrFile, body: ExprId) -> bool {
    let mut pending = vec![body];
    let mut seen = HashSet::default();
    while let Some(root) = pending.pop() {
        if !seen.insert(root) {
            continue;
        }
        for expression in krusty::ir::value_namespace_expressions(ir, root) {
            if let IrExpr::Lambda {
                impl_fn,
                inline_body,
                ..
            } = &ir.exprs[expression as usize]
            {
                // A lambda an inline call places in the object it constructs is realized in that
                // object, as its member: no lifted function or continuation class stays here.
                let retained = recorded_placement(ir, expression)
                    .is_some_and(krusty::ir::InlineLambdaPlacement::runs_in_object);
                if ir.suspend_funs.contains(impl_fn) && !retained {
                    return true;
                }
                pending.extend(inline_body.iter().copied());
            }
        }
    }
    false
}

/// Make the lambdas and local functions the lambda declares, outside any suspend lambda nested in
/// it, private static methods of its class, as kotlinc lifts them out of the `invokeSuspend` the
/// body became (`invokeSuspend$lambda$0`, `invokeSuspend$local`). One whose body an inline call
/// splices has no standalone method, there as anywhere.
fn adopt_lifted_callables(ir: &mut IrFile, fid: u32, class: ClassId) {
    let Some((sequence, site)) = ir.lifted_functions.get(&fid) else {
        unreachable!("a suspend lambda has its lifting site");
    };
    let own = site.path.last().map(|step| step.position);
    // A realized inner suspend lambda has left `lifted_functions`, but its stable sequence entry
    // deliberately remains. Use that immutable provenance so an outer lambda cannot adopt the
    // inner class's helpers a second time.
    let suspend_lambdas = ir
        .lifting_sequences
        .get(sequence)
        .into_iter()
        .flat_map(|entries| entries.iter())
        .filter(|(_, entry)| {
            !entry.lifted && entry.kind == krusty::lifting_provenance::LiftingCallableKind::Lambda
        })
        .map(|(&position, _)| position)
        .collect::<HashSet<_>>();
    let declared = ir
        .lifted_functions
        .iter()
        .filter(|(_, (other, site))| {
            other == sequence
                && site.lifted
                && site.path[..site.path.len() - 1]
                    .iter()
                    .rev()
                    .map(|step| step.position)
                    .find(|position| suspend_lambdas.contains(position))
                    == own
        })
        .map(|(&function, _)| function)
        .collect::<Vec<_>>();
    crate::lifted_declaration_ownership::move_lifted_declarations_to_class(ir, class, &declared);
}

fn become_invoke_suspend(ir: &mut IrFile, fid: u32, class: TypeName) {
    let object = Ty::nullable(Ty::obj("kotlin/Any"));
    ir.facts_mut(fid).params = Some(krusty::ir::FnParamInfo::identities(vec![
        krusty::ir::IrParameterIdentity::generated(
            krusty::ir::IrGeneratedParameterRole::Positional { ordinal: 0 },
            Some("$result".to_string()),
        ),
    ]));
    ir.detach_class_method(fid);
    let function = &mut ir.functions[fid as usize];
    function.name = "invokeSuspend".to_string();
    function.params = vec![object];
    function.ret = object;
    function.is_static = false;
    function.dispatch_receiver = Some(class);
    function.param_checks = vec![None];
    ir.set_method_visibility(fid, krusty::types::Visibility::Public);
    ir.synthetic_methods.remove(&fid);
    ir.class_static_local_functions.remove(&fid);
    ir.lambda_own_params_from.remove(&fid);
    ir.vc_declared_sigs.remove(&fid);
    ir.lambda_origins.remove(&fid);
    ir.lifted_functions.remove(&fid);
    ir.lifted_names.remove(&fid);
    ir.shared_capture_parameters
        .retain(|&(function, _), _| function != fid);
    ir.facts_mut(fid).debug_locals = true;
    // kotlinc writes no nullability annotations on a lambda class's members.
    ir.jvm_nullability_unannotated_methods.insert(fid);
}
