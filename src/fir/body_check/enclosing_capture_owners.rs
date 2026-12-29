//! Preserve the selected enclosing instance while its value crosses capture storage boundaries.

use super::*;

pub(super) struct CheckedClassCaptureSource {
    pub(super) source: FirLocalClassCaptureSource,
    pub(super) instance_owner: Option<DeclarationId>,
}

fn checked_instance_owner(
    index: &ResolvedModuleIndex,
    classifier: crate::types::TypeName,
    prior: Option<DeclarationId>,
    selected: DeclarationId,
) -> Option<DeclarationId> {
    if prior.is_some_and(|prior| prior != selected)
        || index.declaration_anchor(selected).map(|anchor| anchor.kind)
            != Some(DeclarationKind::Classifier)
        || index
            .enclosing_classifier(selected)
            .map(|class| class.classifier)
            != Some(classifier)
    {
        return None;
    }
    Some(selected)
}

impl BodyFirChecker<'_> {
    pub(super) fn checked_capture_receiver(
        &self,
        receiver: Option<&FirCapturedReceiver>,
        instance_owner: Option<DeclarationId>,
        span: Span,
    ) -> Result<Option<FirCapturedReceiver>, BodyCheckFailure> {
        let Some(FirCapturedReceiver::Enclosing { classifier, owner }) = receiver else {
            return Ok(receiver.cloned());
        };
        let Some(selected) = instance_owner else {
            return Err(self.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget));
        };
        if checked_instance_owner(self.index, *classifier, *owner, selected).is_none() {
            return Err(self.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget));
        }
        Ok(Some(FirCapturedReceiver::Enclosing {
            classifier: *classifier,
            owner: Some(selected),
        }))
    }

    /// Read the original declaring instance at the endpoint of an already-selected path.
    pub(super) fn path_instance_owner(
        &self,
        path: &[DeclarationId],
        span: Option<Span>,
    ) -> Result<DeclarationId, BodyCheckFailure> {
        let owner = match path.last() {
            Some(last) => self
                .index
                .declaration_anchor(*last)
                .and_then(|anchor| anchor.owner),
            None => self.current_storage_owner(),
        }
        .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))?;
        self.enclosing_instance(owner)
            .enclosing_owner()
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))
    }
}
