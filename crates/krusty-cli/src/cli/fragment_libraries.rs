//! The libraries `-Xfragment-dependency` and `-Xfragment-friend-dependency` give a common
//! fragment. kotlinc's session for that fragment loads each one as a metadata KLIB and reports what
//! it cannot load as `info: KLIB loader: …`. Since 2.5 a non-KLIB dependency selects a root from
//! the already indexed JVM classpath. Mentioning a root as a fragment dependency never adds it to
//! the compilation's classpath. A KLIB's declarations come from
//! the metadata of the JVM standard library already on the compilation classpath only when the KLIB
//! is the standard library's own common one; any other KLIB would need its declarations read, which
//! krusty does not do for a JVM compilation, so it is refused rather than left to resolve nothing.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use krusty::jvm::fragment_library::{classify_fragment_library, FragmentLibraryKind};
use krusty::kotlin_version::{KotlinVersion, Quirk, ReferenceProfile};

use super::fragments::{CommonSession, FragmentLibrary};

/// The `unique_name` of the standard library's common KLIB, whose declarations the JVM standard
/// library on the classpath already provides.
const COMMON_STDLIB: &str = "kotlin-stdlib-common";

/// What the fragments' libraries mean for the folded compilation.
#[derive(Debug, Default, Eq, PartialEq)]
pub(super) struct FragmentLibraries {
    /// kotlinc's `info:` lines, in loading order.
    pub(super) notes: Vec<String>,
    /// JVM classpath roots named as friends.
    pub(super) friends: Vec<PathBuf>,
    /// Separate sessions whose refinement scope has neither a metadata nor a JVM library provider.
    pub(super) without_library_provider: BTreeSet<String>,
    /// KLIBs krusty cannot read declarations from.
    pub(super) refusals: Vec<String>,
}

