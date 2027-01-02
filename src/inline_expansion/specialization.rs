//! Specialization of an expression copied across an inline boundary to the call's type
//! arguments.

use crate::fx_hash::HashMap;

use crate::fir::{
    FirPropertyReferenceTarget, FirPropertyTarget, FirReferenceAdaptation, ResolvedTy,
};
use crate::ir::{
    Callee, ExprId, IrCheckedArgument, IrCheckedOperation, IrCheckedSubstitution, IrExpr,
    IrIntrinsic, IrSamTarget, IrTypeOp, IrValueClassSuspendResult,
};
use crate::types::{ty_subst_keep_unbound, Ty, TyKind};

/// Whether a type operation's runtime check changes once `bindings` fix reified type parameters.
/// The JVM checks an erased classifier, and only a type parameter itself, or an array of one,
/// names another classifier when it is fixed (`as T`, `is Array<T>`). A class's type arguments
/// (`as Listener<E>`) are erased from the check, so a closure that only coerces to such a type
/// executes no reified operation and kotlinc does not regenerate it.
pub(crate) fn type_operation_reifies(type_operand: Ty, bindings: &HashMap<String, Ty>) -> bool {
    let mut checked = type_operand.non_null();
    while let Some(element) = checked.array_elem() {
        checked = element.non_null();
    }
    checked.is_ty_param() && ty_subst_keep_unbound(checked, bindings) != checked
}

/// Specialize one expression copied across an inline boundary. A local delegated-property access
/// keeps the checker-selected declaration plan: kotlinc's local-delegate helper remains the erased
/// declaration helper and is reused (or rehomed by the JVM) across call-site substitutions.
pub(crate) fn specialize_inline_copy(
    ir: &mut crate::ir::IrFile,
    expression: ExprId,
    bindings: &HashMap<String, Ty>,
    runtime: &HashMap<String, Ty>,
) -> Option<()> {
    // Keep the declaration type of a local of a non-reified type parameter as provenance. The
    // copied expression itself is still specialized semantically; a backend uses the retained
    // declaration type to keep the local erased as kotlinc does, so a boxed value it holds stays
    // the same reference. A captured `var` holds its shared cell, not the value: the cell's
    // element keeps its own holder contract.
    //
    // A read of a property whose type is such a parameter answers the erased value the same way:
    // a compiler plugin that replaces the read keeps it at that erasure.
    let erased = |ty: Ty| match ty.non_null().kind() {
        TyKind::TyParam(name, _) if !runtime.contains_key(name.as_str()) => Some(ty),
        TyKind::DefinitelyNotNull(inner)
            if inner
                .ty_param_name()
                .is_some_and(|name| !runtime.contains_key(name)) =>
        {
            Some(ty)
        }
        _ => None,
    };
    let declared_local = match ir.expr(expression) {
        IrExpr::Variable {
            init: Some(init), ..
        } if matches!(ir.expr(*init), IrExpr::RefNew { .. }) => None,
        IrExpr::Variable { ty, .. } => erased(*ty),
        IrExpr::Checked(operation) => match &**operation {
            crate::ir::IrCheckedOperation::ExternalPropertyRead { result, .. } => erased(*result),
            _ => None,
        },
        _ => None,
    };
    if let Some(declared) = declared_local {
        ir.record_inline_declared_type(expression, declared);
    }
    specialize_recorded_facts(ir, expression, bindings, runtime);
    adapt_erased_cell_access(ir, expression, bindings);
    {
        let expression = ir.exprs.get_mut(expression as usize)?;
        specialize_typed_expression(expression, bindings, runtime);
        specialize_dependency_substitutions(expression, bindings, runtime);
    }
    Some(())
}

fn is_type_parameter(ty: Ty) -> bool {
    match ty.non_null().kind() {
        TyKind::TyParam(..) => true,
        TyKind::DefinitelyNotNull(inner) => inner.ty_param_name().is_some(),
        _ => false,
    }
}

