//! The intrinsics a call selects by the exact declaration it links: each is a positive fact about
//! that declaration, so a callee that links to none, or to several, is no intrinsic and the call's
//! own linking reports the canonical producer-origin ambiguity.

use super::*;

impl Linker<'_, '_> {
    /// The declaration `signature` links to in the active module, when it links to exactly one.
    pub(super) fn exact_callee(
        &self,
        signature: &KlibDeclarationSignature,
    ) -> Option<KlibDependencyCallable> {
        match self
            .sources
            .bodies
            .linked_origin(&self.active_module, signature)
        {
            KlibCalleeOrigin::Exact(identity) => Some(identity),
            KlibCalleeOrigin::Missing | KlibCalleeOrigin::Ambiguous => None,
        }
    }

    pub(super) fn selected_continuation_intrinsic(
        &self,
        signature: &KlibDeclarationSignature,
    ) -> Result<
        Option<super::super::continuation_intrinsics::ContinuationIntrinsicCall>,
        KlibBodyDeclineReason,
    > {
        match self.exact_callee(signature) {
            Some(identity) => self.sources.callees.continuation_intrinsic(&identity),
            None => Ok(None),
        }
    }

    pub(super) fn selected_coroutine_context(
        &self,
        signature: &KlibDeclarationSignature,
    ) -> Result<bool, KlibBodyDeclineReason> {
        match self.exact_callee(signature) {
            Some(identity) => self.sources.callees.coroutine_context(&identity),
            None => Ok(false),
        }
    }

    pub(super) fn selected_unintercepted_suspension(
        &self,
        signature: &KlibDeclarationSignature,
    ) -> Result<
        Option<super::super::body_lowering::UninterceptedSuspensionCall>,
        KlibBodyDeclineReason,
    > {
        match self.exact_callee(signature) {
            Some(identity) => self
                .sources
                .callees
                .unintercepted_suspension(&identity, self.sources.bodies),
            None => Ok(None),
        }
    }
}
