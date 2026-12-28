//! JVM element loads and stores for the array intrinsic operations.
//!
//! The array classifiers (`IntArray`, `Array<T>`, ...) have no loadable JVM class: the provider
//! attaches `ArrayGet`/`ArraySet` to their exact element declarations, target realization turns a
//! selected call into that intrinsic, and this module only executes it as array bytecode.

use krusty::ir::{Callee, ExprId, IrExpr, IrIntrinsic, IrTypeOp};
use krusty::jvm::array_representation::{array_load_op, array_store_op};
use krusty::jvm::classfile::CodeBuilder;
use krusty::jvm::names::type_descriptor;
use krusty::types::{stored_value_ty, Ty};

use super::{box_prim_free, boxed_prim_of, ir_ty_to_jvm, unbox_prim_from_descriptor, Emitter};

/// Semantic scalar adapter for a JVM reference-array element. Unsigned values share a primitive
/// carrier with signed values but their array stores must call the Kotlin value-class box adapter.
pub(super) fn reference_array_scalar_adapter(element: Ty) -> Option<Ty> {
    element
        .non_null()
        .is_unsigned()
        .then_some(element.non_null())
        .or_else(|| boxed_prim_of(element))
}

/// Box a reference-array element that is still a JVM scalar. An element that is already the boxed
/// value, including `null`, stays as it is: a second unsigned `box-impl` does not accept a reference.
pub(super) fn box_reference_scalar(
    emitter: &mut Emitter<'_>,
    primitive: Option<Ty>,
    produced: Ty,
    code: &mut CodeBuilder,
) {
    if let Some(primitive) = primitive.filter(|_| produced.is_jvm_scalar()) {
        box_prim_free(emitter.cw, code, primitive);
    }
}

