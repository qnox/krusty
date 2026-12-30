//! Backend-boundary realization of checked counted loops over a progression, in the shape of
//! kotlinc's `ForLoopsLowering` (`ProgressionHeaderInfo` and `ProgressionLoopHeader.buildLoop`).
//!
//! Checked FIR publishes the progression tree (a range literal, a progression value, `step`,
//! `reversed`), its lowered operands, the loop variable's identity, and bound stability in common
//! IR. A backend chooses the physical control-flow shape here, after common lowering has finished.
//! In particular, only the JVM selects the Java-like counter loop HotSpot recognizes.
//!
//! A header is built from the progression tree as kotlinc's handlers build one (`header`), and the
//! header decides the loop's shape (`loop_shape`):
//!
//! ```text
//! // the induction variable may overflow
//! if (inductionVar <= last) do { body; if (inductionVar == last) break; inductionVar += step } while (true)
//!
//! // exclusive last on a target preferring Java-like counter loops (the JVM)
//! while (inductionVar < last) { body; inductionVar += step }
//!
//! // any other bound that cannot overflow
//! if (inductionVar <= last) do { val i = inductionVar; inductionVar += step; body } while (inductionVar <= last)
//! ```
//!
//! with the comparison written `last < inductionVar` (`last <= inductionVar`) for a decreasing
//! progression, and `(step > 0 && inductionVar <= last) || (step < 0 && last <= inductionVar)`
//! when the direction is unknown.

mod contains;
mod header;
mod loop_shape;
mod membership_calls;
mod with_index;

use crate::fir::SyntheticOriginKind;
use crate::ir::{
    Callee, ExprId, IrBindingStability, IrCheckedOperation, IrConst, IrExpr, IrFile,
    IrProgressionSource, IrRuntimeFunction, IrShortCircuitKind, IrTypeOp,
};
use crate::types::Ty;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CounterLoopStyle {
    /// Keep the entry comparison at the top and the overflow guard in the update.
    PreTested,
    /// Use a top-tested Java counter loop where the induction variable cannot overflow.
    JavaLike,
}

/// Whether a target realizes the calls kotlinc's `ForLoopsLowering` inlines into an unsigned
/// loop's header as nodes of their own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeaderInlining {
    /// An unsigned value is its own representation, and the header's calls are ordinary calls.
    None,
    /// The JVM: an unsigned bound is converted to its `Int`/`Long` representation with the inline
    /// `toInt()`/`toLong()`, and `UInt.compareTo` is inlined. Each is marked as an inlined call,
    /// so the emitter applies kotlinc's line rule after an inlined call to it.
    Kotlinc,
}

/// How a target iterates `start until end step step`, which kotlinc builds as a progression value
/// because `step` needs an inclusive last.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UntilSteps {
    /// Build the progression and read its `first`, `last` and `step`, as kotlinc does.
    Built,
    /// Count it with `end - 1` as the inclusive last when checked FIR published that form and the
    /// constant end can move one down: no progression object is built.
    Counted,
}

/// How a target realizes its counted loops: each backend names its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CountedLoopPolicy {
    pub style: CounterLoopStyle,
    pub inlining: HeaderInlining,
    pub until_steps: UntilSteps,
}

