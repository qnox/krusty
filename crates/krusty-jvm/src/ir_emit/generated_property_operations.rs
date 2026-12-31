//! JVM realization of the generated-property equality and hash operations: a data class's
//! properties, and a value class's sole one.

use super::*;
use krusty::ir::ExprId;

impl Emitter<'_> {
    /// Emit a generated property's contribution to `hashCode`: the value class's `hashCode-impl`,
    /// `Arrays.hashCode`, a boxed scalar's static `hashCode`, or the reference's own `hashCode()`.
    pub(super) fn emit_generated_property_hash(
        &mut self,
        ty: Ty,
        value: ExprId,
        code: &mut CodeBuilder,
    ) {
        if self.emit_value_class_property_hash(ty, value, code) {
            return;
        }
        if ty.non_null().is_array() {
            self.emit_value(value, code);
            let method = krusty::jvm::array_representation::arrays_hash_code(self.cw, ty);
            code.invokestatic(method, 1, 1);
        } else if let Some(scalar) = Some(krusty::jvm::physical_type::ir_ty_to_jvm(&ty))
            .filter(|physical| physical.is_jvm_scalar() && !physical.is_nullable())
        {
            self.emit_value(value, code);
            let (owner, descriptor) = match scalar {
                Ty::Int => ("java/lang/Integer", "(I)I"),
                Ty::Short => ("java/lang/Short", "(S)I"),
                Ty::Byte => ("java/lang/Byte", "(B)I"),
                Ty::Char => ("java/lang/Character", "(C)I"),
                Ty::Boolean => ("java/lang/Boolean", "(Z)I"),
                Ty::Long => ("java/lang/Long", "(J)I"),
                Ty::Double => ("java/lang/Double", "(D)I"),
                Ty::Float => ("java/lang/Float", "(F)I"),
                _ => unreachable!("scalar data hash"),
            };
            let method = self.cw.methodref(owner, "hashCode", descriptor);
            code.invokestatic(method, slot_words(scalar) as i32, 1);
        } else {
            self.emit_value(value, code);
            let owner = generated_property_hash_owner(self.ir, self.bodies, ty)
                .expect("a checked reference property has a JVM hash owner");
            let method = self.cw.methodref(&owner, "hashCode", "()I");
            code.invokevirtual(method, 0, 1);
        }
    }

    /// Emit `equals-impl0` for an unboxed value-class field. A boxed nullable field deliberately
    /// declines so the caller compares the two boxes through ordinary reference equality semantics.
    pub(super) fn emit_value_class_property_equals(
        &mut self,
        declared: Ty,
        left: ExprId,
        right: ExprId,
        code: &mut CodeBuilder,
    ) -> bool {
        if declared.non_null().is_ty_param() {
            return false;
        }
        let Some((owner, underlying, false)) = self.value_class_property_operand(declared, left)
        else {
            return false;
        };
        self.emit_value(left, code);
        self.emit_value(right, code);
        let physical = jvm_declared_ty(&underlying);
        let descriptor = method_descriptor(&[physical, physical], Ty::Boolean);
        let method = self
            .cw
            .methodref(&owner.render(), "equals-impl0", &descriptor);
        code.invokestatic(method, slot_words(physical) as i32 * 2, 1);
        true
    }

    /// Emit the value-class `hashCode-impl`, unboxing a nullable boxed field first. The carrier is
    /// the terminal exact underlying declaration, not a one-level sibling-file approximation.
    pub(super) fn emit_value_class_property_hash(
        &mut self,
        declared: Ty,
        value: ExprId,
        code: &mut CodeBuilder,
    ) -> bool {
        if let Some((owner, carrier)) = native_unsigned_impl_target(declared) {
            self.emit_value(value, code);
            // A nullable unsigned property is held as its box, already tested for null.
            if !self.value_ty(value).is_jvm_scalar() {
                let descriptor = method_descriptor(&[], carrier);
                let method = self
                    .cw
                    .methodref(&owner.render(), "unbox-impl", &descriptor);
                code.invokevirtual(method, 0, slot_words(carrier) as i32);
            }
            let descriptor = method_descriptor(&[carrier], Ty::Int);
            let method = self
                .cw
                .methodref(&owner.render(), "hashCode-impl", &descriptor);
            code.invokestatic(method, slot_words(carrier) as i32, 1);
            return true;
        }
        let Some((owner, underlying, boxed)) = self.value_class_property_operand(declared, value)
        else {
            return false;
        };
        self.emit_value(value, code);
        let physical = jvm_declared_ty(&underlying);
        if boxed {
            let descriptor = method_descriptor(&[], physical);
            let method = self
                .cw
                .methodref(&owner.render(), "unbox-impl", &descriptor);
            code.invokevirtual(method, 0, slot_words(physical) as i32);
        }
        let descriptor = method_descriptor(&[physical], Ty::Int);
        let method = self
            .cw
            .methodref(&owner.render(), "hashCode-impl", &descriptor);
        code.invokestatic(method, slot_words(physical) as i32, 1);
        true
    }

    /// Exact semantic identity, JVM carrier, and the already-selected JVM
    /// representation of one generated-property operation.
    fn value_class_property_operand(
        &self,
        declared: Ty,
        value: ExprId,
    ) -> Option<(TypeName, Ty, bool)> {
        let owner = krusty::ir::erased_occurrence(declared)?
            .non_null()
            .obj_internal()?;
        let underlying = crate::value_classes::boxed_value_class_carrier(self.ir, owner)?;
        let boxed = self.value_ty(value).non_null().obj_internal() == Some(owner);
        Some((owner, underlying, boxed))
    }
}