/// A captured `var` of a type parameter keeps its erased cell across an inline copy, as kotlinc's
/// copied bytecode does: code the expansion does not copy, such as a member of the declaration's
/// own anonymous object, reads and writes the same cell. So the value is converted at each copied
/// access: into the cell's element on a write, and to the call's type argument on a read.
fn adapt_erased_cell_access(
    ir: &mut crate::ir::IrFile,
    expression: ExprId,
    bindings: &HashMap<String, Ty>,
) {
    let (IrExpr::RefNew { elem, .. } | IrExpr::RefGet { elem, .. } | IrExpr::RefSet { elem, .. }) =
        *ir.expr(expression)
    else {
        return;
    };
    if !is_type_parameter(elem) {
        return;
    }
    let mut specialized = elem;
    specialize_ty(&mut specialized, bindings);
    if specialized == elem {
        return;
    }
    let coerce = |ir: &mut crate::ir::IrFile, value, target| {
        ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, target))
    };
    match *ir.expr(expression) {
        IrExpr::RefNew {
            init: Some(value), ..
        }
        | IrExpr::RefSet { value, .. } => {
            let stored = coerce(ir, value, elem);
            match &mut ir.exprs[expression as usize] {
                IrExpr::RefNew { init, .. } => *init = Some(stored),
                IrExpr::RefSet { value, .. } => *value = stored,
                _ => unreachable!("the access was just read"),
            }
        }
        IrExpr::RefGet { .. } => {
            let read = ir.add_expr(ir.expr(expression).clone());
            ir.exprs[expression as usize] =
                IrExpr::type_op(IrTypeOp::ImplicitCoercion, read, specialized);
        }
        _ => {}
    }
}

/// `bindings` substitutes static signatures. `runtime` substitutes operations that execute at run
/// time (`is`, `as`, `as?`, `typeOf`, `T::class`). An ordinary type parameter is in `bindings` and
/// not in `runtime`, so a lambda copied for a reified sibling does not reify the erased parameter.
fn specialize_typed_expression(
    expression: &mut IrExpr,
    bindings: &HashMap<String, Ty>,
    runtime: &HashMap<String, Ty>,
) {
    match expression {
        IrExpr::Checked(operation) => specialize_checked_operation(operation, bindings),
        IrExpr::CallableReference(reference) => {
            if let crate::ir::IrCallableReferenceTarget::External {
                receiver: Some(receiver),
                ..
            } = &mut reference.target
            {
                specialize_ty(receiver, bindings);
            }
            specialize_ty(&mut reference.function_type, bindings);
            specialize_tys(&mut reference.declaration_parameters, bindings);
            specialize_tys(&mut reference.adapter_input_types, bindings);
            specialize_ty(&mut reference.declaration_result, bindings);
            specialize_reference_adaptation(&mut reference.adaptation, bindings);
        }
        IrExpr::KClassLiteral { classifier, .. } => {
            specialize_optional_ty(classifier, runtime);
            if let Some(ty) = classifier {
                *ty = crate::libraries::function_classifiers::class_literal_classifier(*ty);
            }
        }
        IrExpr::LocalPropertyReference(reference) => {
            specialize_ty(&mut reference.property_type, bindings)
        }
        IrExpr::LocalDelegateAccess(_) => {}
        IrExpr::RefNew { elem, .. } | IrExpr::RefGet { elem, .. } | IrExpr::RefSet { elem, .. } => {
            // A cell of a type parameter is not specialized; see `adapt_erased_cell_access`.
            if !is_type_parameter(*elem) {
                specialize_ty(elem, bindings);
            }
        }
        IrExpr::Call { callee, .. } => specialize_callee(callee, bindings, runtime),
        IrExpr::TypeOp {
            op, type_operand, ..
        } => {
            let declaration_generic_target = type_operand.non_null().is_ty_param();
            specialize_ty(type_operand, runtime);
            // `as T` is checked against T's declaration bound, so an unconstrained T initially
            // admits null. Once an inline call fixes a reified T to a concrete non-null type, the
            // checked operation has non-null cast semantics at that use site. An ordinary type
            // parameter stays a type parameter: the cast remains erased.
            if declaration_generic_target
                && *op == crate::ir::IrTypeOp::Cast
                && !type_operand.non_null().is_ty_param()
                && !type_operand.is_nullable()
            {
                *op = crate::ir::IrTypeOp::CastNonNull;
            }
        }
        IrExpr::Variable {
            ty: type_operand, ..
        }
        | IrExpr::PrimitiveNeg {
            ty: type_operand, ..
        }
        | IrExpr::PropertyRead {
            ty: type_operand, ..
        }
        | IrExpr::PropertyWrite {
            ty: type_operand, ..
        }
        | IrExpr::AbsentArgument { ty: type_operand }
        | IrExpr::Vararg {
            array_type: type_operand,
            ..
        }
        | IrExpr::NewArray {
            array_type: type_operand,
            ..
        } => specialize_ty(type_operand, bindings),
        IrExpr::Try {
            result: type_operand,
            catches,
            ..
        } => {
            specialize_ty(type_operand, bindings);
            // The semantic type is the only catch fact. A reified parameter stays a parameter
            // until this substitution; emission derives the JVM class from whatever `ty` is then.
            for catch in catches {
                specialize_ty(&mut catch.ty, runtime);
            }
        }
        IrExpr::New {
            ctor_params: Some(parameters),
            ..
        } => specialize_tys(parameters, bindings),
        IrExpr::InvokeFunction { params, ret, .. } => {
            specialize_tys(params, bindings);
            specialize_ty(ret, bindings);
        }
        IrExpr::PluginPlaceholder { types, .. } => specialize_tys(types, bindings),
        IrExpr::Lambda { sam: Some(sam), .. } => specialize_sam_target(sam, bindings),
        IrExpr::MethodCall { type_arguments, .. } => specialize_tys(type_arguments, bindings),
        IrExpr::Const(_)
        | IrExpr::ClassConst { .. }
        | IrExpr::SingletonValue { .. }
        | IrExpr::GetValue(_)
        | IrExpr::ForwardedSuperArgument { .. }
        | IrExpr::SetValue { .. }
        | IrExpr::SetFrameResult { .. }
        | IrExpr::Return(_)
        | IrExpr::Block { .. }
        | IrExpr::When { .. }
        | IrExpr::While { .. }
        | IrExpr::Break { .. }
        | IrExpr::Continue { .. }
        | IrExpr::PrimitiveBinOp { .. }
        | IrExpr::Equality { .. }
        | IrExpr::StringConcat(..)
        | IrExpr::EnclosingInstance { .. }
        | IrExpr::GetField { .. }
        | IrExpr::LateinitInitialized { .. }
        | IrExpr::BottomValue { .. }
        | IrExpr::SetField { .. }
        | IrExpr::GetStatic(_)
        | IrExpr::SetStatic { .. }
        | IrExpr::New {
            ctor_params: None, ..
        }
        | IrExpr::EnumEntry { .. }
        | IrExpr::StaticInstance { .. }
        | IrExpr::ExternalStaticField { .. }
        | IrExpr::EnumValues { .. }
        | IrExpr::EnumValueOf { .. }
        | IrExpr::EnumEntries { .. }
        | IrExpr::EnumConstant { .. }
        | IrExpr::EnumAllocation { .. }
        | IrExpr::EnumEntriesList { .. }
        | IrExpr::NoSuchEnumConstant { .. }
        | IrExpr::EnumSwitchOrdinal { .. }
        | IrExpr::EnumSwitchKey { .. }
        | IrExpr::ReifiedClassMarker { .. }
        | IrExpr::ReifiedTypeOp { .. }
        | IrExpr::Lambda { sam: None, .. }
        | IrExpr::LocalClassDeclaration(_)
        | IrExpr::UnitInstance
        | IrExpr::NoResult
        | IrExpr::CurrentContinuation
        | IrExpr::InlineFrameMarker
        | IrExpr::NotNullAssert { .. }
        | IrExpr::LateinitCheck { .. }
        | IrExpr::ExternalStaticInstance { .. }
        | IrExpr::RunClassActivation(_)
        | IrExpr::Throw { .. } => {}
    }
}