/// Realize every checked range loop and every membership in a range literal. An unsigned loop
/// compares through the function resolution selected for it, called like any other external
/// declaration. `callables` holds the facts of the declarations the file's calls select, which
/// identify a membership call.
pub fn realize(
    ir: &mut IrFile,
    callables: &super::CheckedBackendCallables,
    classifiers: &dyn super::BackendClassifierSource,
    policy: CountedLoopPolicy,
) {
    let CountedLoopPolicy {
        style,
        inlining,
        until_steps,
    } = policy;
    let mut next_slot = None;
    for expression in 0..ir.exprs.len() {
        let IrExpr::Checked(checked_op) = ir.exprs[expression].clone() else {
            continue;
        };
        let IrCheckedOperation::RangeLoop {
            variable,
            variable_name,
            destructuring_container,
            variable_ty,
            counter,
            source,
            unsigned_compare,
            body,
            label,
            with_index,
        } = *checked_op
        else {
            continue;
        };
        let first_generated = ir.exprs.len();
        let inlined_call_start_line = ir.statement_line(expression as ExprId);
        let mut realizer = Realizer {
            next_slot: next_slot.unwrap_or_else(|| ir.next_value_slot()),
            ir: &mut *ir,
            callables,
            style,
            inlining,
            until_steps,
            unsigned_compare,
            inlined_calls: Vec::new(),
            inlined_call_start_line,
            represented: Vec::new(),
            derived_constants: Vec::new(),
            type_parameter_steps: Vec::new(),
        };
        let replacement = realizer.progression_loop(CountedLoop {
            variable,
            variable_name,
            destructuring_container,
            variable_ty,
            counter,
            source,
            body,
            label,
            with_index,
        });
        next_slot = Some(realizer.next_slot);
        let inlined_calls = std::mem::take(&mut realizer.inlined_calls);
        let derived_constants = std::mem::take(&mut realizer.derived_constants);
        record_generated_origins(ir, expression as ExprId, first_generated, &inlined_calls);
        // Give every node the loop generated the loop's statement line, as kotlinc's
        // `ForLoopsLowering` builds them at the loop's offsets: codegen marks each of them like any
        // other expression, showing after the body or after an inlined call has reset the line.
        if let Some(line) = inlined_call_start_line {
            record_generated_line(ir, line, first_generated);
        }
        keep_written_offsets(ir, &derived_constants);
        ir.exprs[expression] = replacement;
    }
    realize_memberships(ir, callables, classifiers, style, inlining, &mut next_slot);
}

/// The dependency declarations the memberships of `ir`'s emitted bodies call or read once
/// [`realize`] replaces their `contains` calls.
#[derive(Default)]
pub(crate) struct MembershipDependencies {
    /// An unsigned counter's `uintCompare`/`ulongCompare`, `Comparable.compareTo`.
    pub(crate) orderings: Vec<crate::fir::ExternalCallableId>,
    /// The members range membership reads: the size an `indices` range of a `Collection`, a
    /// `CharSequence` or an unsigned array ends before, and a range value's bounds.
    pub(crate) properties: Vec<crate::fir::ExternalPropertyId>,
    /// The `toUInt()`/`toULong()` a narrower unsigned operand converts with.
    pub(crate) conversions: Vec<crate::fir::ExternalCallableId>,
}

/// The declarations [`MembershipDependencies`] names: the same recognition, taken before
/// realization so they are frozen as dependency edges with the file's other calls.
pub(crate) fn membership_dependencies(
    ir: &IrFile,
    callables: &super::CheckedBackendCallables,
    classifiers: &dyn super::BackendClassifierSource,
) -> MembershipDependencies {
    let mut dependencies = MembershipDependencies::default();
    let expressions: Vec<_> = crate::ir::emitted_body_roots(ir)
        .into_iter()
        .flat_map(|root| crate::ir::value_namespace_expressions(ir, root))
        .collect();
    for &expression in &expressions {
        if let IrExpr::Checked(checked_op) = ir.expr(expression) {
            if let IrCheckedOperation::RangeLoop {
                counter, source, ..
            } = &**checked_op
            {
                range_loop_unsigned_widenings(ir, source, *counter, &mut dependencies.conversions);
            }
        }
    }
    let calls = expressions.into_iter().filter_map(|expression| {
        membership_calls::recognize(ir, callables, classifiers, expression)
    });
    for call in calls {
        match call.test {
            membership_calls::MembershipTest::Scalar(membership) => {
                dependencies.orderings.extend(
                    ir.range_runtime
                        .unsigned_compare(membership.comparison)
                        .map(|compare| compare.function),
                );
                dependencies.conversions.extend(
                    contains::unsigned_conversions(ir, &membership)
                        .into_iter()
                        .map(|conversion| conversion.function),
                );
            }
            membership_calls::MembershipTest::Element(_) => {}
            membership_calls::MembershipTest::Comparable(_) => dependencies.orderings.extend(
                ir.range_runtime
                    .comparable_compare_to
                    .as_ref()
                    .map(|compare| compare.function),
            ),
            membership_calls::MembershipTest::Indices(membership) => {
                if let membership_calls::IndicesBound::Member { property, .. } = membership.bound {
                    dependencies.properties.push(property.property);
                }
            }
            membership_calls::MembershipTest::Value(membership) => {
                dependencies.properties.extend([
                    membership.bounds.first.property,
                    membership.bounds.last.property,
                ]);
                dependencies.orderings.extend(
                    ir.range_runtime
                        .unsigned_compare(membership.comparison)
                        .map(|compare| compare.function),
                );
                dependencies.conversions.extend(
                    unsigned_widening(ir, membership.value, membership.comparison)
                        .map(|conversion| conversion.function),
                );
                for bound in [membership.bounds.first, membership.bounds.last] {
                    dependencies.conversions.extend(
                        ir.range_runtime
                            .unsigned_widening(bound.ty, membership.comparison)
                            .map(|widening| widening.function),
                    );
                }
            }
        }
    }
    dependencies
}