/// Load `libraries` as kotlinc's fragment sessions do, for the common fragments analyzed in
/// `sessions`. `release` is the Kotlin release being reproduced: before 2.5 a fragment's session
/// silently ignored what it could not load as a KLIB, and had no standard library unless one of
/// its libraries was the standard library's common KLIB.
pub(super) fn load(
    libraries: &[FragmentLibrary],
    sessions: &[CommonSession],
    release: KotlinVersion,
    mut is_indexed: impl FnMut(&Path) -> bool,
) -> FragmentLibraries {
    let mut loaded = FragmentLibraries::default();
    let quirks = ReferenceProfile::of_release(release);
    let classpath_dependencies = !quirks.has(Quirk::FragmentSessionIgnoresNonKlibDependency);
    let mut standard_library_fragments: Vec<&str> = Vec::new();
    let mut jvm_provider_fragments: Vec<&str> = Vec::new();
    for library in libraries {
        let path = Path::new(&library.path);
        match classify_fragment_library(path) {
            FragmentLibraryKind::Missing => {
                if classpath_dependencies {
                    loaded
                        .notes
                        .push(format!("KLIB loader: Library not found: {}", library.path));
                }
            }
            FragmentLibraryKind::NotKlib => {
                if !classpath_dependencies {
                    continue;
                }
                // An existing non-KLIB root creates the common session's JVM provider even
                // when the class finder has no indexed declarations for this root.
                jvm_provider_fragments.push(&library.fragment);
                loaded.notes.push(format!(
                    "KLIB loader: Not a Kotlin library, or a library with invalid format: {}",
                    library.path
                ));
                let indexed =
                    (library.friend || !library.hidden_from.is_empty()) && is_indexed(path);
                if indexed && !library.hidden_from.is_empty() {
                    loaded.refusals.push(format!(
                        "krusty folds the fragments into one compilation, so it cannot keep the \
                         JVM classpath entry {} of fragment `{}` out of fragment(s) {} that do \
                         not refine it",
                        library.path,
                        library.fragment,
                        library.hidden_from.join(", ")
                    ));
                } else if indexed
                    && library.friend
                    && !loaded.friends.iter().any(|seen| seen == path)
                {
                    loaded.friends.push(path.to_path_buf());
                }
            }
            FragmentLibraryKind::Klib { unique_name } => {
                if unique_name.as_deref() == Some(COMMON_STDLIB) {
                    standard_library_fragments.push(&library.fragment);
                } else {
                    loaded.refusals.push(format!(
                        "krusty does not read the declarations of the KLIB {} that fragment `{}` \
                         depends on; only the standard library's common KLIB is supported",
                        library.path, library.fragment
                    ));
                }
            }
        }
    }
    if quirks.has(Quirk::FragmentSessionLacksJvmStandardLibrary) {
        for session in sessions {
            let has_standard_library = session
                .scope
                .iter()
                .any(|fragment| standard_library_fragments.contains(&fragment.as_str()));
            if !has_standard_library {
                loaded.refusals.push(format!(
                    "kotlinc {release} analyzes common fragment `{}` without a standard library \
                     unless a fragment dependency is its common KLIB; krusty does not reproduce \
                     that session",
                    session.fragment
                ));
            }
        }
    }
    if classpath_dependencies {
        loaded.without_library_provider.extend(
            sessions
                .iter()
                .filter(|session| {
                    !session.scope.iter().any(|fragment| {
                        let fragment = fragment.as_str();
                        standard_library_fragments.contains(&fragment)
                            || jvm_provider_fragments.contains(&fragment)
                    })
                })
                .map(|session| session.fragment.clone()),
        );
    }
    loaded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "krusty_fragment_libraries_{name}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch directory");
        dir
    }

    fn dependency(fragment: &str, path: &Path, friend: bool) -> FragmentLibrary {
        FragmentLibrary {
            fragment: fragment.to_string(),
            path: path.display().to_string(),
            friend,
            hidden_from: Vec::new(),
        }
    }

    /// An unpacked KLIB: the manifest and the module header are all `KlibArchive` reads here.
    fn klib(directory: &Path, unique_name: &str) -> PathBuf {
        let root = directory.join(unique_name);
        std::fs::create_dir_all(root.join("default/linkdata")).expect("create klib");
        std::fs::write(
            root.join("default/manifest"),
            format!("unique_name={unique_name}\n"),
        )
        .expect("write manifest");
        std::fs::write(root.join("default/linkdata/module"), b"").expect("write module");
        root
    }

    #[test]
    fn a_missing_library_is_reported_and_otherwise_ignored() {
        let missing = scratch("missing").join("nowhere/");
        let libraries = [dependency("common", &missing, false)];
        let loaded = load(&libraries, &[], KotlinVersion::V2_5_0, |_| false);
        assert_eq!(
            loaded,
            FragmentLibraries {
                notes: vec![format!(
                    "KLIB loader: Library not found: {}",
                    missing.display()
                )],
                ..FragmentLibraries::default()
            }
        );
        // kotlinc 2.4 said nothing about it.
        assert_eq!(
            load(&libraries, &[], KotlinVersion::V2_4_21, |_| false),
            FragmentLibraries::default()
        );
    }

    #[test]
    fn kotlin_2_5_attempts_to_load_non_klib_fragment_libraries() {
        let directory = scratch("classes");
        let jar = directory.join("dep.jar");
        std::fs::write(&jar, b"not a zip").expect("write jar");
        let friend = directory.join("internal");
        std::fs::create_dir_all(&friend).expect("create class directory");
        let libraries = [
            dependency("common", &directory, false),
            dependency("common", &jar, false),
            dependency("common", &friend, true),
        ];
        let invalid = |path: &Path| {
            format!(
                "KLIB loader: Not a Kotlin library, or a library with invalid format: {}",
                path.display()
            )
        };
        let notes = vec![invalid(&directory), invalid(&jar), invalid(&friend)];

        assert_eq!(
            load(&libraries, &[], KotlinVersion::V2_5_0, |path| path
                == friend),
            FragmentLibraries {
                notes,
                friends: vec![friend],
                ..FragmentLibraries::default()
            }
        );
        // kotlinc 2.4 left the library out of the fragment's session without a note.
        assert_eq!(
            load(&libraries, &[], KotlinVersion::V2_4_21, |_| false),
            FragmentLibraries::default()
        );
    }

    #[test]
    fn a_classpath_entry_hidden_from_a_source_fragment_is_refused() {
        let directory = scratch("hidden");
        let mut library = dependency("middle", &directory, false);
        library.hidden_from = vec!["common".to_string()];
        let unindexed = load(
            std::slice::from_ref(&library),
            &[],
            KotlinVersion::V2_5_0,
            |_| false,
        );
        assert!(unindexed.refusals.is_empty());
        let loaded = load(&[library], &[], KotlinVersion::V2_5_0, |path| {
            path == directory
        });
        assert_eq!(
            loaded,
            FragmentLibraries {
                notes: vec![format!(
                    "KLIB loader: Not a Kotlin library, or a library with invalid format: {}",
                    directory.display()
                )],
                refusals: vec![format!(
                    "krusty folds the fragments into one compilation, so it cannot keep the \
                     JVM classpath entry {} of fragment `middle` out of fragment(s) common that \
                     do not refine it",
                    directory.display()
                )],
                ..FragmentLibraries::default()
            }
        );
    }

    #[test]
    fn the_common_standard_library_klib_is_loaded_silently() {
        let directory = scratch("stdlib");
        let stdlib = klib(&directory, COMMON_STDLIB);
        assert_eq!(
            load(
                &[dependency("common", &stdlib, false)],
                &[session("common", &["common"])],
                KotlinVersion::V2_4_21,
                |_| false,
            ),
            FragmentLibraries::default()
        );
    }

    fn session(fragment: &str, scope: &[&str]) -> CommonSession {
        CommonSession {
            fragment: fragment.to_string(),
            scope: scope.iter().map(ToString::to_string).collect(),
        }
    }

    /// Before 2.5 a common session's standard library is the common KLIB of it or a fragment it
    /// refines; without one krusty refuses rather than compile what that session rejects.
    #[test]
    fn a_common_session_without_the_standard_library_klib_is_refused_before_2_5() {
        let directory = scratch("no_stdlib");
        let stdlib = klib(&directory, COMMON_STDLIB);
        let libraries = [dependency("common", &stdlib, false)];
        let sessions = [
            session("common", &["common"]),
            session("middle", &["middle", "common"]),
            session("other", &["other"]),
        ];
        assert_eq!(
            load(&libraries, &sessions, KotlinVersion::V2_4_21, |_| false),
            FragmentLibraries {
                refusals: vec![
                    "kotlinc 2.4.21 analyzes common fragment `other` without a standard library \
                     unless a fragment dependency is its common KLIB; krusty does not reproduce \
                     that session"
                        .to_string()
                ],
                ..FragmentLibraries::default()
            }
        );
        assert_eq!(
            load(&[], &sessions, KotlinVersion::V2_5_0, |_| false),
            FragmentLibraries {
                without_library_provider: ["common", "middle", "other"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                ..FragmentLibraries::default()
            }
        );
        let directory = scratch("jvm-provider");
        let dependency = dependency("middle", &directory, false);
        assert_eq!(
            load(&[dependency], &sessions, KotlinVersion::V2_5_0, |_| false)
                .without_library_provider,
            ["common", "other"].into_iter().map(str::to_owned).collect(),
        );
    }

    #[test]
    fn another_klib_is_refused_because_its_declarations_are_not_read() {
        let directory = scratch("other");
        let other = klib(&directory, "other-library");
        assert_eq!(
            load(
                &[dependency("common", &other, true)],
                &[],
                KotlinVersion::newest(),
                |_| false,
            ),
            FragmentLibraries {
                refusals: vec![format!(
                    "krusty does not read the declarations of the KLIB {} that fragment \
                     `common` depends on; only the standard library's common KLIB is supported",
                    other.display()
                )],
                ..FragmentLibraries::default()
            }
        );
    }
}