fn specialize_recorded_facts(
    ir: &mut crate::ir::IrFile,
    expression: ExprId,
    bindings: &HashMap<String, Ty>,
    runtime: &HashMap<String, Ty>,
) {
    // A value typed by an ordinary type parameter stays erased in the copy, as in kotlinc's
    // inlined bytecode: only a reified parameter is fixed at run time. A scalar, `Unit` or `Nothing`
    // argument changes how a value is held, so only a reference argument keeps the erasure.
    let specialize_value_ty = |ty: &mut Ty| {
        if !keeps_erased_type_parameter(*ty, bindings, runtime) {
            specialize_ty(ty, bindings);
        }
    };
    if let Some(ty) = ir.logical_type_mut(expression) {
        specialize_value_ty(ty);
    }
    if let Some(ty) = ir.physical_type_mut(expression) {
        specialize_value_ty(ty);
    }
    for ty in [
        ir.whens.exhaustive.get_mut(&expression),
        ir.ext_call_source_receiver.get_mut(&expression),
        ir.call_declared_ret.get_mut(&expression),
        ir.suspend_calls.get_mut(&expression),
    ]
    .into_iter()
    .flatten()
    {
        specialize_ty(ty, bindings);
    }
    if let Some(parameters) = ir.call_declared_params.get_mut(&expression) {
        specialize_tys(parameters, bindings);
    }
    if let Some(access) = ir.module_member_accesses.get_mut(&expression) {
        let parameters = match access {
            crate::ir::IrModuleMemberAccess::Callable {
                selected_parameters,
                ..
            }
            | crate::ir::IrModuleMemberAccess::Property {
                selected_parameters,
                ..
            } => selected_parameters,
        };
        specialize_tys(parameters, bindings);
    }
    if let IrExpr::New {
        declared_params: Some(parameters),
        ..
    } = &mut ir.exprs[expression as usize]
    {
        specialize_tys(parameters, bindings);
    }
    // A call the copied body makes binds the callee's own type parameters to types written in terms
    // of this splice's formals; the callee's formal keys stay, the bound types are specialized.
    if let Some(arguments) = ir.inline_call_type_arguments.get_mut(&expression) {
        for (_, ty) in arguments {
            specialize_ty(ty, bindings);
        }
    }
    if let Some(substitutions) = ir.reified_call_subst.get_mut(&expression) {
        for (_, ty) in substitutions {
            specialize_ty(ty, runtime);
        }
    }
    if let Some(construction) = ir.annotation_constructions.get_mut(&expression) {
        for (_, ty) in &mut construction.members {
            specialize_ty(ty, bindings);
        }
    }
    if let Some(result) = ir.value_class_suspend_calls.get_mut(&expression) {
        match result {
            IrValueClassSuspendResult::Boxed { carrier, .. }
            | IrValueClassSuspendResult::Carrier { carrier, .. } => {
                specialize_ty(carrier, bindings)
            }
        }
    }
    if let Some(point) = ir.intrinsic_suspension_points.get_mut(&expression) {
        specialize_ty(&mut point.result, bindings);
        if let Some(kept) = point.kept_call.as_deref_mut() {
            specialize_ty(&mut kept.ret, bindings);
            specialize_external_substitutions(&mut kept.substitutions, bindings, runtime);
        }
    }
}