/// Realize every checked membership test in a range literal as kotlinc's `RangeContainsLowering`
/// does. An unsigned one orders its operands with the inline `compareTo`, whose body is the
/// provider-selected comparison carried by checked IR.
fn realize_memberships(
    ir: &mut IrFile,
    callables: &super::CheckedBackendCallables,
    classifiers: &dyn super::BackendClassifierSource,
    style: CounterLoopStyle,
    inlining: HeaderInlining,
    next_slot: &mut Option<u32>,
) {
    for expression in 0..ir.exprs.len() {
        if let Some(call) =
            membership_calls::recognize(ir, callables, classifiers, expression as ExprId)
        {
            let first_generated = ir.exprs.len();
            let unsigned_compare = match &call.test {
                membership_calls::MembershipTest::Scalar(membership) => ir
                    .range_runtime
                    .unsigned_compare(membership.comparison)
                    .cloned(),
                membership_calls::MembershipTest::Value(membership) => ir
                    .range_runtime
                    .unsigned_compare(membership.comparison)
                    .cloned(),
                _ => None,
            };
            let compare_to = ir.range_runtime.comparable_compare_to.clone();
            let inlined_call_start_line = ir.source_line(expression as ExprId);
            let mut realizer = Realizer {
                next_slot: next_slot.unwrap_or_else(|| ir.next_value_slot()),
                ir: &mut *ir,
                callables,
                style,
                inlining,
                until_steps: UntilSteps::Built,
                unsigned_compare,
                inlined_calls: Vec::new(),
                inlined_call_start_line,
                represented: Vec::new(),
                derived_constants: Vec::new(),
                type_parameter_steps: Vec::new(),
            };
            let contains = match &call.test {
                membership_calls::MembershipTest::Scalar(membership) => {
                    realizer.range_contains(membership)
                }
                membership_calls::MembershipTest::Element(membership) => {
                    realizer.element_contains(membership)
                }
                membership_calls::MembershipTest::Indices(membership) => {
                    realizer.indices_contains(membership)
                }
                membership_calls::MembershipTest::Value(membership) => {
                    realizer.value_contains(membership)
                }
                membership_calls::MembershipTest::Comparable(membership) => realizer
                    .comparable_range_contains(
                        membership,
                        compare_to
                            .as_ref()
                            .expect("a comparable membership is recognized with its compareTo"),
                    ),
            };
            *next_slot = Some(realizer.next_slot);
            let inlined_calls = std::mem::take(&mut realizer.inlined_calls);
            let derived_constants = std::mem::take(&mut realizer.derived_constants);
            // The call no longer builds its range; no use of the literal remains.
            if let Some(literal) = call.literal {
                ir.exprs[literal as usize] = IrExpr::Const(IrConst::Boolean(false));
            }
            finish_membership(
                ir,
                expression as ExprId,
                contains,
                first_generated,
                &inlined_calls,
                &derived_constants,
            );
        }
    }
}

/// Put a realized membership test in place of its `contains` call, and give the generated nodes
/// the membership's origin and line. An `!in` keeps its own negation of the call.
fn finish_membership(
    ir: &mut IrFile,
    expression: ExprId,
    contains: IrExpr,
    first_generated: usize,
    inlined_calls: &[ExprId],
    derived_constants: &[DerivedConstant],
) {
    ir.exprs[expression as usize] = contains;
    record_generated_origins(ir, expression, first_generated, inlined_calls);
    if let Some(line) = ir.source_line(expression) {
        record_generated_line(ir, line, first_generated);
    }
    keep_written_offsets(ir, derived_constants);
}

