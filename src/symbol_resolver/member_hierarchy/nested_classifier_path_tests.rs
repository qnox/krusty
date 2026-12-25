//! A nested classifier inherited through a supertype resolves its direct suffix segments and
//! stops at the first missing one.

use super::*;

#[test]
fn inherited_nested_classifier_path_resolves_direct_suffixes_and_stops_at_missing_segments() {
    use crate::types::type_name;

    let child = type_name("test/Child");
    let base = type_name("test/Base");
    let dir_base = type_name("test/DirBase");
    let base_dir = type_name("test/Base$Dir");
    let base_dir_sub = type_name("test/Base$Dir$Sub");
    let base_dir_sub_deep = type_name("test/Base$Dir$Sub$Deep");
    let left = type_name("test/Left");
    let right = type_name("test/Right");

    struct SuffixSource {
        base_dir: TypeName,
        base_dir_sub: TypeName,
        base_dir_sub_deep: TypeName,
        dir_base: TypeName,
    }

    impl SymbolSource for SuffixSource {
        fn classifier_symbols(
            &self,
            namespace: crate::symbol_source::SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<crate::libraries::ClassifierFacet> {
            let classifier_name = match (namespace, name) {
                (crate::symbol_source::SymbolNamespace::Classifier(owner), "Sub")
                    if owner == self.base_dir =>
                {
                    Some(self.base_dir_sub)
                }
                (crate::symbol_source::SymbolNamespace::Classifier(owner), "Deep")
                    if owner == self.base_dir_sub =>
                {
                    Some(self.base_dir_sub_deep)
                }
                (crate::symbol_source::SymbolNamespace::Classifier(owner), "OnlyInDirBase")
                    if owner == self.dir_base =>
                {
                    Some(type_name("test/DirBase$OnlyInDirBase"))
                }
                _ => None,
            };
            std::sync::Arc::new(crate::libraries::ClassifierFacet {
                classifier_name,
                ..Default::default()
            })
        }
    }

    let suffix_source = SuffixSource {
        base_dir,
        base_dir_sub,
        base_dir_sub_deep,
        dir_base,
    };

    let resolve = |spelling: &str, root: TypeName| {
        inherited_nested_classifier_path(
            spelling,
            vec![root],
            |owner| {
                if owner == child {
                    vec![base]
                } else if owner == base_dir {
                    vec![dir_base]
                } else {
                    Vec::new()
                }
            },
            |candidate| {
                matches!(
                    candidate,
                    c if c == base_dir
                        || c == type_name("test/Left$Clash")
                        || c == type_name("test/Right$Clash")
                )
            },
            &suffix_source,
        )
    };

    assert_eq!(
        resolve("Dir", child),
        InheritedNestedClassifierPath::Found(base_dir)
    );
    assert_eq!(
        resolve("Dir.Sub", child),
        InheritedNestedClassifierPath::Found(base_dir_sub)
    );
    assert_eq!(
        resolve("Dir.Sub.Deep", child),
        InheritedNestedClassifierPath::Found(base_dir_sub_deep)
    );
    assert_eq!(
        resolve("Dir.OnlyInDirBase", child),
        InheritedNestedClassifierPath::MissingSegment(UnresolvedSegment::new("OnlyInDirBase", 1))
    );
    assert_eq!(
        resolve("Missing.Sub", child),
        InheritedNestedClassifierPath::NotFound
    );
    assert_eq!(
        inherited_nested_classifier_path(
            "Clash.Sub",
            vec![left, right],
            |_| Vec::new(),
            |candidate| {
                candidate == type_name("test/Left$Clash")
                    || candidate == type_name("test/Right$Clash")
            },
            &suffix_source,
        ),
        InheritedNestedClassifierPath::Ambiguous
    );
}