fn specialize_ty(ty: &mut Ty, bindings: &HashMap<String, Ty>) {
    *ty = crate::types::ty_subst_keep_unbound(*ty, bindings).canonical_semantic();
}

fn specialize_optional_ty(ty: &mut Option<Ty>, bindings: &HashMap<String, Ty>) {
    if let Some(ty) = ty {
        specialize_ty(ty, bindings);
    }
}

fn specialize_tys(types: &mut [Ty], bindings: &HashMap<String, Ty>) {
    for ty in types {
        specialize_ty(ty, bindings);
    }
}

fn specialize_resolved_ty(ty: &mut ResolvedTy, bindings: &HashMap<String, Ty>) {
    *ty = ResolvedTy::new(
        crate::types::ty_subst_keep_unbound(ty.get(), bindings).canonical_semantic(),
    )
    .expect("inline specialization preserves resolved types");
}

fn specialize_resolved_tys(types: &mut [ResolvedTy], bindings: &HashMap<String, Ty>) {
    for ty in types {
        specialize_resolved_ty(ty, bindings);
    }
}

fn specialize_checked_substitution(
    substitution: &mut IrCheckedSubstitution,
    bindings: &HashMap<String, Ty>,
) {
    specialize_ty(&mut substitution.value, bindings);
    specialize_ty(&mut substitution.reified_runtime, bindings);
    specialize_tys(&mut substitution.additional_bounds, bindings);
}

fn specialize_checked_argument(argument: &mut IrCheckedArgument, bindings: &HashMap<String, Ty>) {
    if let IrCheckedArgument::Vararg { array_type, .. } = argument {
        specialize_ty(array_type, bindings);
    }
}

fn specialize_intrinsic(operation: &mut IrIntrinsic, runtime: &HashMap<String, Ty>) {
    if let Some(operand) = intrinsic_type_operand_mut(operation) {
        specialize_ty(operand, runtime);
    }
}

/// The type an intrinsic executes on, which inline specialization substitutes from the call's
/// runtime bindings. A copy of a closure must exist wherever substituting it would change it.
pub(crate) fn intrinsic_type_operand(mut operation: IrIntrinsic) -> Option<Ty> {
    intrinsic_type_operand_mut(&mut operation).copied()
}

