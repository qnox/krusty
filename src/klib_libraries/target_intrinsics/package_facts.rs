//! The intrinsic declarations a package's metadata publishes, answered by the package that declares
//! an identity.

use super::{KlibDependencyCallable, KlibIntrinsicCallable, KlibIntrinsicFacts};

/// The intrinsic declarations a package's metadata publishes, answered by the package that
/// declares an identity so that no other package is loaded for the answer.
pub(in super::super) trait LoadedIntrinsics: Send + Sync {
    fn callable(&self, identity: &KlibDependencyCallable) -> Option<&KlibIntrinsicCallable>;

    /// Every one, which loads every package.
    fn callables(&self) -> Vec<&KlibIntrinsicCallable>;
}

/// The way from the facts of the serialized IR to the ones the metadata publishes.
#[derive(Clone)]
pub(super) struct LoadedIntrinsicsHandle(std::sync::Arc<dyn LoadedIntrinsics>);

impl std::fmt::Debug for LoadedIntrinsicsHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("LoadedIntrinsicsHandle")
    }
}

impl KlibIntrinsicFacts {
    /// The fact the package `identity` names publishes, when it publishes one.
    pub(super) fn published_callable(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<&KlibIntrinsicCallable> {
        self.loaded
            .as_ref()
            .and_then(|loaded| loaded.0.callable(identity))
    }

    pub(in super::super) fn attach_loaded(&mut self, loaded: std::sync::Arc<dyn LoadedIntrinsics>) {
        self.loaded = Some(LoadedIntrinsicsHandle(loaded));
    }

    #[cfg(test)]
    pub(in super::super) fn detach_loaded(&mut self) {
        self.loaded = None;
    }

    /// The facts this value holds itself, not the ones its packages publish.
    pub(in super::super) fn callables(&self) -> impl Iterator<Item = &KlibIntrinsicCallable> {
        self.callables.values()
    }

    /// Every fact, those of the serialized IR first. Loads every package.
    pub(super) fn every_callable(&self) -> Vec<&KlibIntrinsicCallable> {
        let mut every: Vec<_> = self.callables.values().collect();
        if let Some(loaded) = &self.loaded {
            every.extend(
                loaded
                    .0
                    .callables()
                    .into_iter()
                    .filter(|callable| !self.callables.contains_key(callable.identity())),
            );
        }
        every
    }
}
