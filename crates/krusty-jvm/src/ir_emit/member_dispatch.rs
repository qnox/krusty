//! Fail-closed JVM owner realization at the final call-emission boundary.

use super::Emitter;

impl Emitter<'_> {
    pub(super) fn fail_member_dispatch(&self, missing: crate::member_dispatch::MissingClassifier) {
        krusty::trace_compiler!("emit", "JVM member dispatch: {missing}");
        self.run.set_emit_error(
            "member dispatch is missing a checked backend classifier fact".to_string(),
        );
    }

    pub(super) fn module_member_call_owner(
        &self,
        expression: krusty::ir::ExprId,
        declared: krusty::types::TypeName,
        declared_interface: bool,
    ) -> Option<(String, bool)> {
        match crate::member_dispatch::call_owner(
            self.dispatch_classifiers.as_ref(),
            declared,
            declared_interface,
            self.ir.dispatch_classes.get(&expression).copied(),
        ) {
            Ok((owner, interface)) => Some((owner.render(), interface)),
            Err(missing) => {
                self.fail_member_dispatch(missing);
                None
            }
        }
    }

    pub(super) fn checked_dispatched_accessor(
        &self,
        expression: krusty::ir::ExprId,
        access: krusty::jvm::inline::PropertyAccess,
    ) -> Option<krusty::jvm::inline::PropertyAccess> {
        match self.dispatched_accessor(expression, access) {
            Ok(access) => Some(access),
            Err(missing) => {
                self.fail_member_dispatch(missing);
                None
            }
        }
    }

    pub(super) fn source_virtual_call_owner(
        &self,
        expression: krusty::ir::ExprId,
        declared: krusty::types::TypeName,
        declared_interface: bool,
        receiver: krusty::ir::ExprId,
    ) -> Option<(String, bool)> {
        match crate::member_dispatch::virtual_owner(
            self.dispatch_classifiers.as_ref(),
            declared,
            declared_interface,
            crate::member_dispatch::VirtualReceiver {
                dispatch: self.ir.dispatch_classes.get(&expression).copied(),
                value_type: Some(self.value_ty(receiver)),
                annotation_construction: crate::annotation_constructions::construction_interface(
                    self.ir, receiver,
                ),
                semantic_role: self.ir.semantic_call_roles.get(&expression).copied(),
                declaration_owner: None,
            },
        ) {
            Ok((owner, interface)) => Some((owner.render(), interface)),
            Err(missing) => {
                self.fail_member_dispatch(missing);
                None
            }
        }
    }

    /// The class a type-parameter dispatch receiver is cast to before a call through `owner`.
    ///
    /// The checker selects a member of a type parameter's value through the bound declaring it
    /// and converts nothing, as kotlinc does. The value is erased to one bound, so kotlinc's
    /// codegen materializes it at `owner` with a cast when that erasure neither is nor inherits
    /// `owner` (`T : I1, T : I2` reading `I2.z`).
    pub(super) fn bound_receiver_slot(
        &self,
        receiver: krusty::ir::ExprId,
        owner: krusty::types::TypeName,
    ) -> Option<krusty::types::Ty> {
        let value = self
            .ir
            .logical_type(receiver)
            .unwrap_or_else(|| self.value_ty(receiver));
        if !matches!(value.non_null().kind(), krusty::types::TyKind::TyParam(..)) {
            return None;
        }
        let erased = krusty::jvm::physical_type::ir_ty_to_jvm(&value)
            .non_null()
            .obj_internal()?;
        if krusty::jvm::jvm_class_map::type_names_map_to_same_jvm_internal(erased, owner) {
            return None;
        }
        match crate::member_dispatch::inherits(self.dispatch_classifiers.as_ref(), erased, owner) {
            Ok(true) => None,
            Ok(false) => Some(krusty::types::Ty::obj_name(owner)),
            Err(missing) => {
                self.fail_member_dispatch(missing);
                None
            }
        }
    }
}
