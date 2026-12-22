//! Cache keys for both native build outputs and prelowered compiler artifacts.

use crate::digest::{Digest, Hasher};

/// The exact input identity of an artifact publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CacheKey(Digest);

impl CacheKey {
    pub fn digest(self) -> Digest {
        self.0
    }

    /// Recover a key from its already authenticated input digest.
    pub fn from_digest(value: Digest) -> Self {
        Self(value)
    }
}

impl std::fmt::Display for CacheKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

/// Complete input contract supplied by the compiler phase that produces a portable artifact.
/// The snapshot and configuration use the compiler's existing canonical encodings, including
/// ordered provider identities and every option consulted by this phase.
pub struct ArtifactKeyInputs<'a> {
    pub phase: &'a str,
    pub format: &'a str,
    pub compiler_generation: &'a [u8],
    pub target: &'a str,
    pub linked_inputs: &'a [u8],
    pub configuration: &'a [u8],
}

impl ArtifactKeyInputs<'_> {
    pub fn key(&self) -> CacheKey {
        let mut hasher = Hasher::new();
        hasher
            .text("artifact-key", "prelowered-v1")
            .text("phase", self.phase)
            .text("format", self.format)
            .field("compiler-generation", self.compiler_generation)
            .text("target", self.target)
            .field("linked-inputs", self.linked_inputs)
            .field("configuration", self.configuration);
        CacheKey(hasher.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_identity_binds_the_phase_target_and_exact_ordered_inputs() {
        let original = ArtifactKeyInputs {
            phase: "checked-library-bodies",
            format: "1",
            compiler_generation: b"build-a",
            target: "wasm-js",
            linked_inputs: b"ordered-stdlib-and-runtime",
            configuration: b"language=2.4;api=2.3;compose=on",
        };
        assert_eq!(original.key(), original.key());
        assert_ne!(
            original.key(),
            ArtifactKeyInputs {
                phase: "wasm-prefix",
                ..original
            }
            .key()
        );
        assert_ne!(
            original.key(),
            ArtifactKeyInputs {
                format: "2",
                ..original
            }
            .key()
        );
        assert_ne!(
            original.key(),
            ArtifactKeyInputs {
                compiler_generation: b"build-b",
                ..original
            }
            .key()
        );
        assert_ne!(
            original.key(),
            ArtifactKeyInputs {
                target: "wasm-wasi",
                ..original
            }
            .key()
        );
        assert_ne!(
            original.key(),
            ArtifactKeyInputs {
                linked_inputs: b"ordered-runtime-and-stdlib",
                ..original
            }
            .key()
        );
        assert_ne!(
            original.key(),
            ArtifactKeyInputs {
                configuration: b"language=2.4;api=2.4;compose=on",
                ..original
            }
            .key()
        );
    }
}
