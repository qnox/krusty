//! The libraries a Kotlin/Wasm program links, as kotlinc-wasm links them.
//!
//! kotlinc-wasm keeps one declaration of each signature that several of a program's libraries
//! serialize: the first library's in the order the program lists them, whatever the libraries
//! depend on ([`Quirk::LinkBindsASignatureToTheFirstLibraryDeclaringIt`]). The program lists the
//! platform's stdlib and kotlin-test before its own libraries, so a declaration of theirs wins over
//! an equal one of a library. Since Kotlin 2.5 inline calls expand from the declaration their
//! producer compiled against before this link.

use krusty::klib_libraries::{
    KlibLibraries, KlibLibrariesOpenError, KlibLibraryInput, KlibSignatureLink,
};
use krusty::kotlin_version::{KotlinVersion, Quirk, ReferenceProfile};

/// How a program compiled under `profile` links a signature several of its libraries declare: as
/// kotlinc-wasm does, to the first library declaring it, or to the declaration each call was bound
/// to.
pub fn signature_link(profile: ReferenceProfile) -> KlibSignatureLink {
    if !profile.has(Quirk::LinkBindsASignatureToTheFirstLibraryDeclaringIt) {
        return KlibSignatureLink::DeclaringModule;
    }
    if profile.at_least(KotlinVersion::V2_5_0) {
        return KlibSignatureLink::FirstLibraryAfterInlineExpansion;
    }
    KlibSignatureLink::FirstLibrary
}

/// Open a program's libraries in kotlinc-wasm's order: `platform` (the stdlib, and kotlin-test
/// when the program has it) first, then `libraries` in the order the program lists them, each
/// signature several of them serialize linked as `profile` says.
pub fn open_program_libraries(
    platform: impl IntoIterator<Item = KlibLibraryInput>,
    libraries: impl IntoIterator<Item = KlibLibraryInput>,
    profile: ReferenceProfile,
) -> Result<KlibLibraries, KlibLibrariesOpenError> {
    let inputs = platform.into_iter().chain(libraries).collect::<Vec<_>>();
    KlibLibraries::open_linked(&inputs, signature_link(profile))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defect_links_to_the_first_library_and_its_fix_to_the_bound_declaration() {
        let fixes = krusty::kotlin_version::QuirkFixes::from_argument(&format!(
            "-Xfix-kotlinc-defects={}",
            Quirk::LinkBindsASignatureToTheFirstLibraryDeclaringIt.name()
        ))
        .unwrap()
        .unwrap();
        for (release, expected) in [
            (KotlinVersion::V2_4_21, KlibSignatureLink::FirstLibrary),
            (
                KotlinVersion::V2_5_0,
                KlibSignatureLink::FirstLibraryAfterInlineExpansion,
            ),
        ] {
            let reproduced = ReferenceProfile::of_release(release);
            assert_eq!(signature_link(reproduced), expected);
            assert_eq!(
                signature_link(reproduced.with_fixes(fixes)),
                KlibSignatureLink::DeclaringModule
            );
        }
    }
}