impl Emitter<'_> {
    /// The element `Ty` of an array-typed IR expression.
    pub(super) fn array_elem(&self, e: u32) -> Ty {
        self.array_operand_ty(e).array_elem().unwrap_or(Ty::Error)
    }

    /// The JVM array an array operand holds. A read of an erased slot, such as a library inline
    /// function's `T` receiver returned by `also`, still holds the checked array: kotlinc's
    /// inliner leaves that array on the stack and loads its elements without a cast, so the
    /// operand's checked type names the array.
    pub(super) fn array_operand_ty(&self, e: u32) -> Ty {
        let physical = self.value_ty(e);
        if physical.array_elem().is_some() {
            return physical;
        }
        self.ir
            .logical_type(e)
            .map(|checked| ir_ty_to_jvm(&checked))
            .filter(|checked| checked.array_elem().is_some())
            .unwrap_or(physical)
    }

    /// The result `emit_array_get` should leave. A reference consumer of a reference-array element
    /// takes the wrapper the load already pushed; unboxing it only to box it again is the identity
    /// pair kotlinc never emits. A primitive consumer still receives the scalar, so a null element
    /// throws at that unbox.
    pub(super) fn array_get_result(&self, expression: ExprId, array: ExprId) -> Ty {
        if self.boxed_scalar_reads.contains(&expression) {
            if let Some(wrapper) = self.reference_array_element_wrapper(array) {
                return wrapper;
            }
        }
        self.value_ty(expression)
    }

    /// `expression` when it reads an element that a reference array already stores as a JVM
    /// wrapper, through a coercion that only renames that scalar. Unsigned elements keep their own
    /// `box-impl` and are not this wrapper.
    pub(super) fn retained_array_element(&self, mut expression: ExprId) -> Option<ExprId> {
        loop {
            match self.ir.expr(expression) {
                IrExpr::Call {
                    callee,
                    dispatch_receiver: Some(array),
                    args,
                } if args.len() == 1
                    && matches!(
                        &**callee,
                        Callee::Intrinsic {
                            operation: IrIntrinsic::ArrayGet { .. },
                            ..
                        }
                    )
                    && self.reference_array_element_wrapper(*array).is_some() =>
                {
                    return Some(expression);
                }
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if ir_ty_to_jvm(&stored_value_ty(*type_operand)).non_null()
                    == self.value_ty(*arg).non_null()
                    && self.value_ty(*arg).is_jvm_scalar() =>
                {
                    expression = *arg;
                }
                _ => return None,
            }
        }
    }

    /// Emit `expression` as the wrapper its reference-array load already is. `None`, having emitted
    /// nothing, when it is not such a load.
    pub(super) fn emit_retained_array_element(
        &mut self,
        expression: ExprId,
        code: &mut CodeBuilder,
    ) -> Option<Ty> {
        let get = self.retained_array_element(expression)?;
        let wrapper = self.retained_array_wrapper(get)?;
        let inserted = self.boxed_scalar_reads.insert(get);
        self.emit_value(get, code);
        if inserted {
            self.boxed_scalar_reads.remove(&get);
        }
        Some(wrapper)
    }

    fn retained_array_wrapper(&self, get: ExprId) -> Option<Ty> {
        let IrExpr::Call {
            dispatch_receiver: Some(array),
            ..
        } = self.ir.expr(get)
        else {
            return None;
        };
        self.reference_array_element_wrapper(*array)
    }

    /// The wrapper a reference-array load of `array` leaves on the stack when its element is a
    /// signed primitive. `Array<Int>` is `[Ljava/lang/Integer;`; the load is that `Integer`.
    fn reference_array_element_wrapper(&self, array: ExprId) -> Option<Ty> {
        let array_ty = self.array_operand_ty(array);
        if !array_ty.is_reference_array() {
            return None;
        }
        let element = array_ty.array_elem()?;
        element.non_null().unboxed_primitive()?;
        Some(element)
    }

    pub(super) fn emit_array_get(
        &mut self,
        array: u32,
        index: u32,
        result: Ty,
        code: &mut CodeBuilder,
    ) {
        let element = self.array_elem(array);
        let reference_array = self.array_operand_ty(array).is_reference_array();
        if self.must_spill_across(index) {
            self.emit_operands(&[array, index], code);
        } else {
            self.emit_value(array, code);
            self.emit_value(index, code);
        }
        let (operation, words) = array_load_op(element, reference_array);
        code.array_load(operation, words);
        // A non-null unsigned element is the carrier its consumer compares. A nullable element is
        // the box or `null`; unboxing it would pass that `null` to `unbox-impl`.
        if let Some(primitive) = reference_array
            .then(|| reference_array_scalar_adapter(element))
            .flatten()
            .filter(|_| result.is_jvm_scalar())
        {
            let array_descriptor = type_descriptor(self.value_ty(array));
            let component = array_descriptor
                .strip_prefix('[')
                .unwrap_or("Ljava/lang/Object;");
            unbox_prim_from_descriptor(self.cw, code, component, primitive);
        }
        // `Array<UIntArray>` holds the box, and the load leaves it boxed. The value-class pass owns
        // the boundary where a consumer needs the carrier (the class's `get-pVg5ArA` receiver)
        // and leaves the box where a reference is wanted (`val a: Any = back[1]`).
    }

    /// Emit an element bound for a reference array (`aastore`) or `SpreadBuilder.add(Object)`.
    /// Both consumers accept `Ljava/lang/Object;`, so an already-boxed scalar (an erased generic
    /// call result, `FunctionN.invoke`, a retained array element/wrapper, or a smart cast from
    /// `Object`) stays in its reference slot instead of unboxing and reboxing or casting first.
    pub(super) fn emit_reference_array_element(
        &mut self,
        value: ExprId,
        code: &mut CodeBuilder,
    ) -> Ty {
        if let Some(boxed) = self.smart_cast_box_read(value) {
            return self.emit_consumed_operand(boxed, code);
        }
        let operand = self.slot_operand(value);
        self.emit_slot_operand(operand, Ty::obj("java/lang/Object"), code)
    }

    pub(super) fn emit_array_set(
        &mut self,
        array: u32,
        index: u32,
        value: u32,
        code: &mut CodeBuilder,
    ) {
        let element = self.array_elem(array);
        let reference_array = self.array_operand_ty(array).is_reference_array();
        let produced = if self.must_spill_across(index) || self.must_spill_across(value) {
            if reference_array {
                self.emit_value(array, code);
                let array_temp = self.spill_operand(array, self.value_ty(array), code);
                self.emit_value(index, code);
                let index_temp = self.spill_operand(index, self.value_ty(index), code);
                let produced = self.emit_reference_array_element(value, code);
                let value_temp = self.spill_operand(value, produced, code);
                super::load(array_temp.1, array_temp.0, code);
                super::load(index_temp.1, index_temp.0, code);
                super::load(value_temp.1, value_temp.0, code);
                self.release_operand_spills(&[array_temp, index_temp, value_temp]);
                produced
            } else {
                self.emit_operands(&[array, index, value], code);
                self.value_ty(value)
            }
        } else {
            self.emit_value(array, code);
            self.emit_value(index, code);
            if reference_array {
                self.emit_reference_array_element(value, code)
            } else {
                self.emit_value(value, code);
                self.value_ty(value)
            }
        };
        // `null` and an already-boxed value class are references. Only a carrier still on the
        // stack is passed to `box-impl`.
        let primitive = reference_array
            .then(|| reference_array_scalar_adapter(element))
            .flatten();
        box_reference_scalar(self, primitive, produced, code);
        let (operation, words) = array_store_op(element, reference_array);
        code.array_store(operation, words);
    }
}
