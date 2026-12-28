//! The header and frozen call edge of a member realized outside the unit: by the target, by its
//! provider, or by an earlier unit.

use super::*;

impl<'s> Linker<'_, 's> {
    /// The header of `declaration`, a callable realized outside this unit (by the target, by its
    /// provider, or by an earlier unit), with the formals of its class. A member of a generic
    /// class is read at its class's type arguments, which the call binds from its dispatch
    /// receiver.
    pub(super) fn outside_member_header(
        &self,
        selected: Option<KlibBodyCallable<'s>>,
        purpose: HeaderPurpose,
        arena: &'s KlibIrArena,
        declaration: &'s KlibIrFunction,
    ) -> Result<(FunctionHeader, Vec<String>), KlibBodyDeclineReason> {
        let class = match selected {
            Some(selected)
                if selected
                    .class_contract()
                    .is_some_and(|class| !class.parameters.formals.is_empty()) =>
            {
                Some(super::super::class_headers::authenticate(
                    selected,
                    self.sources.bodies,
                )?)
            }
            _ => None,
        };
        match class {
            Some(class) => {
                super::super::class_headers::authenticate_receiver(
                    class.contract,
                    class.arena,
                    class.function,
                )?;
                let header = super::super::function_lowering::raw_function_header_with_class(
                    selected,
                    purpose,
                    class.arena,
                    class.function,
                    class.types,
                )?;
                Ok((header, class.formals))
            }
            None => Ok((
                raw_function_header(selected, purpose, arena, declaration)?,
                Vec::new(),
            )),
        }
    }

    /// The facts a call of the member `identity`, which a target realizes, carries, as the
    /// unit's closure froze them from the member hierarchy.
    pub(super) fn external_member_edge(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Result<super::super::CallEdge, KlibBodyDeclineReason> {
        self.sources
            .callees
            .member_edge(identity)
            .cloned()
            .ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "a member realized outside the unit has no frozen call edge".to_owned(),
                )
            })
    }
}