fn intrinsic_type_operand_mut(operation: &mut IrIntrinsic) -> Option<&mut Ty> {
    match operation {
        IrIntrinsic::PrimitiveCompare { operand, .. }
        | IrIntrinsic::UnsignedCompare { operand }
        | IrIntrinsic::UnsignedToString { source: operand }
        | IrIntrinsic::PrimitiveArrayNew { element: operand }
        | IrIntrinsic::EnumValueOf {
            classifier: operand,
            ..
        }
        | IrIntrinsic::EnumValues {
            classifier: operand,
            ..
        }
        | IrIntrinsic::EnumEntries {
            classifier: operand,
        }
        | IrIntrinsic::GeneratedPropertyEquals { ty: operand }
        | IrIntrinsic::Ieee754Equals { operand }
        | IrIntrinsic::GeneratedPropertyHash { ty: operand }
        | IrIntrinsic::GeneratedPropertyArrayToString { ty: operand }
        | IrIntrinsic::TypeOf { ty: operand } => Some(operand),
        IrIntrinsic::Assert { .. }
        | IrIntrinsic::ArrayGet { .. }
        | IrIntrinsic::ArraySet { .. }
        | IrIntrinsic::ArraySize
        | IrIntrinsic::StringGet
        | IrIntrinsic::StringLength
        | IrIntrinsic::EnumOrdinal
        | IrIntrinsic::EnumName
        | IrIntrinsic::NullableAnyToString { .. }
        | IrIntrinsic::CoroutineContext => None,
    }
}

fn specialize_callee(
    callee: &mut Callee,
    bindings: &HashMap<String, Ty>,
    runtime: &HashMap<String, Ty>,
) {
    match callee {
        Callee::Intrinsic { operation, ret } => {
            specialize_intrinsic(operation, runtime);
            specialize_ty(ret, bindings);
        }
        Callee::CrossFile { params, ret, .. }
        | Callee::Module { params, ret, .. }
        | Callee::Super { params, ret, .. }
        | Callee::DependencySupportEntry { params, ret, .. } => {
            specialize_tys(params, bindings);
            specialize_ty(ret, bindings);
        }
        Callee::ModuleConstructorDefaultEntry {
            outer, params, ret, ..
        } => {
            specialize_tys(params, bindings);
            specialize_ty(ret, bindings);
            if let Some(outer) = outer {
                specialize_ty(outer, bindings);
            }
        }
        Callee::ModuleWithDefaults {
            params,
            ret,
            dispatch_receiver_ty,
            ..
        }
        | Callee::ModuleDefaultEntry {
            params,
            ret,
            dispatch_receiver_ty,
            ..
        } => {
            specialize_tys(params, bindings);
            specialize_ty(ret, bindings);
            if let Some(receiver) = dispatch_receiver_ty {
                specialize_ty(receiver, bindings);
            }
        }
        // The dependency's own substitutions are specialized separately, by the reified
        // arguments alone (`specialize_dependency_substitutions`).
        Callee::External { params, ret, .. } => {
            specialize_tys(params, bindings);
            specialize_ty(ret, bindings);
        }
        Callee::Virtual {
            params: Some((params, ret)),
            ..
        } => {
            specialize_tys(params, bindings);
            specialize_ty(ret, bindings);
        }
        Callee::Local { type_arguments, .. } | Callee::LocalWithDefaults { type_arguments, .. } => {
            specialize_tys(type_arguments, bindings);
        }
        Callee::ClassStatic { .. }
        | Callee::ClassStaticWithDefaults { .. }
        | Callee::ClassStaticDefault { .. }
        | Callee::LocalDefault(_)
        | Callee::Static { .. }
        | Callee::Virtual { params: None, .. }
        | Callee::ValueClassAdapter { .. }
        | Callee::Special { .. } => {}
    }
}

/// Specialize the type arguments a dependency call selected. An ordinary argument and its bounds
/// follow every binding of the call, as the call's own parameter and result types do. A reified
/// argument, and `reified_runtime`, reach a dependency's reified operations, which see the
/// reified arguments of the expanded declaration and nothing else.
fn specialize_dependency_substitutions(
    expression: &mut IrExpr,
    bindings: &HashMap<String, Ty>,
    reified_bindings: &HashMap<String, Ty>,
) {
    if let IrExpr::Call {
        callee: call_callee,
        ..
    } = expression
    {
        if let Callee::External { substitutions, .. } = &mut **call_callee {
            specialize_external_substitutions(substitutions, bindings, reified_bindings);
        }
    }
}

fn specialize_external_substitutions(
    substitutions: &mut [IrCheckedSubstitution],
    bindings: &HashMap<String, Ty>,
    reified_bindings: &HashMap<String, Ty>,
) {
    for substitution in substitutions {
        // A reified argument is the type the declaration reifies at run time; an
        // ordinary one is the static argument the call's own signature applies.
        let statics = if substitution.reified {
            reified_bindings
        } else {
            bindings
        };
        specialize_ty(&mut substitution.value, statics);
        specialize_tys(&mut substitution.additional_bounds, statics);
        specialize_ty(&mut substitution.reified_runtime, reified_bindings);
    }
}