/// The checked pieces of one counted loop.
struct CountedLoop {
    variable: u32,
    variable_name: Option<Box<str>>,
    destructuring_container: bool,
    variable_ty: Ty,
    counter: Ty,
    source: IrProgressionSource,
    body: ExprId,
    label: String,
    with_index: Option<crate::ir::IrLoopIndex>,
}

/// A header operand and whether its value can change while the loop runs
/// (`canChangeValueDuringExecution`), which decides whether it is copied to a temporary.
#[derive(Clone, Copy)]
struct Operand {
    value: ExprId,
    can_change: bool,
}

impl Operand {
    fn stable(value: ExprId) -> Self {
        Self {
            value,
            can_change: false,
        }
    }
}

/// The IR file being rewritten, the target's loop style and header inlining, the next free value
/// slot, the
/// comparison the loop being realized orders an unsigned counter with, the nodes realizing a call
/// kotlinc inlines, and the unsigned values the header already holds in their `Int`/`Long`
/// representation.
struct Realizer<'a> {
    ir: &'a mut IrFile,
    callables: &'a super::CheckedBackendCallables,
    style: CounterLoopStyle,
    inlining: HeaderInlining,
    until_steps: UntilSteps,
    next_slot: u32,
    unsigned_compare: Option<IrRuntimeFunction>,
    inlined_calls: Vec<ExprId>,
    inlined_call_start_line: Option<u32>,
    represented: Vec<ExprId>,
    /// Constants built from a written constant, which keep its source offsets.
    derived_constants: Vec<DerivedConstant>,
    /// Step values of built headers whose written argument has a type parameter's type.
    type_parameter_steps: Vec<ExprId>,
}

/// A constant a lowering built from a written one: an inclusive bound moved to its exclusive
/// neighbour (`convertIrConst`) or a bound converted to the comparison type (`castIfNecessary`).
/// kotlinc builds either with `IrConstImpl(startOffset, endOffset, ...)` of the written constant,
/// so codegen marks the written constant's line where it is loaded, not the line of the
/// construct the lowering generated it for.
#[derive(Clone, Copy)]
struct DerivedConstant {
    written: ExprId,
    built: ExprId,
}

