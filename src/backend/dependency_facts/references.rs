//! Every dependency identity one checked file's IR references: in its expressions, and in the
//! checked side tables that carry a selected dependency declaration beside them. The expression
//! walk is exhaustive on purpose, so a new node that carries an identity fails to compile here
//! instead of leaving its declaration without a frozen fact.

use super::first_seen_set::FirstSeenSet;

use crate::fir::{
    ExternalCallableId, ExternalPropertyId, FirCallTarget, FirPropertyReferenceTarget,
    FirPropertyTarget, ResolvedFunctionOverrideTarget, ResolvedPropertyOverrideTarget,
};
use crate::ir::{
    Callee, IrCallableReferenceTarget, IrCheckedConstructorTarget, IrCheckedOperation, IrExpr,
    IrFile, IrProgressionSource,
};

/// The dependency callables and properties one checked file names, each once.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct ReferencedDependencies {
    pub callables: FirstSeenSet<ExternalCallableId>,
    pub properties: FirstSeenSet<ExternalPropertyId>,
    /// Implemented/inherited SAM declarations are header evidence, not calls of their bodies.
    pub sam_declarations: FirstSeenSet<ExternalCallableId>,
}

pub fn referenced_dependencies(ir: &IrFile) -> ReferencedDependencies {
    let mut referenced = ReferencedDependencies::default();
    for expression in &ir.exprs {
        referenced.expression(ir, expression);
    }
    for expression in crate::ir::emitted_body_roots(ir)
        .into_iter()
        .flat_map(|root| crate::ir::value_namespace_expressions(ir, root))
    {
        if let IrExpr::Lambda {
            sam: Some(target), ..
        } = ir.expr(expression)
        {
            for method in std::iter::once(Some(target.method_target)).chain(
                target
                    .dispatch_methods
                    .iter()
                    .chain(&target.default_methods)
                    .map(|frame| frame.method),
            ) {
                if let Some(crate::ir::IrSamMethod::External(identity)) = method {
                    referenced.sam_declarations.insert(identity);
                }
            }
        }
    }
    referenced.callables.extend(
        ir.external_super_constructors
            .values()
            .chain(ir.external_secondary_super_constructors.values())
            .map(|target| target.declaration),
    );
    for edge in ir.function_overrides.values().flatten() {
        referenced.function_override(edge.implementation);
        referenced.function_override(edge.overridden);
    }
    for &function in ir.checked_callable_functions.values() {
        if let Some(provider) = ir.inherited_param_default_provider(function) {
            referenced.function_override(provider);
        }
    }
    for edge in ir.property_overrides.values().flatten() {
        if let Some(implementation) = edge.implementation.checked() {
            referenced.property_override(implementation);
        }
        referenced.property_override(edge.overridden);
    }
    for default in ir.inherited_defaults.values().flatten() {
        // Annotation origin is declaration evidence only. It freezes an exact method header;
        // executable dependency roots continue to come from `default.body` and emitted calls.
        if let Some(origin) = default.annotation_origin {
            match origin {
                crate::fir::InheritedDefaultAnnotationOrigin::Function(target) => {
                    referenced.function_override(target)
                }
                crate::fir::InheritedDefaultAnnotationOrigin::Getter(target)
                | crate::fir::InheritedDefaultAnnotationOrigin::Setter(target) => {
                    referenced.property_override(target)
                }
            }
        }
        match default.body {
            crate::fir::InheritedDefaultBody::DependencyInterfaceMethod(declaration)
            | crate::fir::InheritedDefaultBody::DependencyHolder(declaration) => {
                referenced.callables.insert(declaration);
            }
            crate::fir::InheritedDefaultBody::Module
            | crate::fir::InheritedDefaultBody::JavaDefaultMethod => {}
        }
    }
    for plan in ir
        .checked_properties
        .values()
        .filter_map(|property| property.delegate_plan.as_ref())
    {
        for call in plan
            .provide_delegate
            .iter()
            .chain([&plan.get_value])
            .chain(&plan.set_value)
        {
            referenced.call_target(&call.target);
        }
    }
    // Retained suspension primitive calls sit on the suspension-point table rather than `ir.exprs`.
    referenced.callables.extend(
        ir.intrinsic_suspension_points
            .values()
            .filter_map(|point| point.kept_call.as_deref())
            .map(|kept| kept.target),
    );
    referenced
}