fn specialize_sam_target(target: &mut IrSamTarget, bindings: &HashMap<String, Ty>) {
    specialize_tys(&mut target.parameters, bindings);
    specialize_ty(&mut target.result, bindings);
    specialize_tys(&mut target.declared_parameters, bindings);
    specialize_ty(&mut target.declared_result, bindings);
    for frame in target
        .dispatch_methods
        .iter_mut()
        .chain(&mut target.default_methods)
    {
        specialize_tys(&mut frame.parameters, bindings);
        specialize_ty(&mut frame.result, bindings);
    }
}

fn specialize_reference_adaptation(
    adaptation: &mut Option<Box<FirReferenceAdaptation>>,
    bindings: &HashMap<String, Ty>,
) {
    let Some(adaptation) = adaptation else {
        return;
    };
    specialize_resolved_tys(&mut adaptation.parameter_types, bindings);
    specialize_resolved_ty(&mut adaptation.result_type, bindings);
}

fn specialize_property_target(target: &mut FirPropertyTarget, bindings: &HashMap<String, Ty>) {
    if let FirPropertyTarget::External {
        receiver,
        parameters,
        result,
        ..
    } = target
    {
        if let Some(receiver) = receiver {
            specialize_resolved_ty(receiver, bindings);
        }
        specialize_resolved_tys(parameters, bindings);
        specialize_resolved_ty(result, bindings);
    }
}

fn specialize_property_reference_target(
    target: &mut FirPropertyReferenceTarget,
    bindings: &HashMap<String, Ty>,
) {
    match target {
        FirPropertyReferenceTarget::Module(_) => {}
        FirPropertyReferenceTarget::SpecializedModule {
            receiver,
            property_type,
            getter_inline_splice,
            ..
        } => {
            if let Some(receiver) = receiver {
                specialize_resolved_ty(receiver, bindings);
            }
            specialize_resolved_ty(property_type, bindings);
            if let Some(splice) = getter_inline_splice {
                for substitution in &mut splice.substitutions {
                    specialize_resolved_ty(&mut substitution.value, bindings);
                }
            }
        }
        FirPropertyReferenceTarget::Classifier { property_type, .. } => {
            specialize_resolved_ty(property_type, bindings)
        }
        FirPropertyReferenceTarget::Emitted {
            reflection_owner,
            property_type,
            ..
        } => {
            if let Some(owner) = reflection_owner {
                specialize_resolved_ty(owner, bindings);
            }
            specialize_resolved_ty(property_type, bindings);
        }
        FirPropertyReferenceTarget::External {
            reflection_owner,
            getter,
            setter,
            property_type,
            setter_substitutions,
            ..
        } => {
            if let Some(owner) = reflection_owner {
                specialize_resolved_ty(owner, bindings);
            }
            specialize_property_target(getter, bindings);
            if let Some(setter) = setter {
                specialize_property_target(setter, bindings);
            }
            specialize_resolved_ty(property_type, bindings);
            for substitution in setter_substitutions.iter_mut() {
                specialize_resolved_ty(&mut substitution.value, bindings);
                specialize_resolved_ty(&mut substitution.reified_runtime, bindings);
                for bound in substitution.additional_bounds.iter_mut() {
                    specialize_resolved_ty(bound, bindings);
                }
            }
        }
    }
}