impl Realizer<'_> {
    fn add(&mut self, expression: IrExpr) -> ExprId {
        self.ir.add_expr(expression)
    }

    /// A value node whose checked type this realizer decides, recorded as lowering records one.
    fn add_checked(&mut self, expression: IrExpr, ty: Ty) -> ExprId {
        let id = self.add(expression);
        self.ir.set_logical_type(id, ty);
        id
    }

    /// Record that `built` is a constant derived from `written`, at its source offsets.
    fn derived_constant(&mut self, written: ExprId, built: ExprId) -> ExprId {
        self.derived_constants
            .push(DerivedConstant { written, built });
        built
    }

    /// A second use of a leaf operand (a constant or a value read) as its own node.
    fn reread(&mut self, expression: ExprId) -> ExprId {
        let copy = self.ir.expr(expression).clone();
        let copy = self.add(copy);
        if let Some(ty) = self.ir.checked_type(expression) {
            self.ir.set_logical_type(copy, ty);
        }
        self.keep_representation(expression, copy);
        copy
    }

    /// A read of a value the header holds in its `Int`/`Long` representation is in it too, as
    /// kotlinc's temporary takes the type of what it stores.
    fn keep_representation(&mut self, value: ExprId, read: ExprId) {
        if self.represented.contains(&value) {
            self.represented.push(read);
        }
    }

    fn allocate_temporary(&mut self) -> u32 {
        let slot = self.next_slot;
        self.next_slot = slot
            .checked_add(1)
            .expect("counted-loop temporary index exceeds u32");
        slot
    }

    /// `createLoopTemporaryVariableIfNecessary`: an operand that cannot change while the loop runs
    /// is re-read where it is used; anything else is copied to a temporary first.
    fn loop_temporary(
        &mut self,
        operand: Operand,
        ty: Ty,
        statements: &mut Vec<ExprId>,
    ) -> (Option<u32>, ExprId) {
        if !operand.can_change {
            return (None, operand.value);
        }
        // kotlinc's temporary takes the type of what it stores.
        let ty = if ty == Ty::Char && self.is_in_step_type(operand.value) {
            Ty::Int
        } else {
            ty
        };
        let slot = self.allocate_temporary();
        let declaration = self.add(IrExpr::Variable {
            index: slot,
            ty,
            init: Some(operand.value),
            named: false,
        });
        statements.push(declaration);
        let read = self.add_checked(IrExpr::GetValue(slot), ty);
        self.keep_representation(operand.value, read);
        (Some(slot), read)
    }

    /// The type a temporary holds a loop bound in: its own operand type (`UByte`, `UShort`,
    /// `Byte`, `Short`, `Int` for a `Long` progression), or the `Int` carrier a `Char` step last
    /// already lives in.
    fn bound_storage_type(&self, value: ExprId, fallback: Ty) -> Ty {
        if fallback == Ty::Char && self.is_in_step_type(value) {
            return Ty::Int;
        }
        self.ir
            .checked_type(value)
            .map(Ty::range_operand_bound)
            .filter(|ty| ty.is_numeric_or_char() || ty.is_unsigned())
            .unwrap_or(fallback)
    }

    /// The loop variable's declaration, carrying its source name when it is named.
    fn loop_variable_declaration(
        &mut self,
        variable: u32,
        name: Option<&str>,
        ty: Ty,
        initializer: ExprId,
        named: bool,
    ) -> ExprId {
        let declaration = self.add(IrExpr::Variable {
            index: variable,
            ty,
            init: Some(initializer),
            named,
        });
        if let Some(name) = name {
            self.ir.value_names.insert(declaration, name.to_owned());
        }
        declaration
    }

    /// A header operand read from a checked bound: a constant converts to `ty` at once; a non-constant
    /// keeps its own operand type so any temporary declared by `StepHandler` holds the narrower bound
    /// (`UByte`, `UShort`, `Byte`, `Short`, `Int` for `Long`) and widens only where consumed. A stable
    /// read of a local cannot change while the loop runs.
    fn bound_operand(&mut self, bound: ExprId, ty: Ty) -> Operand {
        if constant_bound(self.ir, bound).is_some() {
            return Operand::stable(self.range_bound(bound, ty));
        }
        let stable = self.ir.binding_read_stability.get(&bound)
            == Some(&IrBindingStability::Stable)
            && matches!(self.ir.expr(bound), IrExpr::GetValue(_));
        Operand {
            value: bound,
            can_change: !stable,
        }
    }

    /// The step operand passed to `.step(...)`: always normalized to `step_ty`.
    pub(super) fn step_operand(&mut self, step: ExprId, step_ty: Ty) -> Operand {
        let stable = constant_bound(self.ir, step).is_some()
            || (self.ir.binding_read_stability.get(&step) == Some(&IrBindingStability::Stable)
                && self.ir.logical_type(step).map(Ty::through_scalar_bound) == Some(step_ty)
                && matches!(self.ir.expr(step), IrExpr::GetValue(_)));
        Operand {
            value: self.range_bound(step, step_ty),
            can_change: !stable,
        }
    }

    fn range_bound(&mut self, expression: ExprId, target: Ty) -> ExprId {
        // A constant already of the target type needs no conversion (`ifeq` against `0u`, and
        // `element_value` must preserve identity on constants already converted by the header).
        if matches!(
            self.ir.expr(expression),
            IrExpr::Const(constant) if constant.checked_type() == target
        ) {
            return expression;
        }
        if let Some(written) = constant_node(self.ir, expression) {
            if let Some(constant) = constant_bound(self.ir, written) {
                let converted = if !is_unsigned(target) {
                    Some(&constant)
                        .filter(|c| !matches!(c, IrConst::UInt(_) | IrConst::ULong(_)))
                        .and_then(|c| converted_constant(c, target))
                } else if target == Ty::UInt {
                    match constant {
                        IrConst::UByte(value) => Some(IrConst::UInt(u32::from(value))),
                        IrConst::UShort(value) => Some(IrConst::UInt(u32::from(value))),
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some(converted) = converted {
                    let converted = self.add_checked(IrExpr::Const(converted), target);
                    return self.derived_constant(written, converted);
                }
            }
        }
        if self.ir.checked_type(expression) == Some(target)
            && !(target == Ty::Char && self.is_in_step_type(expression))
        {
            return expression;
        }
        if self.inlining == HeaderInlining::Kotlinc {
            if let Some((widening, widened_ty)) =
                unsigned_loop_bound_widening(self.ir, expression, target)
                    .map(|(widening, ty)| (widening.clone(), ty))
            {
                let widened = self.widen_unsigned_operand(expression, &widening);
                if widened_ty == target {
                    return widened;
                }
                let coerced = self.add_checked(
                    IrExpr::type_op(IrTypeOp::ImplicitCoercion, widened, target),
                    target,
                );
                self.represented.push(coerced);
                return coerced;
            }
        }
        let actual = self.ir.checked_type(expression);
        self.add_checked(
            IrExpr::implicit_coercion(expression, actual, target),
            target,
        )
    }

    pub(super) fn widen_unsigned_operand(
        &mut self,
        operand: ExprId,
        widening: &IrRuntimeFunction,
    ) -> ExprId {
        // The selected member's receiver is the unsigned class itself, so a `T : UInt`
        // operand is the member's receiver as that bound.
        if let Some(bound) = self.ir.checked_type(operand).map(Ty::range_operand_bound) {
            self.ir.set_logical_type(operand, bound);
        }
        self.runtime_member_call(widening, operand)
    }

    /// `asElementType` of an unsigned bound: kotlinc converts a `UInt`/`ULong` value to its
    /// `Int`/`Long` representation with the inline `toInt()`/`toLong()`, folds a constant instead,
    /// and needs no conversion of a value already in that representation. The conversion is the
    /// identity on the JVM, so its node carries only the provenance of that inlined call.
    fn element_representation(&mut self, value: ExprId, ty: Ty) -> ExprId {
        if self.inlining == HeaderInlining::None
            || !is_unsigned(ty)
            || constant_bound(self.ir, value).is_some()
            || self.represented.contains(&value)
        {
            return value;
        }
        let converted = self.add(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, ty));
        self.inlined_call(converted);
        converted
    }

    /// Converts a stored bound value into the counter's type (widening narrower bounds first) and
    /// then into its JVM signed representation when unsigned.
    pub(super) fn bound_as_counter(&mut self, value: ExprId, ty: Ty) -> ExprId {
        if ty == Ty::Char && self.is_in_step_type(value) {
            return value;
        }
        let value = self.range_bound(value, ty);
        self.element_representation(value, ty)
    }

    /// A `Char` bound the header holds as the `Int` it was computed in (`asElementType`): the
    /// loop's own variables narrow it where they are declared.
    fn element_value(&mut self, value: ExprId, ty: Ty) -> ExprId {
        if ty == Ty::Char && self.is_in_step_type(value) {
            self.range_bound(value, ty)
        } else {
            self.bound_as_counter(value, ty)
        }
    }

    /// Record that a `Char` bound is held as the `Int` it was computed in.
    fn in_step_type(&mut self, value: ExprId) {
        self.represented.push(value);
    }

    fn is_in_step_type(&self, value: ExprId) -> bool {
        self.represented.contains(&value)
    }

    /// Mark `call` as one kotlinc inlines, where the target realizes those as such, recording
    /// its construct's start line on creation.
    fn inlined_call(&mut self, call: ExprId) {
        if self.inlining == HeaderInlining::Kotlinc {
            if let Some(line) = self.inlined_call_start_line {
                self.ir.set_start_line_if_absent(call, line);
            }
            self.inlined_calls.push(call);
        }
    }

    /// Record that `value` is already in its `Int`/`Long` representation, where the target
    /// converts unsigned bounds to it.
    fn in_representation(&mut self, value: ExprId) {
        if self.inlining == HeaderInlining::Kotlinc {
            self.represented.push(value);
        }
    }

    /// A call of a runtime function resolution selected, realized by the backend like any other
    /// call of that external declaration.
    fn runtime_call(&mut self, function: &IrRuntimeFunction, args: Vec<ExprId>) -> ExprId {
        self.add_checked(
            IrExpr::Call {
                callee: Box::new(Callee::External {
                    delegated_forwarder: None,
                    target: function.function,
                    default_provider: None,
                    params: function.parameters.clone(),
                    ret: function.result,
                    substitutions: Vec::new(),
                    defaults: Vec::new(),
                    extension_receiver_parameter: None,
                    operator: None,
                }),
                dispatch_receiver: None,
                args,
            },
            function.result,
        )
    }

    /// A call of a member function resolution selected, on `receiver`.
    fn runtime_member_call(&mut self, function: &IrRuntimeFunction, receiver: ExprId) -> ExprId {
        member_call(self.ir, function, receiver)
    }

    fn short_circuit(&mut self, kind: IrShortCircuitKind, lhs: ExprId, rhs: ExprId) -> ExprId {
        let branches = match kind {
            IrShortCircuitKind::And => {
                let false_value = self.add(IrExpr::Const(IrConst::Boolean(false)));
                vec![(Some(lhs), rhs), (None, false_value)]
            }
            IrShortCircuitKind::Or => {
                let true_value = self.add(IrExpr::Const(IrConst::Boolean(true)));
                vec![(Some(lhs), true_value), (None, rhs)]
            }
        };
        let when = self.add_checked(
            IrExpr::When {
                branches,
                origin: crate::ir::IrWhenOrigin::Synthesized,
            },
            Ty::Boolean,
        );
        self.ir.short_circuits.insert(when, kind);
        when
    }
}

