//! Property accessor bodies (`get() = …`, `get() { … }`, `set(v) { … }`).
//!
//! An accessor body is checked inside the policies its accessor opens: the property's
//! applications written for that use-site (`@get:OptIn(M::class)`) and the accessor's own
//! (`@OptIn(M::class) get()`), nested in the property's declaration policies.

use crate::ast::{ExprId, FunBody, PropAccessor, PropDecl};
use crate::types::{PropertyAnnotationSite, Ty, Visibility};

use super::private_inline_exposure::InlinedBody;
use super::scope::PathRoot;
use super::{Checker, CheckerScope, ExprLowering, NarrowPath, ScopeKind};

/// What a getter body is checked against.
pub(super) struct GetterResult {
    /// The property type the getter returns.
    pub(super) ty: Ty,
    /// The type `field` reads in the getter, when it declares one.
    pub(super) field: Option<Ty>,
    /// Whether the property's type is written, so the body is checked against it rather than
    /// inferring it.
    pub(super) declared: bool,
    /// The property's stable declaration, which publishes an inferred type.
    pub(super) declaration: Option<crate::fir::DeclarationId>,
}

impl Checker<'_> {
    pub(super) fn check_getter_body(
        &mut self,
        scope: &CheckerScope<'_>,
        property: &PropDecl,
        body: &FunBody,
        result: GetterResult,
    ) {
        let policy_depth =
            self.push_accessor_policies(scope, property, PropertyAnnotationSite::Getter);
        let inline_frame = self.enter_inline_getter(scope, property);
        let private_inline = self.enter_private_inline_body(
            result.declaration,
            InlinedBody::Getter,
            property.getter_inline && property.visibility == Visibility::Private,
            property.span,
        );
        self.with_ret_field(
            result.ty,
            result.field,
            property,
            scope,
            |checker| match body {
                FunBody::Expr(body) => {
                    checker.check_expression_getter(
                        scope,
                        *body,
                        result.ty,
                        result.declared,
                        result.declaration,
                    );
                    if !result.declared {
                        if let Some(declaration) = result.declaration {
                            checker.record_inferred_property_publication(
                                declaration,
                                *body,
                                result.ty,
                            );
                        }
                    }
                }
                FunBody::Block(body) => {
                    checker.check_executable_body(scope, *body);
                    checker.report_missing_return(result.ty, result.declared, *body);
                }
                FunBody::None => {}
            },
        );
        self.leave_private_inline_body(private_inline);
        self.leave_inline_body(inline_frame);
        self.active_lexical_policies.truncate(policy_depth);
    }

    /// A setter body, with its value parameter bound to the property type `value`.
    pub(super) fn check_setter_body(
        &mut self,
        scope: &CheckerScope<'_>,
        property: &PropDecl,
        setter: &PropAccessor,
        body: &FunBody,
        value: Ty,
        field: Option<Ty>,
    ) {
        let policy_depth =
            self.push_accessor_policies(scope, property, PropertyAnnotationSite::Setter);
        let inline_frame = self.enter_inline_setter(scope, property, setter);
        self.with_ret_field(Ty::Unit, field, property, scope, |checker| {
            let setter_scope = scope.child(ScopeKind::Function { receiver: None });
            let parameter = crate::ast::setter_param_or_value(setter.param.as_ref());
            checker.declare(&setter_scope, &parameter, value, true);
            checker.record_lexical_declaration(
                &setter_scope,
                &parameter,
                super::lexical_bindings::LexicalValueRole::Setter(setter.span),
            );
            match body {
                FunBody::Expr(body) | FunBody::Block(body) => {
                    checker.check_executable_body(&setter_scope, *body);
                }
                FunBody::None => {}
            }
        });
        self.leave_inline_body(inline_frame);
        self.active_lexical_policies.truncate(policy_depth);
    }

    fn with_ret_field<R>(
        &mut self,
        ret_ty: Ty,
        field_ty: Option<Ty>,
        property: &PropDecl,
        field_scope: &CheckerScope<'_>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let field_receiver_identity = field_ty.and_then(|_| {
            self.implicit_receivers(field_scope)
                .into_iter()
                .find(|receiver| receiver.class_receiver)
                .map(|receiver| receiver.identity)
        });
        let prev_ret = std::mem::replace(&mut self.ret_ty, ret_ty);
        let prev_field = std::mem::replace(&mut self.field_ty, field_ty);
        let field_root = field_ty.map(|_| PathRoot::BackingField {
            property: property.span,
            stable: !property.is_var,
        });
        let prev_root = std::mem::replace(&mut self.field_root, field_root);
        let previous_receiver =
            std::mem::replace(&mut self.field_receiver_identity, field_receiver_identity);
        let r = f(self);
        self.ret_ty = prev_ret;
        self.field_ty = prev_field;
        self.field_root = prev_root;
        self.field_receiver_identity = previous_receiver;
        r
    }

    /// The type of the `field` read `read` in an accessor: the backing field's declared type, or
    /// the type a null check or type test proved when the field is stable (a `val`'s), since no
    /// other read can change it before this one.
    pub(super) fn backing_field_read_ty(&mut self, scope: &CheckerScope<'_>, read: ExprId) -> Ty {
        let declared = self.field_ty.expect("`field` is read inside an accessor");
        let root = self
            .field_root
            .clone()
            .expect("`field` is read inside an accessor");
        self.expr_lowers
            .insert(read, ExprLowering::BackingFieldRead { storage: declared });
        self.read_flow_roots.insert(read, root.clone());
        let path = NarrowPath::root_only(root);
        match self.lookup_path_narrowing(scope, &path) {
            Some(narrowed)
                if self.stable_path_ty(scope, &path, self.span(read)) == Some(declared) =>
            {
                narrowed
            }
            _ => declared,
        }
    }
}
