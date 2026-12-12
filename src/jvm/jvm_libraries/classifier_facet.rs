//! The classifier half of a namespace record, composed without the key's callables.

use super::*;

impl JvmLibraries {
    /// The classifier half of the namespace record: the class, interface, object or typealias
    /// declaration at one `(namespace, name)` key, federated with the language builtin
    /// classifiers. [`Self::symbols`] composes exactly this half, and a classifier-only query
    /// reads it without building the key's callables.
    pub(super) fn classifier_facet(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> crate::libraries::ClassifierFacet {
        // A typealias is a declaration in the namespace, not a JVM nested class. Package aliases
        // come from facade metadata; classifier aliases come directly from their owner's Class
        // metadata and retain their slash-separated source identity.
        let alias_identity = match namespace {
            SymbolNamespace::Package(package) => self.cp.package_alias_identity(package, name),
            SymbolNamespace::Classifier(owner) => {
                self.cp.classifier_type_alias_identity(owner, name)
            }
        };
        // Classifier namespace: the class/interface/object (or a typealias's semantic declaration)
        // at this key. Identity probes run before any spelling is rendered. A miss interns a name
        // only when a recognized builtin family or a catalogued class file proves it exists.
        let classifier_name = alias_identity
            .or_else(|| namespace.existing_classifier(name))
            .or_else(|| match namespace {
                SymbolNamespace::Package(package) => {
                    self.builtins_customizer.classifier_name(package, name)
                }
                SymbolNamespace::Classifier(_) => None,
            })
            .or_else(|| match namespace {
                SymbolNamespace::Package(package) => {
                    crate::jvm::function_classifiers::classifier_name_in(package, name)
                }
                SymbolNamespace::Classifier(_) => None,
            })
            .or_else(|| {
                let package = match namespace {
                    SymbolNamespace::Package(package) => package,
                    SymbolNamespace::Classifier(owner) => owner.namespace(),
                };
                self.cp.load_package_builtins(package);
                namespace
                    .existing_classifier(name)
                    .and_then(|identity| self.cp.builtin_classifier_name(identity))
            })
            .or_else(|| self.proven_classifier(namespace, name));
        let classifier = classifier_name.and_then(|internal| self.classifier_record(internal));
        let from_builtins = classifier.is_some()
            && classifier_name
                .is_some_and(|identity| self.cp.builtin_classifier_name(identity).is_some());
        let classifier_declaration = classifier.as_ref().and_then(|_| match alias_identity {
            Some(identity) => {
                <Self as crate::libraries::SemanticPlatform>::type_alias_expansion(self, identity)
                    .map(crate::libraries::ClassifierDeclaration::TypeAlias)
            }
            None => classifier_name.map(crate::libraries::ClassifierDeclaration::Ordinary),
        });
        let classifier_name = classifier.as_ref().map(|classifier| {
            classifier
                .alias_target
                .unwrap_or_else(|| classifier_name.expect("classifier identity"))
        });
        // Language builtin classifiers exist independently of whether the target classpath contains
        // stdlib. Federate that classifier source with the platform record here; platform metadata wins
        // when present, while callables remain exclusively metadata/platform declarations.
        let core = EmptySymbolSource::declarations(namespace, name);
        let (classifier_name, classifier_declaration, classifier, builtin_classifier) =
            if classifier.is_some() {
                (
                    classifier_name,
                    classifier_declaration,
                    classifier,
                    from_builtins,
                )
            } else {
                (
                    core.classifier_name,
                    core.classifier_declaration.clone(),
                    core.classifier.clone(),
                    false,
                )
            };
        let classifier = classifier.map(|classifier| {
            classifier_name.map_or(classifier.clone(), |owner| {
                self.register_external_classifier(owner, classifier)
            })
        });
        crate::libraries::ClassifierFacet {
            classifier_name,
            classifier_declaration,
            classifier,
            builtin_classifier,
        }
    }
}