fn integral_value(constant: &IrConst) -> Option<i64> {
    match *constant {
        IrConst::Byte(value) => Some(i64::from(value)),
        IrConst::Short(value) => Some(i64::from(value)),
        IrConst::Int(value) => Some(i64::from(value)),
        IrConst::Long(value) => Some(value),
        IrConst::Char(value) => Some(i64::from(value)),
        IrConst::UInt(value) => Some(i64::from(value)),
        IrConst::ULong(value) => Some(value as i64),
        _ => None,
    }
}

/// The constant under an implicit numeric coercion, which is how a lowered literal bound arrives.
fn constant_bound(ir: &IrFile, expression: ExprId) -> Option<IrConst> {
    match ir.expr(constant_node(ir, expression)?) {
        IrExpr::Const(constant) => Some(constant.clone()),
        _ => None,
    }
}

/// A numeric constant as the same value of `target`.
pub(super) fn converted_constant(constant: &IrConst, target: Ty) -> Option<IrConst> {
    let floating = match *constant {
        IrConst::Float(value) => Some(f64::from(value)),
        IrConst::Double(value) => Some(value),
        _ => None,
    };
    let integral = integral_value(constant);
    Some(match target {
        Ty::Int => IrConst::Int(integral? as i32),
        Ty::Long => IrConst::Long(integral?),
        Ty::Char => IrConst::Char(integral? as u16),
        Ty::Float => IrConst::Float(match floating {
            Some(value) => value as f32,
            None => integral? as f32,
        }),
        Ty::Double => IrConst::Double(floating.or_else(|| integral.map(|v| v as f64))?),
        _ => return None,
    })
}