/// Exact dependency declarations selected by semantic `super` calls. Target plugins may append
/// these calls after the ordinary handoff inventory was frozen, so the JVM boundary re-reads this
/// narrow carrier once plugin output is final.
pub(super) fn external_super_callables(ir: &IrFile) -> FirstSeenSet<ExternalCallableId> {
    ir.exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Super {
                declaration: Some(ResolvedFunctionOverrideTarget::External(declaration)),
                ..
            } = &**call_callee =>
            {
                Some(*declaration)
            }
            _ => None,
        })
        .collect()
}

impl ReferencedDependencies {
    fn expression(&mut self, ir: &IrFile, expression: &IrExpr) {
        match expression {
            IrExpr::Call { callee, .. } => self.callee(callee),
            IrExpr::New {
                external_target, ..
            } => self.callables.extend(*external_target),
            IrExpr::CallableReference(reference) => match &reference.target {
                IrCallableReferenceTarget::Constructor {
                    declaration: crate::ir::IrConstructorReferenceDeclaration::External(declaration),
                    ..
                } => {
                    self.callables.insert(*declaration);
                }
                IrCallableReferenceTarget::External { declaration, .. } => {
                    self.callables.insert(*declaration);
                }
                IrCallableReferenceTarget::Property(property) => {
                    self.property_reference(&property.target);
                }
                IrCallableReferenceTarget::Module(_)
                | IrCallableReferenceTarget::Constructor { .. }
                | IrCallableReferenceTarget::Local { .. }
                | IrCallableReferenceTarget::FunctionValueConversion { .. }
                | IrCallableReferenceTarget::FunctionInvoke
                | IrCallableReferenceTarget::Classifier { .. } => {}
            },
            IrExpr::Checked(operation) => self.checked(operation),
            // A local delegated access carries expression templates selected by the frontend.
            // Walk every operand explicitly so dependency identities used by a delegate, an
            // optional dispatch receiver, or a setter value remain frozen even if expression
            // storage stops being a flat all-nodes arena.
            IrExpr::LocalDelegateAccess(access) => {
                self.expression(ir, ir.expr(access.delegate));
                if let Some(receiver) = access.dispatch_receiver {
                    self.expression(ir, ir.expr(receiver));
                }
                if let Some(value) = access.value {
                    self.expression(ir, ir.expr(value));
                }
            }
            // Equality carries no declaration identity itself, but both operands are ordinary IR
            // expressions and may carry one. Visit them explicitly so this exhaustive inventory
            // remains correct if expression storage stops being a flat all-nodes arena.
            IrExpr::Equality { lhs, rhs, .. } => {
                self.expression(ir, ir.expr(*lhs));
                self.expression(ir, ir.expr(*rhs));
            }
            IrExpr::Const(_)
            | IrExpr::BottomValue { .. }
            | IrExpr::ClassConst { .. }
            | IrExpr::KClassLiteral { .. }
            | IrExpr::LocalPropertyReference { .. }
            | IrExpr::SingletonValue { .. }
            | IrExpr::GetValue(_)
            | IrExpr::SetValue { .. }
            | IrExpr::SetFrameResult { .. }
            | IrExpr::PluginPlaceholder { .. }
            | IrExpr::Return(_)
            | IrExpr::Block { .. }
            | IrExpr::When { .. }
            | IrExpr::TypeOp { .. }
            | IrExpr::While { .. }
            | IrExpr::Break { .. }
            | IrExpr::Continue { .. }
            | IrExpr::Variable { .. }
            | IrExpr::PrimitiveBinOp { .. }
            | IrExpr::PrimitiveNeg { .. }
            | IrExpr::StringConcat(..)
            // A backend-realized property access; before the handoff a dependency property
            // access is still an `ExternalPropertyRead`/`ExternalPropertyWrite` operation.
            | IrExpr::PropertyRead { .. }
            | IrExpr::PropertyWrite { .. }
            | IrExpr::EnclosingInstance { .. }
            | IrExpr::GetField { .. }
            | IrExpr::LateinitInitialized { .. }
            | IrExpr::SetField { .. }
            | IrExpr::GetStatic(_)
            | IrExpr::SetStatic { .. }
            | IrExpr::MethodCall { .. }
            | IrExpr::EnumEntry { .. }
            | IrExpr::StaticInstance { .. }
            | IrExpr::ExternalStaticField { .. }
            | IrExpr::EnumValues { .. }
            | IrExpr::EnumValueOf { .. }
            | IrExpr::EnumEntries { .. }
            | IrExpr::EnumConstant { .. }
            | IrExpr::EnumAllocation { .. }
        | IrExpr::RunClassActivation(_)
            | IrExpr::EnumEntriesList { .. }
            | IrExpr::NoSuchEnumConstant { .. }
            | IrExpr::EnumSwitchOrdinal { .. }
            | IrExpr::EnumSwitchKey { .. }
            | IrExpr::ReifiedClassMarker { .. }
            | IrExpr::ReifiedTypeOp { .. }
            // Debug-frame provenance names no dependency declaration.
            | IrExpr::InlineFrameMarker
            | IrExpr::Lambda { .. }
            | IrExpr::LocalClassDeclaration(_)
            | IrExpr::UnitInstance
            | IrExpr::NoResult
            | IrExpr::CurrentContinuation
            | IrExpr::AbsentArgument { .. }
            | IrExpr::InvokeFunction { .. }
            | IrExpr::NotNullAssert { .. }
            | IrExpr::LateinitCheck { .. }
            | IrExpr::ExternalStaticInstance { .. }
            | IrExpr::RefNew { .. }
            | IrExpr::RefGet { .. }
            | IrExpr::RefSet { .. }
            | IrExpr::Throw { .. }
            | IrExpr::Vararg { .. }
            | IrExpr::NewArray { .. }
            | IrExpr::Try { .. }
            // This marker names a constructor value slot, not a dependency declaration.
            | IrExpr::ForwardedSuperArgument { .. } => {}
        }
    }

