//! Kotlin/Native's raw pointer operations (`NativePtr`, `CPointer`).
//!
//! The platform stdlib declares them as `@TypedIntrinsic` externals without a body. The backend
//! recognizes each by its callee's exact declaration signature ([`pointer_operation`]): the
//! declaring class or package, the name, and every parameter and result type. A pointer is an
//! address in a machine word: the
//! address `0` is the null pointer, and the collector ignores a word that is not inside one of its
//! chunks, so a pointer can travel wherever a reference does without being traced.

use krusty::types::{SemanticCallableOwner, TypeName};

use super::*;

const NATIVE_PTR: &str = "kotlin/native/internal/NativePtr";

/// One raw pointer operation the platform stdlib declares without a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NativePointerOperation {
    /// `kotlinx.cinterop.interpretCPointer<T>(rawValue: NativePtr): CPointer<T>?`: the address
    /// reinterpreted as the pointer, the zero address being `null`.
    Reinterpret,
    /// `kotlinx.cinterop.interpretNullablePointed<T : NativePointed>(ptr: NativePtr): T?`: the
    /// address reinterpreted as the pointed value it is (a C struct), the zero address being
    /// `null`. A pointed value is carried as the address it stands for.
    ReinterpretPointed,
    /// `NativePtr.plus(offset: Long): NativePtr`: the address advanced by a byte offset.
    PlusLong,
    /// `NativePtr.toLong(): Long`: the address as a `Long`.
    ToLong,
    /// `kotlin.native.internal.getNativeNullPtr(): NativePtr`: the zero address.
    Null,
    /// `NativePtr.isNull(): Boolean`: whether the address is zero.
    IsNull,
}

/// The pointer operation a callee is, by its complete declaration signature: the exact declaring
/// class or package, the name, no extension receiver, and every parameter and result type.
pub(super) fn pointer_operation(
    owner: Option<SemanticCallableOwner>,
    name: &str,
    source_receiver: Option<Ty>,
    params: &[Ty],
    ret: Ty,
) -> Option<NativePointerOperation> {
    let exactly = |ty: Ty, classifier: &str| {
        !ty.is_nullable()
            && ty
                .nominal_classifier()
                .is_some_and(|name: TypeName| name.matches(classifier))
    };
    if source_receiver.is_some() {
        return None;
    }
    match (owner?, name, params) {
        (SemanticCallableOwner::Classifier(class), "plus", [offset])
            if class.matches(NATIVE_PTR) && *offset == Ty::Long && exactly(ret, NATIVE_PTR) =>
        {
            Some(NativePointerOperation::PlusLong)
        }
        (SemanticCallableOwner::Classifier(class), "toLong", [])
            if class.matches(NATIVE_PTR) && ret == Ty::Long =>
        {
            Some(NativePointerOperation::ToLong)
        }
        (SemanticCallableOwner::Classifier(class), "isNull", [])
            if class.matches(NATIVE_PTR) && ret == Ty::Boolean =>
        {
            Some(NativePointerOperation::IsNull)
        }
        (SemanticCallableOwner::Package(package), "getNativeNullPtr", [])
            if package.matches("kotlin/native/internal") && exactly(ret, NATIVE_PTR) =>
        {
            Some(NativePointerOperation::Null)
        }
        (SemanticCallableOwner::Package(package), "interpretNullablePointed", [raw])
            if package.matches("kotlinx/cinterop")
                && exactly(*raw, NATIVE_PTR)
                && ret.is_nullable()
                && ret.non_null().is_ty_param() =>
        {
            Some(NativePointerOperation::ReinterpretPointed)
        }
        (SemanticCallableOwner::Package(package), "interpretCPointer", [raw])
            if package.matches("kotlinx/cinterop")
                && exactly(*raw, NATIVE_PTR)
                && ret.is_nullable()
                && exactly(ret.non_null(), "kotlinx/cinterop/CPointer") =>
        {
            Some(NativePointerOperation::Reinterpret)
        }
        _ => None,
    }
}