/// The member conversion `operand` takes to the wider unsigned `target`, as kotlinc's
/// `castIfNecessary` converts it (`UByte.toUInt()`, `UInt.toULong()`).
pub(super) fn unsigned_widening(
    ir: &IrFile,
    operand: ExprId,
    target: Ty,
) -> Option<&IrRuntimeFunction> {
    let ty = ir.checked_type(operand)?.range_operand_bound();
    if ty == target || !ty.is_unsigned() || !target.is_unsigned() {
        return None;
    }
    ir.range_runtime.unsigned_widening(ty, target)
}

/// The widening a counted-loop bound takes: kotlinc widens `UByte`/`UShort` directly to the
/// `UInt` counter's `Int` carrier (`toInt()`) so `asElementType` carries no `UInt.constructor-impl`.
fn unsigned_loop_bound_widening(
    ir: &IrFile,
    operand: ExprId,
    counter: Ty,
) -> Option<(&IrRuntimeFunction, Ty)> {
    let ty = ir.checked_type(operand)?.range_operand_bound();
    if ty == counter || !ty.is_unsigned() || !counter.is_unsigned() {
        return None;
    }
    if counter == Ty::UInt && matches!(ty, Ty::UByte | Ty::UShort) {
        return ir
            .range_runtime
            .unsigned_widening(ty, Ty::Int)
            .map(|widening| (widening, Ty::Int));
    }
    ir.range_runtime
        .unsigned_widening(ty, counter)
        .map(|widening| (widening, counter))
}