fn specialize_checked_operation(
    operation: &mut IrCheckedOperation,
    bindings: &HashMap<String, Ty>,
) {
    match operation {
        IrCheckedOperation::Call {
            arguments,
            substitutions,
            ..
        } => {
            for argument in arguments {
                specialize_checked_argument(argument, bindings);
            }
            for substitution in substitutions {
                specialize_checked_substitution(substitution, bindings);
            }
        }
        IrCheckedOperation::ConstructorDelegation {
            target,
            outer_parameter,
            capture_arguments,
            arguments,
            substitutions,
            ..
        } => {
            // The declared parameters name the dependency constructor's own formals, which an
            // inline call's bindings never substitute.
            if let crate::ir::IrCheckedConstructorTarget::External { parameters, .. } = target {
                specialize_tys(parameters, bindings);
            }
            specialize_optional_ty(outer_parameter, bindings);
            for (_, ty) in capture_arguments.iter_mut().flatten() {
                specialize_ty(ty, bindings);
            }
            for argument in arguments {
                specialize_checked_argument(argument, bindings);
            }
            for substitution in substitutions {
                specialize_checked_substitution(substitution, bindings);
            }
        }
        IrCheckedOperation::PropertyRead { substitutions, .. }
        | IrCheckedOperation::PropertyWrite { substitutions, .. } => {
            for substitution in substitutions {
                specialize_checked_substitution(substitution, bindings);
            }
        }
        IrCheckedOperation::StaticCStructEntry {
            parameters,
            result,
            function_result,
            ..
        } => {
            specialize_tys(parameters, bindings);
            specialize_ty(result, bindings);
            specialize_ty(function_result, bindings);
        }
        IrCheckedOperation::ForeignStructCall {
            parameters, result, ..
        }
        | IrCheckedOperation::IndirectCCall {
            parameters, result, ..
        } => {
            specialize_tys(parameters, bindings);
            specialize_ty(result, bindings);
        }
        IrCheckedOperation::ExternalPropertyRead {
            parameters,
            result,
            substitutions,
            source_receiver,
            ..
        }
        | IrCheckedOperation::ExternalPropertyWrite {
            parameters,
            result,
            substitutions,
            source_receiver,
            ..
        } => {
            specialize_tys(parameters, bindings);
            specialize_ty(result, bindings);
            specialize_optional_ty(source_receiver, bindings);
            for substitution in substitutions {
                specialize_checked_substitution(substitution, bindings);
            }
        }
        IrCheckedOperation::RangeConstruction {
            start_type,
            end_type,
            result,
            ..
        } => {
            specialize_ty(start_type, bindings);
            specialize_ty(end_type, bindings);
            specialize_ty(result, bindings);
        }
        IrCheckedOperation::RangeLoop {
            variable_ty,
            counter,
            ..
        } => {
            specialize_ty(variable_ty, bindings);
            specialize_ty(counter, bindings);
        }
        IrCheckedOperation::AtomicField { .. }
        // A designated field's storage type is its class's, which no inline binding names.
        | IrCheckedOperation::FieldDesignation { .. }
        | IrCheckedOperation::AtomicFieldThrough { .. }
        | IrCheckedOperation::AtomicArrayElement { .. } => {}
        IrCheckedOperation::PropertyReference {
            target,
            substitutions,
            adaptation,
            function_type,
            ..
        } => {
            if let Some(function_type) = function_type {
                specialize_ty(function_type, bindings);
            }
            specialize_property_reference_target(target, bindings);
            for substitution in substitutions {
                specialize_checked_substitution(substitution, bindings);
            }
            specialize_reference_adaptation(adaptation, bindings);
        }
        IrCheckedOperation::LateinitFieldRead { .. }
        | IrCheckedOperation::BackingFieldRead { .. }
        | IrCheckedOperation::BackingFieldWrite { .. } => {}
    }
}

/// Whether `ty` is itself an ordinary type parameter bound to a reference type narrower than its
/// own bound: substituting that type would give the value a representation its erasure lacks. A
/// binding to another type parameter is no such type: it is the caller's own erased parameter, and
/// the copy must name it so an enclosing expansion that fixes it (to `Unit`, say) reaches this
/// value as well.
fn keeps_erased_type_parameter(
    ty: Ty,
    bindings: &HashMap<String, Ty>,
    runtime: &HashMap<String, Ty>,
) -> bool {
    let TyKind::TyParam(name, upper) = ty.non_null().kind() else {
        return false;
    };
    !runtime.contains_key(name.as_str())
        && bindings.get(name.as_str()).is_some_and(|bound| {
            bound.is_reference()
                && !bound.non_null().is_ty_param()
                && !matches!(bound.non_null(), Ty::Unit | Ty::Nothing)
                && bound.non_null() != upper.non_null()
        })
}

#[cfg(test)]
mod tests {
    use super::specialize_inline_copy;
    use crate::fir::{ExternalCallableId, FirTypeParameterRef};
    use crate::fx_hash::HashMap;
    use crate::ir::{
        clone_expression_dag, IrCheckedSubstitution, IrConst, IrExpr, IrFile,
        IrIntrinsicSuspensionPoint, IrKeptSuspensionCall, IrTypeOp,
    };
    use crate::types::Ty;

