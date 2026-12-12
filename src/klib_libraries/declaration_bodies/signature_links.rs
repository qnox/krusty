//! How a program links a declaration signature that several of its libraries serialize.
//!
//! A public signature is unique only inside one KLIB, so two libraries may each declare
//! `shared.answer()`: two internal functions of unrelated modules, or two public ones that
//! different libraries of the program compile against. The checker binds every call to the
//! declaration its module sees. kotlinc's linkers instead keep one declaration per signature for
//! the whole program and link every reference to that signature there, from the program and from
//! every library body. Kotlin/Native keeps the one of the last library in its library order that
//! serializes it (kotlinc's `LinkBindsASignatureToTheLastLibraryDeclaringIt` quirk), Kotlin/Wasm
//! the one of the first library in its input order
//! (`LinkBindsASignatureToTheFirstLibraryDeclaringIt`). From Kotlin 2.5 both platforms expand inline
//! calls from the declaration they were bound to. Native's first-library linker only considers
//! non-inline winners and uses its dependency order; Wasm's still considers every declaration.
//! Each backend decides which link its program uses. The provider names no target or release.

use crate::fx_hash::{HashMap, HashSet};
use crate::metadata::klib_ir::KlibIrSignature;

/// Which declaration a reference to a signature several libraries serialize links to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum KlibSignatureLink {
    /// The declaration of the module the reference was bound to.
    #[default]
    DeclaringModule,
    /// The declaration of the last library, in kotlinc's library order, that serializes the
    /// signature, whatever module the reference was bound to.
    LastLibrary,
    /// The first library in program input order that serializes an exact signature, including
    /// when a single library owns it outside the producer's manifest dependencies.
    FirstLibrary,
    /// Like `FirstLibrary`, but inline references keep the declaration they were bound to. An
    /// ordinary reference can still link to a declaration that happens to be inline.
    FirstLibraryAfterInlineExpansion,
    /// The declaration of the first library, in kotlinc's library order, that serializes the
    /// signature, whatever module the reference was bound to, except an inline function's: a
    /// reference to one stays with the declaration it was bound to.
    FirstLibraryExceptInline,
}

impl KlibSignatureLink {
    pub(super) fn preserves_inline_references(self) -> bool {
        matches!(
            self,
            Self::FirstLibraryAfterInlineExpansion | Self::FirstLibraryExceptInline
        )
    }

    pub(in crate::klib_libraries) fn uses_whole_program_owners(self) -> bool {
        matches!(
            self,
            Self::FirstLibrary | Self::FirstLibraryAfterInlineExpansion
        )
    }
}

/// Indices of the libraries that serialize one signature. The usual single-owner case needs no
/// separate allocation, and all link policies share the same ownership inventory.
pub(super) struct SignatureOwners {
    first: usize,
    others: Vec<usize>,
}

impl SignatureOwners {
    pub(super) fn new(first: usize) -> Self {
        Self {
            first,
            others: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, library: usize) {
        self.others.push(library);
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        std::iter::once(self.first).chain(self.others.iter().copied())
    }

    pub(super) fn unique(&self) -> Option<usize> {
        self.others.is_empty().then_some(self.first)
    }
}

/// Which of the libraries serializing a signature, in a link order, wins it.
#[derive(Clone, Copy)]
pub(super) enum Winner {
    First,
    Last,
}

/// The library order kotlinc's library resolver gives a compilation: each input in input order,
/// preceded by those of its dependencies, in manifest order, not already listed. A dependency no
/// input provides has no place in it.
pub(super) fn library_order<'a>(
    inputs: impl IntoIterator<Item = (&'a str, &'a [String])>,
) -> Vec<String> {
    let inputs = inputs.into_iter().collect::<Vec<_>>();
    let dependencies = inputs
        .iter()
        .map(|&(module, dependencies)| (module, dependencies))
        .collect::<HashMap<_, _>>();
    let mut order = Vec::with_capacity(inputs.len());
    let mut visited = HashSet::default();
    for &(module, _) in &inputs {
        visit(module, &dependencies, &mut visited, &mut order);
    }
    order
}

fn visit<'a>(
    module: &'a str,
    dependencies: &HashMap<&'a str, &'a [String]>,
    visited: &mut HashSet<&'a str>,
    order: &mut Vec<String>,
) {
    let Some(&edges) = dependencies.get(module) else {
        return;
    };
    if !visited.insert(module) {
        return;
    }
    for dependency in edges {
        visit(dependency, dependencies, visited, order);
    }
    order.push(module.to_owned());
}