fn runtime_hash_type(ty: Ty) -> Ty {
    let mut current = ty.non_null();
    loop {
        current = match current.kind() {
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::DefinitelyNotNull(inner)
            | TyKind::TyParam(_, inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner)
            | TyKind::RawProjection(inner) => inner,
            TyKind::Captured(_, bounds) => bounds.upper,
            TyKind::Intersection(parts) => {
                krusty::jvm::physical_type::intersection_jvm_carrier(parts)
            }
            _ => return current,
        };
    }
}

/// JVM dispatch owner for a generated property's reference `hashCode` call. Common IR carries only
/// the declared Kotlin type; interface dispatch and boxed scalar ownership are representation facts
/// derived here by the backend. `None` means the classfile seeder can use its primitive/array rule.
fn generated_property_hash_owner(ir: &IrFile, bodies: &dyn MethodBodies, ty: Ty) -> Option<String> {
    let physical = krusty::jvm::physical_type::ir_ty_to_jvm(&ty);
    if ty.is_array() || (physical.is_jvm_scalar() && !physical.is_nullable()) {
        return None;
    }
    let runtime_ty = runtime_hash_type(ty);
    let semantic_owner = runtime_ty.obj_internal();
    if let Some(owner) = semantic_owner {
        if crate::value_classes::is_boxed_value_class(ir, owner) {
            return Some(owner.render());
        }
    }
    let mut owner = if runtime_ty.is_jvm_scalar() {
        "java/lang/Object".to_owned()
    } else {
        krusty::jvm::names::instanceof_internal_name(runtime_ty)
    };
    // A module interface declared in another file is an interface too: its `hashCode` is
    // `Object`'s, which `invokevirtual` must name.
    let source_interface = semantic_owner.is_some_and(|name| {
        ir.source_classifier_kind(name) == Some(krusty::ir::IrClassifierKind::Interface)
    });
    // The language declares `FunctionN` and `KFunctionN` as interfaces; no class file does.
    let language_function = semantic_owner
        .is_some_and(|name| krusty::libraries::function_classifiers::classifier(name).is_some());
    let is_interface = runtime_ty.is_fun()
        || language_function
        || source_interface
        || semantic_owner.is_some_and(|owner| bodies.owner_is_interface_name(owner));
    if is_interface {
        owner = "java/lang/Object".to_owned();
    }
    Some(owner)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use krusty::jvm::classreader::MethodCode;
    use krusty::types::type_name;

    struct IdentityBodies {
        seen: RefCell<Vec<TypeName>>,
        interface: TypeName,
    }

    impl MethodBodies for IdentityBodies {
        fn body(&self, _owner: &str, _name: &str, _descriptor: &str) -> Option<MethodCode> {
            None
        }

        fn owner_is_interface_name(&self, owner: TypeName) -> bool {
            self.seen.borrow_mut().push(owner);
            owner == self.interface
        }
    }

    #[test]
    fn generated_hash_boundary_probes_exact_repository_owner_identities() {
        let interface = type_name("sample/Interface");
        let class = type_name("sample/Class");
        let bodies = IdentityBodies {
            seen: RefCell::new(Vec::new()),
            interface,
        };
        let ir = IrFile::default();

        assert_eq!(
            generated_property_hash_owner(&ir, &bodies, Ty::obj_name(interface)).as_deref(),
            Some("java/lang/Object")
        );
        assert_eq!(
            generated_property_hash_owner(&ir, &bodies, Ty::obj_name(class)).as_deref(),
            Some("sample/Class")
        );
        assert_eq!(
            generated_property_hash_owner(
                &ir,
                &bodies,
                Ty::fun(
                    vec![Ty::obj("sample/FunctionInput")],
                    Ty::obj("sample/FunctionOutput"),
                ),
            )
            .as_deref(),
            Some("java/lang/Object")
        );
        // The language declares `KFunction1`; no class file does, yet it is an interface.
        assert_eq!(
            generated_property_hash_owner(&ir, &bodies, Ty::obj("kotlin/reflect/KFunction1"))
                .as_deref(),
            Some("java/lang/Object")
        );
        assert_eq!(*bodies.seen.borrow(), vec![interface, class]);
    }

    #[test]
    fn generated_hash_owner_follows_erased_type_parameter_bounds() {
        let interface = type_name("sample/Interface");
        let class = type_name("sample/Class");
        let bodies = IdentityBodies {
            seen: RefCell::new(Vec::new()),
            interface,
        };
        let ir = IrFile::default();

        assert_eq!(
            generated_property_hash_owner(&ir, &bodies, Ty::ty_param("T", Ty::Unit)).as_deref(),
            Some("kotlin/Unit")
        );
        assert_eq!(
            generated_property_hash_owner(&ir, &bodies, Ty::ty_param("T", Ty::nullable(Ty::Unit)))
                .as_deref(),
            Some("kotlin/Unit")
        );
        assert_eq!(
            generated_property_hash_owner(&ir, &bodies, Ty::ty_param("T", Ty::Int)),
            None
        );
        assert_eq!(
            generated_property_hash_owner(&ir, &bodies, Ty::ty_param("T", Ty::nullable(Ty::Int)))
                .as_deref(),
            Some("java/lang/Object")
        );
        assert_eq!(
            generated_property_hash_owner(&ir, &bodies, Ty::ty_param("T", Ty::obj_name(interface)))
                .as_deref(),
            Some("java/lang/Object")
        );
        assert_eq!(
            generated_property_hash_owner(&ir, &bodies, Ty::ty_param("T", Ty::obj_name(class)))
                .as_deref(),
            Some("sample/Class")
        );
    }
}