    fn callee(&mut self, callee: &Callee) {
        match callee {
            Callee::External {
                target,
                default_provider,
                ..
            } => {
                self.callables.insert(*target);
                self.callables.extend(*default_provider);
            }
            Callee::ModuleWithDefaults {
                default_provider, ..
            } => self.function_override(*default_provider),
            Callee::Super {
                declaration: Some(ResolvedFunctionOverrideTarget::External(declaration)),
                ..
            } => {
                self.callables.insert(*declaration);
            }
            // A library body that holds an enum reflection operation is serialized as the call of
            // this declaration.
            Callee::Intrinsic { operation, .. } => {
                if let Some((_, identity)) = operation.enum_reflection_call() {
                    self.callables.insert(identity);
                }
            }
            Callee::Local { .. }
            | Callee::ClassStatic { .. }
            | Callee::ClassStaticWithDefaults { .. }
            | Callee::ClassStaticDefault { .. }
            | Callee::LocalDefault(_)
            | Callee::LocalWithDefaults { .. }
            | Callee::CrossFile { .. }
            | Callee::Module { .. }
            | Callee::ModuleDefaultEntry { .. }
            | Callee::ModuleConstructorDefaultEntry { .. }
            | Callee::DependencySupportEntry { .. }
            | Callee::Static { .. }
            | Callee::Virtual { .. }
            | Callee::Super { .. }
            | Callee::ValueClassAdapter { .. }
            | Callee::Special { .. } => {}
        }
    }

