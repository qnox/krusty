//! Checked receiver coordinates on either side of an anonymous constructor header.

use super::capture_field_order::LocalClassCaptureLayouts;
use super::{AnonymousObjectCapture, ImplicitReceiver, ReceiverDeclarationRole};
use crate::{ast::DeclId, fx_hash::HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReceiverCoordinate {
    pub(crate) current: bool,
    pub(crate) depth: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConstructorReceiverProjection {
    pub(crate) declaration: DeclId,
    header: ReceiverCoordinate,
    construction: ReceiverCoordinate,
}

impl ConstructorReceiverProjection {
    /// Receivers introduced inside the argument remain above the selected declared receiver.
    pub(crate) fn project(&self, depth: usize) -> Option<ReceiverCoordinate> {
        let inner = depth.checked_sub(self.header.depth)?;
        Some(ReceiverCoordinate {
            current: inner == 0 && self.construction.current,
            depth: inner.checked_add(self.construction.depth)?,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ConstructorReceiverFrame {
    declaration: DeclId,
    receivers: HashMap<ReceiverDeclarationRole, ConstructorReceiverProjection>,
}

impl ConstructorReceiverFrame {
    pub(super) fn from_receivers(
        declaration: DeclId,
        header: &[ImplicitReceiver],
        construction: &[ImplicitReceiver],
    ) -> Self {
        let construction = receiver_coordinates(construction);
        let receivers = receiver_coordinates(header)
            .into_iter()
            .filter_map(|(role, header)| {
                Some((
                    role,
                    ConstructorReceiverProjection {
                        declaration,
                        header,
                        construction: *construction.get(&role)?,
                    },
                ))
            })
            .collect();
        Self {
            declaration,
            receivers,
        }
    }

    pub(super) fn selected(
        &self,
        receiver: ImplicitReceiver,
    ) -> Option<ConstructorReceiverProjection> {
        self.receivers.get(&receiver.receiver_role?).cloned()
    }
}

/// The headers being checked, innermost last, and every finished one by its declaration. Lowering
/// needs a finished header to move a receiver coordinate out of it.
#[derive(Default)]
pub(super) struct ConstructorReceiverFrames {
    active: Vec<ConstructorReceiverFrame>,
    finished: HashMap<DeclId, ConstructorReceiverFrame>,
}

impl ConstructorReceiverFrames {
    pub(super) fn push(&mut self, frame: ConstructorReceiverFrame) {
        self.active.push(frame);
    }

    pub(super) fn pop(&mut self) -> Option<()> {
        let frame = self.active.pop()?;
        self.finished.insert(frame.declaration, frame);
        Some(())
    }

    pub(super) fn contains_active(&self, declaration: DeclId) -> bool {
        self.active
            .iter()
            .any(|frame| frame.declaration == declaration)
    }

    pub(super) fn finished(&self, declaration: DeclId) -> Option<&ConstructorReceiverFrame> {
        self.finished.get(&declaration)
    }
}

impl std::ops::Deref for ConstructorReceiverFrames {
    type Target = [ConstructorReceiverFrame];

    fn deref(&self) -> &Self::Target {
        &self.active
    }
}

impl LocalClassCaptureLayouts {
    /// Where `capture`'s receiver, selected inside the headers of `declarations` (innermost
    /// last), sits at their construction sites, as `(current, depth)`.
    pub(crate) fn construction_site_coordinate(
        &self,
        declarations: &[DeclId],
        capture: &AnonymousObjectCapture,
        mut current: bool,
        mut depth: u32,
    ) -> Option<(bool, u32)> {
        for declaration in declarations.iter().rev() {
            let projection = capture.receiver_role.and_then(|role| {
                self.constructor_frames
                    .get(declaration)?
                    .receivers
                    .get(&role)
            });
            if let Some(projection) = projection {
                let projected = projection.project(depth as usize)?;
                current = projected.current;
                depth = u32::try_from(projected.depth).ok()?;
            }
        }
        Some((current, depth))
    }
}

fn receiver_coordinates(
    receivers: &[ImplicitReceiver],
) -> HashMap<ReceiverDeclarationRole, ReceiverCoordinate> {
    let mut coordinates = HashMap::default();
    for receiver in receivers {
        if receiver.receiver_depth == usize::MAX {
            continue;
        }
        let Some(role) = receiver.receiver_role else {
            continue;
        };
        coordinates.entry(role).or_insert(ReceiverCoordinate {
            current: receiver.current,
            depth: receiver.receiver_depth,
        });
    }
    coordinates
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{type_name, Ty};

    fn receiver(
        role: ReceiverDeclarationRole,
        depth: usize,
        class_receiver: bool,
    ) -> ImplicitReceiver {
        ImplicitReceiver {
            receiver_role: Some(role),
            ty: Ty::obj("Token"),
            declared_ty: Ty::obj("Token"),
            identity: (1, depth),
            extension_receiver: None,
            class_receiver,
            current: depth == 0,
            receiver_depth: depth,
            dsl_shadowed: false,
            unavailable: false,
            proven_present: false,
        }
    }

    #[test]
    fn constructor_receiver_frames_project_lambdas_and_inner_outer_classes() {
        let outer_lambda = ReceiverDeclarationRole::Lambda {
            expression: crate::diag::Span { lo: 7, hi: 19 },
            slot: crate::resolve::LambdaReceiverSlot::Extension,
        };
        let inner_lambda = ReceiverDeclarationRole::Lambda {
            expression: crate::diag::Span { lo: 20, hi: 32 },
            slot: crate::resolve::LambdaReceiverSlot::Extension,
        };
        let inner_class = ReceiverDeclarationRole::EnclosingClass(type_name("G$In"));
        let outer_class = ReceiverDeclarationRole::EnclosingClass(type_name("G"));
        let anon_class = ReceiverDeclarationRole::EnclosingClass(type_name("Anon"));

        let header = vec![
            receiver(anon_class, 0, true),
            receiver(inner_lambda, 1, false),
            receiver(outer_lambda, 2, false),
            receiver(inner_class, 3, true),
            receiver(outer_class, 4, true),
        ];
        let construction = vec![
            receiver(inner_lambda, 0, false),
            receiver(outer_lambda, 1, false),
            receiver(inner_class, 2, true),
            receiver(outer_class, 3, true),
        ];
        let frame = ConstructorReceiverFrame::from_receivers(DeclId(3), &header, &construction);

        assert_eq!(
            frame
                .selected(receiver(inner_lambda, 1, false))
                .and_then(|projection| projection.project(1)),
            Some(ReceiverCoordinate {
                current: true,
                depth: 0,
            })
        );
        assert_eq!(
            frame
                .selected(receiver(outer_lambda, 2, false))
                .and_then(|projection| projection.project(2)),
            Some(ReceiverCoordinate {
                current: false,
                depth: 1,
            })
        );
        assert_eq!(
            frame
                .selected(receiver(inner_class, 3, true))
                .and_then(|projection| projection.project(3)),
            Some(ReceiverCoordinate {
                current: false,
                depth: 2,
            })
        );
        assert_eq!(
            frame
                .selected(receiver(outer_class, 4, true))
                .and_then(|projection| projection.project(4)),
            Some(ReceiverCoordinate {
                current: false,
                depth: 3,
            })
        );
        assert!(frame.selected(receiver(anon_class, 0, true)).is_none());
    }
}