    #[test]
    fn copied_kept_suspension_call_specializes_without_aliasing_original() {
        let formal = Ty::ty_param("yieldValue::T", Ty::nullable(Ty::obj("kotlin/Any")));
        let mut ir = IrFile::default();
        let original = ir.add_expr(IrExpr::Const(IrConst::Null));
        ir.intrinsic_suspension_points.insert(
            original,
            IrIntrinsicSuspensionPoint {
                result: formal,
                kept_call: Some(Box::new(IrKeptSuspensionCall {
                    target: ExternalCallableId::from_raw(1),
                    ret: formal,
                    substitutions: vec![IrCheckedSubstitution {
                        parameter: FirTypeParameterRef::External {
                            callable: ExternalCallableId::from_raw(1),
                            ordinal: 0,
                        },
                        value: formal,
                        reified_runtime: formal,
                        reified: false,
                        additional_bounds: Vec::new(),
                    }],
                })),
            },
        );

        let (copy, _) = clone_expression_dag(&mut ir, original);
        let mut bindings = HashMap::default();
        bindings.insert("yieldValue::T".to_owned(), Ty::String);
        let runtime = HashMap::default();
        specialize_inline_copy(&mut ir, copy, &bindings, &runtime)
            .expect("copied expression specializes cleanly");

        let original_point = &ir.intrinsic_suspension_points[&original];
        assert_eq!(original_point.result, formal);
        assert_eq!(
            original_point
                .kept_call
                .as_deref()
                .expect("original kept call")
                .ret,
            formal
        );

        let copy_point = &ir.intrinsic_suspension_points[&copy];
        assert_eq!(copy_point.result, Ty::String);
        let copy_kept = copy_point.kept_call.as_deref().expect("copied kept call");
        assert_eq!(copy_kept.ret, Ty::String);
        assert_eq!(copy_kept.substitutions[0].value, Ty::String);
    }

    #[test]
    fn specializes_local_and_method_call_type_arguments() {
        let formal = Ty::ty_param("wrap::T", Ty::nullable(Ty::obj("kotlin/Any")));
        let receiver_val = Ty::obj("fixture/Holder");
        let mut ir = IrFile::default();
        let recv = ir.add_expr(IrExpr::Const(IrConst::Null));
        ir.set_logical_type(recv, receiver_val);
        let local_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(crate::ir::Callee::Local {
                function: 0,
                type_arguments: Box::new([formal]),
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        let local_defaults_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(crate::ir::Callee::LocalWithDefaults {
                function: 1,
                defaults: Box::new([0]),
                type_arguments: Box::new([formal]),
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        let method_call = ir.add_expr(IrExpr::MethodCall {
            class: 0,
            index: 0,
            receiver: recv,
            args: Vec::new(),
            type_arguments: Box::new([formal]),
        });
        let mut bindings = HashMap::default();
        bindings.insert("wrap::T".to_owned(), Ty::String);
        let runtime = HashMap::default();
        for expr in [local_call, local_defaults_call, method_call] {
            specialize_inline_copy(&mut ir, expr, &bindings, &runtime)
                .expect("generic local and method calls specialize cleanly");
        }

        let IrExpr::Call { callee, .. } = ir.expr(local_call) else {
            panic!("local call stays Call");
        };
        assert!(matches!(
            &**callee,
            crate::ir::Callee::Local { type_arguments, .. } if type_arguments.as_ref() == [Ty::String]
        ));
        let IrExpr::Call { callee, .. } = ir.expr(local_defaults_call) else {
            panic!("local defaults call stays Call");
        };
        assert!(matches!(
            &**callee,
            crate::ir::Callee::LocalWithDefaults { type_arguments, .. }
                if type_arguments.as_ref() == [Ty::String]
        ));
        let IrExpr::MethodCall { type_arguments, .. } = ir.expr(method_call) else {
            panic!("method call stays MethodCall");
        };
        assert_eq!(type_arguments.as_ref(), [Ty::String]);
    }

    #[test]
    fn a_type_parameter_cell_stays_erased_and_its_copied_accesses_convert() {
        let formal = Ty::ty_param("held::R", Ty::nullable(Ty::obj("kotlin/Any")));
        let mut ir = IrFile::default();
        let holder = ir.add_expr(IrExpr::GetValue(0));
        let value = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let read = ir.add_expr(IrExpr::RefGet {
            holder,
            elem: formal,
        });
        let write = ir.add_expr(IrExpr::RefSet {
            holder,
            elem: formal,
            value,
        });
        let mut bindings = HashMap::default();
        bindings.insert("held::R".to_owned(), Ty::Int);
        let runtime = HashMap::default();
        specialize_inline_copy(&mut ir, read, &bindings, &runtime).expect("copied read");
        specialize_inline_copy(&mut ir, write, &bindings, &runtime).expect("copied write");

        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = *ir.expr(read)
        else {
            panic!(
                "the read converts to the type argument: {:?}",
                ir.expr(read)
            )
        };
        assert_eq!(type_operand, Ty::Int);
        assert!(matches!(ir.expr(arg), IrExpr::RefGet { elem, .. } if *elem == formal));
        let IrExpr::RefSet {
            elem,
            value: stored,
            ..
        } = *ir.expr(write)
        else {
            panic!("the write stays a cell write: {:?}", ir.expr(write))
        };
        assert_eq!(elem, formal);
        assert!(matches!(
            ir.expr(stored),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } if *arg == value && *type_operand == formal
        ));
    }
}
