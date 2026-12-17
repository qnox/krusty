//! The intrinsic declarations a package's metadata publishes, answered by the package that declares
//! an identity.

use super::{KlibDependencyCallable, KlibIntrinsicCallable, KlibIntrinsicFacts};

/// The intrinsic declarations a package's metadata publishes, answered by the package that
/// declares an identity so that no other package is signed for the answer.
pub(in super::super) trait SignedIntrinsics: Send + Sync {
    fn callable(&self, identity: &KlibDependencyCallable) -> Option<&KlibIntrinsicCallable>;

    /// Every one, which signs every package.
    fn callables(&self) -> Vec<&KlibIntrinsicCallable>;
}

/// The way from the facts of the serialized IR to the ones the metadata publishes.
#[derive(Clone)]
pub(super) struct SignedHandle(std::sync::Arc<dyn SignedIntrinsics>);

impl std::fmt::Debug for SignedHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SignedHandle")
    }
}

impl KlibIntrinsicFacts {
    /// The fact the package `identity` names publishes, when it publishes one.
    pub(super) fn published_callable(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<&KlibIntrinsicCallable> {
        self.signed
            .as_ref()
            .and_then(|signed| signed.0.callable(identity))
    }

    pub(in super::super) fn attach_signed(&mut self, signed: std::sync::Arc<dyn SignedIntrinsics>) {
        self.signed = Some(SignedHandle(signed));
    }

    #[cfg(test)]
    pub(in super::super) fn detach_signed(&mut self) {
        self.signed = None;
    }

    /// The facts this value holds itself, not the ones its packages publish.
    pub(in super::super) fn callables(&self) -> impl Iterator<Item = &KlibIntrinsicCallable> {
        self.callables.values()
    }

    /// Every fact, those of the serialized IR first. Signs every package.
    pub(super) fn every_callable(&self) -> Vec<&KlibIntrinsicCallable> {
        let mut every: Vec<_> = self.callables.values().collect();
        if let Some(signed) = &self.signed {
            every.extend(
                signed
                    .0
                    .callables()
                    .into_iter()
                    .filter(|callable| !self.callables.contains_key(callable.identity())),
            );
        }
        every
    }
}
