//! Common code types an `expect` class actualized by an `actual typealias` as its own classifier.
//! Every target realizes the classifier the alias names instead, and Kotlin metadata records each
//! declared occurrence as that classifier abbreviated by the expect class, as kotlinc writes it.

use std::borrow::Cow;

use crate::fx_hash::HashMap;
use crate::types::TypeName;

/// The physical identities for expect classifiers and classifiers nested in them.
pub(crate) fn actualized_classifier_identities<'a>(
    expects: &'a HashMap<TypeName, TypeName>,
    nested_expects: &HashMap<TypeName, TypeName>,
) -> Cow<'a, HashMap<TypeName, TypeName>> {
    if nested_expects.is_empty() {
        return Cow::Borrowed(expects);
    }
    let mut names = expects.clone();
    names.extend(nested_expects.iter().map(|(&from, &to)| (from, to)));
    Cow::Owned(names)
}

impl super::IrFile {
    /// Name the classifier `expects` maps each actualized expect class to, keeping the expect class
    /// as the abbreviation of every declared occurrence, and the classifier `nested_expects` maps
    /// each classifier nested in one to. The class records must already be built.
    pub(crate) fn actualize_expects(
        &mut self,
        expects: &HashMap<TypeName, TypeName>,
        nested_expects: &HashMap<TypeName, TypeName>,
        common_expect_aliases: Option<&crate::fx_hash::HashSet<TypeName>>,
    ) {
        if let Some(aliases) = common_expect_aliases.filter(|aliases| !aliases.is_empty()) {
            let package = self
                .package_functions
                .iter_mut()
                .map(|fun| &mut fun.spellings)
                .chain(
                    self.package_properties
                        .iter_mut()
                        .map(|property| &mut property.spellings),
                );
            let members = self
                .class_declarations
                .values_mut()
                .flatten()
                .flat_map(|class| {
                    class
                        .methods
                        .iter_mut()
                        .map(|fun| &mut fun.spellings)
                        .chain(
                            class
                                .props
                                .iter_mut()
                                .map(|property| &mut property.spellings),
                        )
                });
            for spellings in package.chain(members) {
                spellings.record_actualized_aliases(aliases);
            }
        }
        if expects.is_empty() {
            return;
        }
        for record in self.class_declarations.values_mut().flatten() {
            record.abbreviate_actualized_expects(expects);
        }
        for function in &mut self.package_functions {
            let spellings = &mut function.spellings;
            if let Some(receiver) = function.receiver {
                spellings
                    .receiver
                    .abbreviate_actualized_expects(receiver, expects);
            }
            crate::metadata::class_declarations::abbreviate_actualized_expects(
                function.params.iter().map(|(_, ty)| *ty),
                &mut spellings.params,
                expects,
            );
            spellings
                .ret
                .abbreviate_actualized_expects(function.ret, expects);
            crate::metadata::class_declarations::abbreviate_actualized_expect_bounds(
                function
                    .type_params
                    .iter()
                    .map(|parameter| parameter.bounds.iter().copied()),
                &mut spellings.type_param_bounds,
                expects,
            );
        }
        for property in &mut self.package_properties {
            let spellings = &mut property.spellings;
            if let Some(receiver) = property.receiver {
                spellings
                    .receiver
                    .abbreviate_actualized_expects(receiver, expects);
            }
            spellings
                .ret
                .abbreviate_actualized_expects(property.ty, expects);
            spellings
                .getter_ret
                .abbreviate_actualized_expects(property.ty, expects);
            crate::metadata::class_declarations::abbreviate_actualized_expect_bounds(
                property
                    .type_params
                    .iter()
                    .map(|parameter| parameter.bounds.iter().copied()),
                &mut spellings.type_param_bounds,
                expects,
            );
        }
        for alias in self
            .package_type_aliases
            .iter_mut()
            .chain(self.class_type_aliases.values_mut().flatten())
        {
            alias
                .expansion_spelling
                .abbreviate_actualized_expects(alias.expansion, expects);
        }
        self.actualize_classifier_identities(&actualized_classifier_identities(
            expects,
            nested_expects,
        ));
    }
}
