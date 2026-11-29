//! How a program links a declaration signature that several of its libraries serialize.
//!
//! A public signature is unique only inside one KLIB, so two libraries may each declare
//! `shared.answer()`: two internal functions of unrelated modules, or two public ones that
//! different libraries of the program compile against. The checker binds every call to the
//! declaration its module sees. Kotlin/Native's linker instead keeps one declaration per signature
//! for the whole program, the one of the last library in its library order that serializes it, and
//! links every reference to that signature there, from the program and from every library body
//! (kotlinc's `LinkBindsASignatureToTheLastLibraryDeclaringIt` quirk). The Native backend decides
//! which link its program uses; the provider names no target and no release.

use crate::fx_hash::{HashMap, HashSet};
use crate::metadata::klib_ir::KlibIrSignature;

/// Which declaration a reference to a signature several libraries serialize links to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KlibSignatureLink {
    /// The declaration of the module the reference was bound to.
    #[default]
    DeclaringModule,
    /// The declaration of the last library, in kotlinc's library order, that serializes the
    /// signature, whatever module the reference was bound to.
    LastLibrary,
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

/// The module each signature that several libraries serialize links to under
/// [`KlibSignatureLink::LastLibrary`]. A signature one library alone serializes, or a file-local
/// one, links where it was bound and has no entry.
pub(super) fn last_library_links<'a>(
    order: &[String],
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
            let last = modules
                .into_iter()
                .filter_map(|module| Some((*position.get(module)?, module)))
                .max()?;
            Some((signature, last.1.to_owned()))
        })
        .collect()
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

    #[test]
    fn the_last_library_serializing_a_signature_wins_it() {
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
        let order = ["first", "second", "third"].map(str::to_owned);
        let links = last_library_links(
            &order,
            [
                ("third", &shared),
                ("first", &shared),
                ("second", &shared),
                ("first", &alone),
                ("first", &local),
                ("second", &local),
            ],
        );
        assert_eq!(links, HashMap::from_iter([(shared, "third".to_owned())]));
    }
}
