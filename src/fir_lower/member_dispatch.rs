//! Declared-owner applications and static classes of selected dispatch receivers.

use super::BodyLowering;
use crate::fir::{FirConversionKind, FirReceiver};
use crate::ir::ExprId;
use crate::types::TyKind;
use crate::types::TypeName;

impl BodyLowering<'_> {
    /// Apply the runtime subclass authenticated by a stable enum-entry declaration.
    pub(super) fn apply_enum_entry_receiver(
        &mut self,
        owner: crate::fir::DeclarationId,
        receiver: ExprId,
    ) -> Result<(ExprId, TypeName), super::FirLoweringFailure> {
        let class = self
            .ir
            .checked_enum_entry_classes
            .get(&owner)
            .copied()
            .ok_or(super::FirLoweringFailure::MissingLocalClass(owner))?;
        let classifier = self.ir.classes[class as usize].fq_name_id();
        let receiver = self.ir.add_expr(crate::ir::IrExpr::type_op(
            crate::ir::IrTypeOp::Cast,
            receiver,
            crate::types::Ty::obj_name(classifier),
        ));
        Ok((receiver, classifier))
    }

    /// A selected module property already owns its declaration. An entry-owned property requires
    /// that exact entry's receiver application before either an accessor or backing-field use.
    pub(super) fn module_property_receiver(
        &mut self,
        property: crate::fir::PropertyId,
        receiver: Option<FirReceiver>,
    ) -> Result<(Option<ExprId>, Option<TypeName>), super::FirLoweringFailure> {
        let declaration = self
            .index
            .property(property)
            .ok_or(super::FirLoweringFailure::MissingProperty(property))?
            .declaration;
        let anchor = self
            .index
            .declaration_anchor(declaration)
            .ok_or(super::FirLoweringFailure::MissingProperty(property))?;
        let owner = match anchor.owner {
            Some(owner) => {
                let owner_anchor = self
                    .index
                    .declaration_anchor(owner)
                    .ok_or(super::FirLoweringFailure::MissingProperty(property))?;
                (owner_anchor.kind == crate::fir::DeclarationKind::EnumEntry).then_some(owner)
            }
            None => None,
        };
        let dispatch_class = self.dispatch_class(receiver);
        let receiver = self.receiver(receiver)?;
        match owner {
            Some(owner) => {
                let receiver =
                    receiver.ok_or(super::FirLoweringFailure::MissingLocalClass(owner))?;
                let (receiver, classifier) = self.apply_enum_entry_receiver(owner, receiver)?;
                Ok((Some(receiver), Some(classifier)))
            }
            None => Ok((receiver, dispatch_class)),
        }
    }

    /// The class type `receiver` statically has, after any smart cast: the class the checker
    /// selected the member through. A receiver of any other type (a type parameter) gives none.
    pub(super) fn dispatch_class(&self, receiver: Option<FirReceiver>) -> Option<TypeName> {
        let receiver = receiver?;
        let ty = match receiver.conversion.map(|conversion| conversion.kind) {
            Some(FirConversionKind::SmartCast { to, .. } | FirConversionKind::BoundView { to }) => {
                to.get()
            }
            _ => return self.unconverted_dispatch_class(receiver.value),
        };
        match ty.non_null().kind() {
            TyKind::Obj(class, _) => Some(class),
            _ => None,
        }
    }

    /// The enum-entry subclass (`Enum$ENTRY`) of `receiver` when it is an unconverted implicit or
    /// captured `this` of an enum-entry body. Explicitly converted receivers (`this as Enum`) keep
    /// their converted type.
    pub(super) fn enum_entry_dispatch_class(
        &self,
        receiver: Option<FirReceiver>,
    ) -> Option<TypeName> {
        let receiver = receiver?;
        if matches!(
            receiver.conversion.map(|conversion| conversion.kind),
            Some(FirConversionKind::SmartCast { .. } | FirConversionKind::BoundView { .. })
        ) {
            return None;
        }
        self.enum_entry_receiver_class(receiver.value)
    }

    fn enum_entry_receiver_class(&self, receiver: crate::fir::FirExprId) -> Option<TypeName> {
        let expression = self.body.expr(receiver)?;
        let declaration = self.receiver_classifier_declaration(&expression.kind)?;
        let &class = self.ir.checked_enum_entry_classes.get(&declaration)?;
        Some(self.ir.classes[class as usize].fq_name_id())
    }

    /// The static class of an unconverted receiver. An enum entry's body is a subclass of its
    /// enum, and the checker types an instance of it as the enum itself. kotlinc names the entry
    /// class for a member reached through that instance (`Both$ONE.getN`), as it does for any
    /// subclass's `this`.
    fn unconverted_dispatch_class(&self, receiver: crate::fir::FirExprId) -> Option<TypeName> {
        if let Some(class) = self.enum_entry_receiver_class(receiver) {
            return Some(class);
        }
        let expression = self.body.expr(receiver)?;
        match expression.ty.get().non_null().kind() {
            TyKind::Obj(class, _) => Some(class),
            _ => None,
        }
    }

    /// The classifier declaration whose instance a direct or captured `this` receiver denotes.
    fn receiver_classifier_declaration(
        &self,
        receiver: &crate::fir::FirExprKind,
    ) -> Option<crate::fir::DeclarationId> {
        match receiver {
            crate::fir::FirExprKind::ImplicitReceiver { current, depth }
                if self.dispatch_receiver_slot().is_some_and(|dispatch| {
                    self.implicit_receiver_slot(*current, *depth) == Some(dispatch)
                }) =>
            {
                self.body.lexical_class_owner()
            }
            crate::fir::FirExprKind::EnclosingReceiver { path } if path.is_empty() => {
                self.body.lexical_class_owner()
            }
            // A non-empty `path` on `CapturedImplicitReceiver` carries an explicit enum-entry
            // constant reference from a nested classifier (e.g. `FOO.foo()`), which keeps the
            // base enum type in kotlinc rather than narrowing to the entry subclass.
            crate::fir::FirExprKind::CapturedImplicitReceiver {
                enclosing_depth,
                current,
                depth,
                path,
            } if path.is_empty() => self
                .implicit_receiver_capture_slots
                .iter()
                .find_map(|(capture, _)| {
                    (capture.enclosing_depth == *enclosing_depth
                        && capture.current == *current
                        && capture.depth == *depth
                        && capture.path.is_empty())
                    .then_some(&capture.receiver)
                })
                .and_then(|captured| captured.enclosing_owner())
                .map(|owner| owner.declaration),
            crate::fir::FirExprKind::ClassStorageRead { owner, field }
            | crate::fir::FirExprKind::ConstructorCaptureRead {
                owner,
                field,
                shared_cell: false,
                ..
            }
            | crate::fir::FirExprKind::EnclosingClassStorageRead {
                owner,
                field,
                shared_cell: false,
                ..
            }
            | crate::fir::FirExprKind::CapturedClassStorageRead {
                owner,
                field,
                shared_cell: false,
                ..
            } => {
                let &class = self.ir.checked_classifier_classes.get(owner)?;
                let declaration = &self.ir.classes[class as usize];
                let argument = declaration
                    .ctor_args
                    .get(*field as usize)
                    .filter(|_| *field < declaration.constructor_prefix_count)?;
                let captured = argument.capture.as_ref()?.receiver.as_ref()?;
                match captured {
                    crate::ir::IrCapturedReceiver::Enclosing {
                        owner: Some(owner), ..
                    } => Some(owner.declaration),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The class a resolved receiver type names, when it is a classifier.
    pub(super) fn static_class(ty: Option<crate::fir::ResolvedTy>) -> Option<TypeName> {
        ty.and_then(|ty| ty.get().non_null().obj_internal())
    }

    pub(super) fn record_dispatch_class(&mut self, call: ExprId, class: Option<TypeName>) {
        if let Some(class) = class {
            self.ir.dispatch_classes.insert(call, class);
        }
    }
}