fn range_loop_unsigned_widenings(
    ir: &IrFile,
    source: &IrProgressionSource,
    counter: Ty,
    conversions: &mut Vec<crate::fir::ExternalCallableId>,
) {
    match source {
        IrProgressionSource::Literal { start, end, .. } => {
            for operand in [*start, *end] {
                if constant_bound(ir, operand).is_none() {
                    if let Some((widening, _)) = unsigned_loop_bound_widening(ir, operand, counter)
                    {
                        conversions.push(widening.function);
                    }
                }
            }
        }
        IrProgressionSource::Step { nested, .. } | IrProgressionSource::Reversed(nested) => {
            range_loop_unsigned_widenings(ir, nested, counter, conversions);
        }
        IrProgressionSource::Value { .. } | IrProgressionSource::Indices { .. } => {}
    }
}

/// The constant node an expression is, through implicit coercions.
fn constant_node(ir: &IrFile, expression: ExprId) -> Option<ExprId> {
    match ir.expr(expression) {
        IrExpr::Const(_) => Some(expression),
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } => constant_node(ir, *arg),
        _ => None,
    }
}

/// `constLongValue`.
fn constant_value(ir: &IrFile, expression: ExprId) -> Option<i64> {
    constant_bound(ir, expression)
        .as_ref()
        .and_then(integral_value)
}

fn is_unsigned(ty: Ty) -> bool {
    matches!(ty, Ty::UInt | Ty::ULong)
}

fn step_constant(step_ty: Ty, value: i64) -> IrConst {
    if step_ty == Ty::Long {
        IrConst::Long(value)
    } else {
        IrConst::Int(value as i32)
    }
}

fn record_generated_origins(
    ir: &mut IrFile,
    source: ExprId,
    first_generated: usize,
    inlined_calls: &[ExprId],
) {
    let Some(origin) = ir.fir_origins.get(&source).copied() else {
        return;
    };
    let cause = origin.fir_origin();
    for raw in first_generated..ir.exprs.len() {
        let kind = if inlined_calls.contains(&(raw as ExprId)) {
            SyntheticOriginKind::InlinedCall
        } else {
            SyntheticOriginKind::GeneratedControlFlow
        };
        ir.fir_origins.insert(
            raw as ExprId,
            crate::ir::IrNodeOrigin::Synthetic { cause, kind },
        );
    }
}

/// Give every node generated from `first_generated` on the source `line` it was built at.
/// kotlinc's `RangeContainsLowering` builds a membership's comparisons at the `in` expression's
/// offsets, so the comparison after an inlined `compareTo` marks that line at its jump.
fn record_generated_line(ir: &mut IrFile, line: u32, first_generated: usize) {
    for raw in first_generated..ir.exprs.len() {
        ir.set_source_line(raw as ExprId, line);
    }
}

/// Put each derived constant back at its written constant's source lines, after the generated
/// nodes took the construct's line.
fn keep_written_offsets(ir: &mut IrFile, derived_constants: &[DerivedConstant]) {
    for &DerivedConstant { written, built } in derived_constants {
        match ir.source_line(written) {
            Some(line) => ir.set_source_line(built, line),
            None => {
                ir.take_source_line(built);
            }
        }
        match ir.end_line(written) {
            Some(line) => ir.set_end_line(built, line),
            None => {
                ir.take_end_line(built);
            }
        }
    }
}

/// A call of the member function resolution selected, on `receiver`.
pub(super) fn member_call(
    ir: &mut IrFile,
    function: &IrRuntimeFunction,
    receiver: ExprId,
) -> ExprId {
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::External {
            delegated_forwarder: None,
            target: function.function,
            default_provider: None,
            params: function.parameters.clone(),
            ret: function.result,
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        }),
        dispatch_receiver: Some(receiver),
        args: Vec::new(),
    });
    ir.set_logical_type(call, function.result);
    // The declaration has no parameters of its own: a static realization prepends the receiver.
    ir.call_declared_params.insert(call, Box::new([]));
    ir.call_declared_ret.insert(call, function.result);
    call
}