/// The module each signature that several libraries serialize links to: the `winner` of those
/// libraries in `order`. A signature one library alone serializes, or a file-local one, links where
/// it was bound and has no entry.
pub(super) fn signature_links<'a>(
    order: &[String],
    winner: Winner,
    owners: impl IntoIterator<Item = (&'a str, &'a KlibIrSignature)>,
) -> HashMap<KlibIrSignature, String> {
    let position = order
        .iter()
        .enumerate()
        .map(|(index, module)| (module.as_str(), index))
        .collect::<HashMap<_, _>>();
    let mut providers = HashMap::<KlibIrSignature, Vec<&str>>::default();
    for (module, signature) in owners {
        if matches!(
            signature,
            KlibIrSignature::Public(_) | KlibIrSignature::Accessor(_)
        ) {
            providers.entry(signature.clone()).or_default().push(module);
        }
    }
    providers
        .into_iter()
        .filter(|(_, modules)| modules.len() > 1)
        .filter_map(|(signature, modules)| {
            Some((
                signature,
                winning_module(&position, winner, modules)?.to_owned(),
            ))
        })
        .collect()
}

/// The `winner` among `modules` by their position in a link order; a module the order does not
/// place cannot win.
pub(super) fn winning_module<'a>(
    position: &HashMap<&str, usize>,
    winner: Winner,
    modules: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let placed = modules
        .into_iter()
        .filter_map(|module| Some((*position.get(module)?, module)));
    match winner {
        Winner::First => placed.min(),
        Winner::Last => placed.max(),
    }
    .map(|(_, module)| module)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(inputs: &[(&str, &[&str])]) -> Vec<String> {
        let owned = inputs
            .iter()
            .map(|&(module, dependencies)| {
                (
                    module,
                    dependencies
                        .iter()
                        .map(|&dependency| dependency.to_owned())
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>();
        library_order(
            owned
                .iter()
                .map(|(module, dependencies)| (*module, dependencies.as_slice())),
        )
    }

    /// kotlinc-native 2.4.21 links `-l ca -l cb -l pa -l pb` as `pa ca pb cb` and
    /// `-l cb -l ca -l pa -l pb` as `pb cb pa ca`, where `ca` depends on `pa` and `cb` on `pb`.
    #[test]
    fn a_library_follows_the_dependencies_it_lists_first() {
        assert_eq!(
            order(&[("ca", &["pa"]), ("cb", &["pb"]), ("pa", &[]), ("pb", &[])]),
            ["pa", "ca", "pb", "cb"]
        );
        assert_eq!(
            order(&[("cb", &["pb"]), ("ca", &["pa"]), ("pa", &[]), ("pb", &[])]),
            ["pb", "cb", "pa", "ca"]
        );
        assert_eq!(
            order(&[("pb", &[]), ("pa", &[]), ("cb", &["pb"]), ("ca", &["pa"])]),
            ["pb", "pa", "cb", "ca"]
        );
    }

    #[test]
    fn a_dependency_no_input_provides_has_no_place() {
        assert_eq!(
            order(&[("main", &["absent", "lib"]), ("lib", &[])]),
            ["lib", "main"]
        );
    }

    fn shared_signatures() -> [KlibIrSignature; 3] {
        let shared = KlibIrSignature::Public(
            crate::metadata::id_signature::KlibPublicIdSignature::classifier(
                crate::types::type_name("shared/Answer"),
            ),
        );
        let alone = KlibIrSignature::Public(
            crate::metadata::id_signature::KlibPublicIdSignature::classifier(
                crate::types::type_name("shared/Alone"),
            ),
        );
        let local = KlibIrSignature::FileLocal { file: 0, slot: 0 };
        [shared, alone, local]
    }

    fn links(winner: Winner) -> HashMap<KlibIrSignature, String> {
        let [shared, alone, local] = shared_signatures();
        let order = ["first", "second", "third"].map(str::to_owned);
        signature_links(
            &order,
            winner,
            [
                ("third", &shared),
                ("first", &shared),
                ("second", &shared),
                ("first", &alone),
                ("first", &local),
                ("second", &local),
            ],
        )
    }

    #[test]
    fn the_last_library_serializing_a_signature_wins_it() {
        let [shared, ..] = shared_signatures();
        assert_eq!(
            links(Winner::Last),
            HashMap::from_iter([(shared, "third".to_owned())])
        );
    }

    /// kotlinc-wasm 2.4.21 links `-libraries ca:cb:pa:pb` and `cb:pa:pb:ca` to `pa`'s `p.answer()`
    /// and `pb:ca:cb:pa` to `pb`'s, whatever the libraries depend on.
    #[test]
    fn the_first_library_serializing_a_signature_wins_it() {
        let [shared, ..] = shared_signatures();
        assert_eq!(
            links(Winner::First),
            HashMap::from_iter([(shared, "first".to_owned())])
        );
    }
}