    fn checked(&mut self, operation: &IrCheckedOperation) {
        match operation {
            IrCheckedOperation::ConstructorDelegation { target, .. } => match target {
                IrCheckedConstructorTarget::External { declaration, .. } => {
                    self.callables.insert(*declaration);
                }
                IrCheckedConstructorTarget::Module(_) => {}
            },
            IrCheckedOperation::ExternalPropertyRead { target, .. }
            | IrCheckedOperation::ExternalPropertyWrite { target, .. } => {
                self.properties.insert(*target);
            }
            // A direct call names the C function it calls; one through a pointer replaces the
            // bodyless `invoke` declaration it names.
            IrCheckedOperation::ForeignStructCall {
                target,
                pointer: None,
                ..
            }
            | IrCheckedOperation::StaticCStructEntry { target, .. } => {
                self.callables.insert(*target);
            }
            IrCheckedOperation::ForeignStructCall { .. } => {}
            // The call goes through the address the pointer holds; the `invoke` declaration it
            // replaces has no body to emit.
            IrCheckedOperation::IndirectCCall { .. } => {}
            IrCheckedOperation::RangeLoop {
                source,
                unsigned_compare,
                ..
            } => {
                self.progression(source);
                self.callables
                    .extend(unsigned_compare.iter().map(|compare| compare.function));
            }
            IrCheckedOperation::PropertyReference { target, .. } => {
                self.property_reference(target);
            }
            IrCheckedOperation::RangeConstruction { declaration, .. } => {
                self.callables.extend(*declaration);
            }
            IrCheckedOperation::Call { .. }
            | IrCheckedOperation::PropertyRead { .. }
            | IrCheckedOperation::PropertyWrite { .. }
            | IrCheckedOperation::LateinitFieldRead { .. }
            | IrCheckedOperation::BackingFieldRead { .. }
            | IrCheckedOperation::BackingFieldWrite { .. }
            | IrCheckedOperation::AtomicField { .. }
            | IrCheckedOperation::FieldDesignation { .. }
            | IrCheckedOperation::AtomicFieldThrough { .. }
            | IrCheckedOperation::AtomicArrayElement { .. } => {}
        }
    }

    fn property_reference(&mut self, target: &FirPropertyReferenceTarget) {
        let FirPropertyReferenceTarget::External { getter, setter, .. } = target else {
            return;
        };
        self.property_target(getter);
        if let Some(setter) = setter {
            self.property_target(setter);
        }
    }

    fn property_target(&mut self, target: &FirPropertyTarget) {
        if let FirPropertyTarget::External { property, .. } = target {
            self.properties.insert(*property);
        }
    }

    fn progression(&mut self, source: &IrProgressionSource) {
        match source {
            IrProgressionSource::Step {
                nested,
                last_element,
                failure,
                ..
            } => {
                self.callables.insert(last_element.function);
                self.callables.insert(failure.constructor);
                self.progression(nested);
            }
            IrProgressionSource::Reversed(nested) => self.progression(nested),
            IrProgressionSource::Value {
                stepped: Some(stepped),
                ..
            } => self.progression(stepped),
            IrProgressionSource::Literal { .. }
            | IrProgressionSource::Value { .. }
            | IrProgressionSource::Indices { .. } => {}
        }
    }

    fn call_target(&mut self, target: &FirCallTarget) {
        match target {
            FirCallTarget::External {
                declaration,
                default_provider,
                ..
            } => {
                self.callables.insert(*declaration);
                self.callables.extend(*default_provider);
            }
            FirCallTarget::Module(_)
            | FirCallTarget::Intrinsic { .. }
            | FirCallTarget::Classifier { .. }
            | FirCallTarget::Super { .. } => {}
        }
    }

    fn function_override(&mut self, target: ResolvedFunctionOverrideTarget) {
        match target {
            ResolvedFunctionOverrideTarget::External(callable) => {
                self.callables.insert(callable);
            }
            ResolvedFunctionOverrideTarget::Module(_) => {}
        }
    }

    fn property_override(&mut self, target: ResolvedPropertyOverrideTarget) {
        match target {
            ResolvedPropertyOverrideTarget::External(accessor) => {
                self.callables.insert(accessor);
            }
            ResolvedPropertyOverrideTarget::Module(_) => {}
        }
    }
}
