//! The visibility of a member a class inherits without overriding it.
//!
//! A class that inherits one implementation (`class E : C(), T` with `protected fun foo()` in `C`
//! and `fun foo()` in `T`) gets a fake override that is that implementation, so it is exactly as
//! visible as the implementation, and kotlinc compares it with the other declarations it
//! implements like an explicit override, at the class name. Only a getter is compared for a
//! property: kotlinc compares no setter of an inherited intersection.

use super::override_visibility::weakened_against;
use super::Checker;
use crate::ast::{ClassDecl, DeclId};
use crate::types::{Ty, TypeName};

impl Checker<'_> {
    /// Report a class whose one inherited implementation of a function or property is less
    /// visible than an abstract declaration it implements. A slot with several implementations
    /// is another diagnostic.
    pub(super) fn check_inherited_visibility(
        &mut self,
        class: (DeclId, TypeName),
        declaration: &ClassDecl,
        receiver: Ty,
    ) {
        if declaration.is_interface() || !declaration.interface_delegations.is_empty() {
            return;
        }
        let mut reports = Vec::new();
        for slot in self.inherited_slots(declaration, receiver) {
            let mut implementations = slot.members.iter().filter(|member| !member.is_abstract);
            let (Some(implementation), None) = (implementations.next(), implementations.next())
            else {
                continue;
            };
            let overridden = slot
                .members
                .iter()
                .filter(|member| member.is_abstract)
                .collect::<Vec<_>>();
            let visibilities = overridden
                .iter()
                .map(|member| member.visibility)
                .collect::<Vec<_>>();
            if let Some((weakening, index)) =
                weakened_against(implementation.visibility, &visibilities)
            {
                let name = if slot.is_property {
                    "accessor"
                } else {
                    &slot.name
                };
                reports.push((
                    weakening,
                    implementation.visibility,
                    name.to_string(),
                    overridden[index].owner,
                ));
            }
        }
        let span = self.inherited_report_span(class, declaration);
        for (weakening, visibility, name, declaring) in reports {
            let owner = self.member_owner_name(class, declaring);
            self.report_weakened(weakening, visibility, (&name, owner), span);
        }
    }

    /// Where kotlinc reports an inherited member: the class name, or the whole object expression.
    pub(super) fn inherited_report_span(
        &self,
        class: (DeclId, TypeName),
        declaration: &ClassDecl,
    ) -> crate::diag::Span {
        if self.file.is_anonymous_object_class(class.0) {
            declaration.span
        } else {
            declaration.name_span
        }
    }
}