impl BodyLowering<'_, '_, '_> {
    /// One authenticated pointer operation. `receiver` is the dispatch receiver of a member and
    /// `args` its arguments; the result is carried at `ret`.
    pub(super) fn native_pointer(
        &mut self,
        operation: NativePointerOperation,
        receiver: Option<u32>,
        args: &[u32],
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        match (operation, receiver, args) {
            (NativePointerOperation::Null, None, []) => {
                let zero = self.builder.ins().iconst(types::I64, 0);
                self.address_answer(zero, ret)
            }
            (
                NativePointerOperation::Reinterpret | NativePointerOperation::ReinterpretPointed,
                None,
                [operand],
            ) => {
                let Some(value) = self.address_operand(*operand)? else {
                    return Ok(None);
                };
                self.address_answer(value, ret)
            }
            (NativePointerOperation::ToLong, Some(pointer), []) => {
                let Some(value) = self.address_operand(pointer)? else {
                    return Ok(None);
                };
                self.address_answer(value, ret)
            }
            (NativePointerOperation::IsNull, Some(pointer), []) => {
                let Some(address) = self.address_operand(pointer)? else {
                    return Ok(None);
                };
                if ret != Ty::Boolean {
                    return Err(format!("a pointer null test answered as `{ret:?}`").into());
                }
                let zero = self.builder.ins().iconst(types::I64, 0);
                Ok(Some(self.builder.ins().icmp(IntCC::Equal, address, zero)))
            }
            (NativePointerOperation::PlusLong, Some(pointer), [offset]) => {
                let Some(address) = self.address_operand(pointer)? else {
                    return Ok(None);
                };
                let Some(offset) = self.coerce(*offset, Ty::Long)? else {
                    return Err("a pointer offset of `Unit`".into());
                };
                if self.terminated {
                    return Ok(None);
                }
                let sum = self.builder.ins().iadd(address, offset);
                self.address_answer(sum, ret)
            }
            _ => Err(format!("a malformed `{operation:?}` pointer operation").into()),
        }
    }

    /// One scalar read from, or written to, the address of the `NativePointed` operand
    /// (`nativeMemUtils.get<X>(mem)` and `put<X>(mem, value)`). A `NativePointed` is carried as the
    /// address it points at, so the operand is that machine word.
    pub(super) fn native_memory_access(
        &mut self,
        access: krusty::libraries::NativeMemoryAccess,
        args: &[u32],
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        use krusty::libraries::{NativeMemoryAccess, NativeMemoryScalar};
        let pointer = Ty::obj_name(krusty::types::type_name(NATIVE_PTR));
        match (access, args) {
            (NativeMemoryAccess::Read(scalar), [mem]) if ret == scalar.ty(pointer) => {
                let Some(address) = self.address_operand(*mem)? else {
                    return Ok(None);
                };
                let Some(loaded) = self.carrier(ret).clif() else {
                    return Err(format!("a native memory read of `{ret:?}`").into());
                };
                if scalar == NativeMemoryScalar::Pointer && loaded != types::I64 {
                    return Err("a native pointer read that is not one machine word".into());
                }
                Ok(Some(self.builder.ins().load(loaded, trusted(), address, 0)))
            }
            (NativeMemoryAccess::Write(scalar), [mem, value]) if ret == Ty::Unit => {
                let Some(address) = self.address_operand(*mem)? else {
                    return Ok(None);
                };
                let value_type = scalar.ty(pointer);
                let Some(value) = self.coerce(*value, value_type)? else {
                    return Err("a native memory write of `Unit`".into());
                };
                if self.terminated {
                    return Ok(None);
                }
                self.builder.ins().store(trusted(), value, address, 0);
                Ok(None)
            }
            _ => Err(format!("a malformed native memory access {access:?}").into()),
        }
    }

    /// Whether `target` reads the address a pointer class wraps: a property an address class
    /// declares whose declared type is itself an address class — `NativePtr`'s and `CPointer`'s
    /// stored address, or `CPointer.rawValue`, which is that address as a `NativePtr`. Every
    /// address class is the one machine word, so such a read is the receiver itself, at the type
    /// the declaration states.
    pub(super) fn is_address_value_read(&self, target: krusty::fir::ExternalPropertyId) -> bool {
        self.file
            .callables
            .property(target)
            .is_some_and(|property| {
                let classifiers = self.file.classifiers;
                let declared = |class| {
                    krusty::backend::address_carriers::is_declared_address_class(classifiers, class)
                };
                declared(property.owner)
                    && property.result.nominal_classifier().is_some_and(declared)
            })
    }

    /// The address a pointer is, read through the property that exposes it.
    pub(super) fn address_value_read(
        &mut self,
        receiver: u32,
        result: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(address) = self.address_operand(receiver)? else {
            return Ok(None);
        };
        self.address_answer(address, result)
    }

    /// An operand's address. The operand is carried at its own checked type, which must be one
    /// machine word: the value of a pointer, or the `Long` of an offset already converted.
    fn address_operand(&mut self, operand: u32) -> Result<Option<Value>, Unsupported> {
        let Some(ty) = self.checked_type(operand) else {
            return Err("a pointer operand without a checked type".into());
        };
        let Some(value) = self.coerce(operand, ty)? else {
            return Err("a pointer operand of `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        if self.carrier(ty).clif() != Some(types::I64) {
            return Err(format!("a pointer operand `{ty:?}` that is not one machine word").into());
        }
        Ok(Some(value))
    }

    /// `address` as the result type `ret`, which must be carried as one machine word too.
    fn address_answer(&mut self, address: Value, ret: Ty) -> Result<Option<Value>, Unsupported> {
        if self.carrier(ret).clif() != Some(types::I64) {
            return Err(format!("a pointer result `{ret:?}` that is not one machine word").into());
        }
        Ok(Some(address))
    }
}

#[cfg(test)]
mod tests {
    use super::{pointer_operation, NativePointerOperation, NATIVE_PTR};
    use krusty::types::{type_name, SemanticCallableOwner, Ty};

    fn native_ptr() -> Ty {
        Ty::obj_name(type_name(NATIVE_PTR))
    }

    fn c_pointer() -> Ty {
        Ty::nullable(Ty::obj_name(type_name("kotlinx/cinterop/CPointer")))
    }

    #[test]
    fn each_pointer_operation_is_its_complete_declaration_signature() {
        let pointer = SemanticCallableOwner::Classifier(type_name(NATIVE_PTR));
        let internal = SemanticCallableOwner::Package(type_name("kotlin/native/internal"));
        let cinterop = SemanticCallableOwner::Package(type_name("kotlinx/cinterop"));
        assert_eq!(
            pointer_operation(Some(pointer), "plus", None, &[Ty::Long], native_ptr()),
            Some(NativePointerOperation::PlusLong)
        );
        assert_eq!(
            pointer_operation(Some(pointer), "toLong", None, &[], Ty::Long),
            Some(NativePointerOperation::ToLong)
        );
        assert_eq!(
            pointer_operation(Some(internal), "getNativeNullPtr", None, &[], native_ptr()),
            Some(NativePointerOperation::Null)
        );
        assert_eq!(
            pointer_operation(Some(pointer), "isNull", None, &[], Ty::Boolean),
            Some(NativePointerOperation::IsNull)
        );
        // Another `isNull`: a different owner, a parameter, or another answer is not the test.
        assert_eq!(
            pointer_operation(Some(internal), "isNull", None, &[], Ty::Boolean),
            None
        );
        assert_eq!(
            pointer_operation(Some(pointer), "isNull", None, &[Ty::Int], Ty::Boolean),
            None
        );
        assert_eq!(
            pointer_operation(Some(pointer), "isNull", None, &[], Ty::Int),
            None
        );
        assert_eq!(
            pointer_operation(
                Some(cinterop),
                "interpretCPointer",
                None,
                &[native_ptr()],
                c_pointer()
            ),
            Some(NativePointerOperation::Reinterpret)
        );
    }

    #[test]
    fn interpreting_a_pointed_value_is_the_complete_declaration_signature() {
        let cinterop = SemanticCallableOwner::Package(type_name("kotlinx/cinterop"));
        let pointed = Ty::nullable(Ty::ty_param(
            "T",
            Ty::obj_name(type_name("kotlinx/cinterop/NativePointed")),
        ));
        assert_eq!(
            pointer_operation(
                Some(cinterop),
                "interpretNullablePointed",
                None,
                &[native_ptr()],
                pointed
            ),
            Some(NativePointerOperation::ReinterpretPointed)
        );
        // A non-null result, or a concrete class, is not the stdlib's declaration.
        assert_eq!(
            pointer_operation(
                Some(cinterop),
                "interpretNullablePointed",
                None,
                &[native_ptr()],
                pointed.non_null()
            ),
            None
        );
        assert_eq!(
            pointer_operation(
                Some(cinterop),
                "interpretNullablePointed",
                None,
                &[native_ptr()],
                c_pointer()
            ),
            None
        );
    }

    #[test]
    fn a_pointer_operation_needs_every_part_of_its_signature() {
        let pointer = SemanticCallableOwner::Classifier(type_name(NATIVE_PTR));
        let other = SemanticCallableOwner::Classifier(type_name("example/NativePtr"));
        let internal = SemanticCallableOwner::Package(type_name("kotlin/native/internal"));
        let cinterop = SemanticCallableOwner::Package(type_name("kotlinx/cinterop"));
        // Another class's same-named member.
        assert_eq!(
            pointer_operation(Some(other), "plus", None, &[Ty::Long], native_ptr()),
            None
        );
        // Another parameter or result.
        assert_eq!(
            pointer_operation(Some(pointer), "plus", None, &[Ty::Int], native_ptr()),
            None
        );
        assert_eq!(
            pointer_operation(Some(pointer), "plus", None, &[Ty::Long], Ty::Long),
            None
        );
        assert_eq!(
            pointer_operation(Some(pointer), "toLong", None, &[], Ty::Int),
            None
        );
        // An extension of the same shape.
        assert_eq!(
            pointer_operation(
                Some(internal),
                "getNativeNullPtr",
                Some(Ty::Int),
                &[],
                native_ptr()
            ),
            None
        );
        assert_eq!(
            pointer_operation(
                Some(internal),
                "getNativeNullPtr",
                None,
                &[],
                Ty::nullable(native_ptr())
            ),
            None
        );
        // A non-null result is not the stdlib's declaration.
        assert_eq!(
            pointer_operation(
                Some(cinterop),
                "interpretCPointer",
                None,
                &[native_ptr()],
                c_pointer().non_null()
            ),
            None
        );
        assert_eq!(pointer_operation(None, "toLong", None, &[], Ty::Long), None);
    }
}
