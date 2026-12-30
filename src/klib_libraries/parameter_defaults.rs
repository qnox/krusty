//! Constant default arguments, read from each declaration's serialized IR.
//!
//! Metadata says only that a parameter has a default; its value is the parameter's IR default
//! expression. A constant default is published as a [`DefaultValue`], which a call site that omits
//! the argument passes itself. Any other default (a call, a reference to another parameter) is
//! not a closed value and stays unpublished, so such a call is rejected rather than miscompiled.

use std::sync::{Arc, OnceLock};

use crate::fx_hash::{HashMap, HashSet};

use crate::libraries::DefaultValue;
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrExprId, KlibIrExprKind, KlibIrFunction,
};
use crate::metadata::klib_ir::{
    KlibIrConstant, KlibIrModuleTrees, KlibIrSignature, KlibIrSymbolKind,
};

/// The declarations whose IR a compilation reads for defaults: those metadata marks as having a
/// parameter with a default. A declaration it does not mark has no default to read, so its tree
/// is not decoded for them.
#[derive(Default)]
pub(super) struct DefaultSelection {
    defaulted: HashSet<(String, KlibPublicIdSignature)>,
    /// Exact top-level function identities whose selected metadata came from the typed platform
    /// stdlib input. A manifest cannot add an identity to this set.
    authoritative_functions: HashSet<(String, KlibPublicIdSignature)>,
}

impl DefaultSelection {
    pub(super) fn insert(&mut self, module: Option<&str>, signature: &KlibPublicIdSignature) {
        let Some(module) = module else {
            return;
        };
        self.defaulted
            .insert((module.to_owned(), signature.clone()));
    }

    /// Add what `other` selects.
    #[cfg(test)]
    pub(super) fn absorb(&mut self, other: DefaultSelection) {
        self.defaulted.extend(other.defaulted);
        self.authoritative_functions
            .extend(other.authoritative_functions);
    }

    fn selects(&self, module: &str, signature: &KlibIrSignature) -> bool {
        matches!(
            signature,
            KlibIrSignature::Public(public)
                if self.defaulted.contains(&(module.to_owned(), public.clone()))
        )
    }

    pub(super) fn select_authoritative_function(
        &mut self,
        module: Option<&str>,
        signature: &KlibPublicIdSignature,
    ) {
        if let Some(module) = module {
            self.authoritative_functions
                .insert((module.to_owned(), signature.clone()));
        }
    }

    fn selected_authoritative_function(&self, module: &str, signature: &KlibIrSignature) -> bool {
        matches!(
            signature,
            KlibIrSignature::Public(public)
                if self.authoritative_functions.contains(&(module.to_owned(), public.clone()))
        )
    }
}

/// The constant defaults of one declaration, read from its library's IR the first time they are
/// asked for. A declaration no selected library declares has none and reads nothing.
#[derive(Clone, Default)]
pub(super) struct DeclaredDefaults {
    source: Option<Arc<DefaultsSource>>,
}

struct DefaultsSource {
    trees: Arc<KlibIrModuleTrees>,
    signature: KlibIrSignature,
    read: OnceLock<ReadDefaults>,
}

/// What a declaration's IR gives for each value parameter: the closed constant it denotes, and
/// the annotation construction it denotes when that needs its annotation class to close. Both are
/// empty when no parameter has one.
#[derive(Default)]
struct ReadDefaults {
    constants: Vec<Option<DefaultValue>>,
    annotations: Vec<Option<AnnotationConstruction>>,
}

/// A default that constructs an annotation: the constructor it calls and the value of each
/// argument it writes. An annotation class supplies its member types and the declaration defaults
/// of the members it omits, so the construction closes only where the class is published.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct AnnotationConstruction {
    pub(super) constructor: KlibPublicIdSignature,
    /// The written arguments by the declaration ordinal of the member each one sets.
    pub(super) arguments: Vec<(usize, ConstructionArgument)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum ConstructionArgument {
    Constant(DefaultValue),
    Annotation(AnnotationConstruction),
}

impl DeclaredDefaults {
    /// Defaults already read, for a test that records them without an IR tree.
    #[cfg(test)]
    fn known(values: Vec<Option<DefaultValue>>) -> Self {
        let read = OnceLock::new();
        let _ = read.set(ReadDefaults {
            constants: if values.iter().any(Option::is_some) {
                values
            } else {
                Vec::new()
            },
            annotations: Vec::new(),
        });
        Self {
            source: Some(Arc::new(DefaultsSource {
                trees: Arc::default(),
                signature: KlibIrSignature::FileLocal { file: 0, slot: 0 },
                read,
            })),
        }
    }

    /// One entry per value parameter; empty when the declaration has no constant default.
    pub(super) fn get(&self) -> Vec<Option<DefaultValue>> {
        self.read()
            .map(|read| read.constants.clone())
            .unwrap_or_default()
    }

    /// One entry per value parameter: the annotation construction its default is. Empty when no
    /// parameter's default constructs an annotation.
    pub(super) fn annotation_constructions(&self) -> Vec<Option<AnnotationConstruction>> {
        self.read()
            .map(|read| read.annotations.clone())
            .unwrap_or_default()
    }

    fn read(&self) -> Option<&ReadDefaults> {
        let source = self.source.as_ref()?;
        Some(source.read.get_or_init(|| {
            let Some((arena, function)) = source.trees.function(&source.signature) else {
                return ReadDefaults::default();
            };
            let constants = value_parameter_defaults(arena, function);
            let annotations = value_parameter_annotations(arena, function);
            ReadDefaults {
                constants: if constants.iter().any(Option::is_some) {
                    constants
                } else {
                    Vec::new()
                },
                annotations: if annotations.iter().any(Option::is_some) {
                    annotations
                } else {
                    Vec::new()
                },
            }
        }))
    }
}

impl PartialEq for DeclaredDefaults {
    fn eq(&self, other: &Self) -> bool {
        match (&self.source, &other.source) {
            (None, None) => true,
            (Some(left), Some(right)) => {
                Arc::ptr_eq(left, right)
                    || (Arc::ptr_eq(&left.trees, &right.trees) && left.signature == right.signature)
            }
            _ => false,
        }
    }
}

/// The declarations whose constant defaults a library's IR supplies, by the declaration's linkable
/// identity. Opening reads no IR: the defaults of a declaration are read when first asked for.
#[derive(Default)]
pub(super) struct ParameterDefaults {
    /// Every identity a library already declared, with where its constant defaults are read from
    /// when a selected library supplies them.
    declared: HashMap<(String, KlibIrSignature), DeclaredDefaults>,
}

impl ParameterDefaults {
    /// Record that `module` declares `signature` when `trees` declares it, and that its defaults
    /// are read from `trees` when `selection` selects it.
    pub(super) fn add_function(
        &mut self,
        module: &str,
        trees: &Arc<KlibIrModuleTrees>,
        signature: &KlibIrSignature,
        selection: &DefaultSelection,
        compiler_builtin_owner: bool,
    ) {
        if !trees.declares_function(signature) {
            return;
        }
        let defaults = if selection.selects(module, signature) {
            DeclaredDefaults {
                source: Some(Arc::new(DefaultsSource {
                    trees: Arc::clone(trees),
                    signature: signature.clone(),
                    // A function with no serialized default has nothing to read, which the
                    // structure says without decoding the tree its body and members sit in.
                    read: if trees.has_parameter_defaults(signature) == Some(false) {
                        OnceLock::from(ReadDefaults::default())
                    } else {
                        OnceLock::new()
                    },
                })),
            }
        } else {
            DeclaredDefaults::default()
        };
        self.record_selected(
            module,
            signature.clone(),
            defaults,
            selection,
            compiler_builtin_owner,
        );
    }

    fn record_selected(
        &mut self,
        module: &str,
        signature: KlibIrSignature,
        defaults: DeclaredDefaults,
        selection: &DefaultSelection,
        compiler_builtin_owner: bool,
    ) {
        // Defaults follow the exact declaration selected by the inventory. Ordinary repeated
        // identities remain first-wins. Only a function whose selected declaration is from the
        // typed platform stdlib may replace a dependency-first record, including clearing a
        // conflicting constant when the authoritative IR has no closed constant default.
        let selected_authoritative = selection.selected_authoritative_function(module, &signature);
        // A dependency tree can be decoded because another overload under the same top-level name
        // is defaulted. It still cannot contribute defaults for an exact signature whose selected
        // declaration belongs to the platform stdlib, even if that stdlib has no indexed IR body.
        if !compiler_builtin_owner && selected_authoritative {
            return;
        }
        let replace = compiler_builtin_owner && selected_authoritative;
        let identity = (module.to_owned(), signature);
        if replace {
            self.declared.insert(identity, defaults);
        } else {
            self.declared.entry(identity).or_insert(defaults);
        }
    }

    /// The constant defaults of the declaration under `signature`.
    pub(super) fn of(&self, module: Option<&str>, signature: &KlibIrSignature) -> DeclaredDefaults {
        let Some(module) = module else {
            return DeclaredDefaults::default();
        };
        self.declared
            .get(&(module.to_owned(), signature.clone()))
            .cloned()
            .unwrap_or_default()
    }
}

/// The default of one value parameter as its library serialized it: the IR expression, and the
/// closed value it denotes when it is a constant.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct KlibParameterDefault {
    pub(crate) expression: KlibIrExprId,
    pub(crate) constant: Option<DefaultValue>,
}

/// The default of value parameter `parameter` of `function`, a declaration of `arena`'s tree;
/// `None` when it declares none. Receivers and context parameters are not value parameters.
pub(crate) fn parameter_default(
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    parameter: usize,
) -> Option<KlibParameterDefault> {
    let expression = function.regular_parameters.get(parameter)?.default_value?;
    let constant = match &arena.expr(expression).kind {
        KlibIrExprKind::Const(constant) => Some(constant_value(constant)),
        _ => None,
    };
    Some(KlibParameterDefault {
        expression,
        constant,
    })
}

/// One entry per value parameter: its constant default, if it has one.
fn value_parameter_defaults(
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Vec<Option<DefaultValue>> {
    (0..function.regular_parameters.len())
        .map(|parameter| parameter_default(arena, function, parameter)?.constant)
        .collect()
}

/// One entry per value parameter: the annotation construction its default is, if it is one.
fn value_parameter_annotations(
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Vec<Option<AnnotationConstruction>> {
    (0..function.regular_parameters.len())
        .map(|parameter| {
            let expression = parameter_default(arena, function, parameter)?.expression;
            annotation_construction(arena, expression)
        })
        .collect()
}

/// The construction `expression` is, when it calls a constructor and every argument it writes is a
/// constant or itself such a construction. Any other argument leaves the construction open.
fn annotation_construction(
    arena: &KlibIrArena,
    expression: KlibIrExprId,
) -> Option<AnnotationConstruction> {
    let KlibIrExprKind::ConstructorCall { access, .. } = &arena.expr(expression).kind else {
        return None;
    };
    if access.symbol.kind != KlibIrSymbolKind::Constructor {
        return None;
    }
    let KlibIrSignature::Public(constructor) = &access.symbol.signature else {
        return None;
    };
    let values = match &access.arguments {
        KlibIrArguments::Flat(values) => values.as_slice(),
        KlibIrArguments::Split {
            dispatch_receiver: None,
            extension_receiver: None,
            values,
        } => values.as_slice(),
        KlibIrArguments::Split { .. } => return None,
    };
    let mut arguments = Vec::new();
    for (ordinal, value) in values.iter().enumerate() {
        let Some(value) = value else {
            continue;
        };
        let argument = match &arena.expr(*value).kind {
            KlibIrExprKind::Const(constant) => {
                ConstructionArgument::Constant(constant_value(constant))
            }
            KlibIrExprKind::ConstructorCall { .. } => {
                ConstructionArgument::Annotation(annotation_construction(arena, *value)?)
            }
            _ => return None,
        };
        arguments.push((ordinal, argument));
    }
    Some(AnnotationConstruction {
        constructor: constructor.clone(),
        arguments,
    })
}

fn constant_value(constant: &KlibIrConstant) -> DefaultValue {
    match constant {
        KlibIrConstant::Null => DefaultValue::Null,
        KlibIrConstant::Boolean(value) => DefaultValue::Bool(*value),
        KlibIrConstant::Char(value) => DefaultValue::Char(*value),
        KlibIrConstant::Byte(value) => DefaultValue::Int(i64::from(*value)),
        KlibIrConstant::Short(value) => DefaultValue::Int(i64::from(*value)),
        KlibIrConstant::Int(value) => DefaultValue::Int(i64::from(*value)),
        KlibIrConstant::Long(value) => DefaultValue::Long(*value),
        KlibIrConstant::Float(value) => DefaultValue::Float(*value),
        KlibIrConstant::Double(value) => DefaultValue::Double(*value),
        KlibIrConstant::String(value) => DefaultValue::Str(value.as_str().into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::klib_libraries::classifier_records::classifier_record;
    use crate::klib_libraries::external_identities::ExternalIdentities;
    use crate::klib_libraries::inventory::PackageInventory;
    use crate::libraries::TypeKind;
    use crate::metadata::id_signature::KlibAccessorIdSignature;
    use crate::metadata::semantic::{
        KotlinClass, KotlinConstructor, KotlinFunction, KotlinFunctionTypeShape, KotlinModality,
        KotlinPackage, KotlinType,
    };
    use crate::types::{type_name, Visibility};

    fn class(internal: &str) -> KotlinType {
        KotlinType::Class {
            internal: internal.to_owned(),
            args: Vec::new(),
            nullable: false,
            shape: KotlinFunctionTypeShape::default(),
        }
    }

    fn defaulted_box() -> KotlinPackage {
        let classifier = KotlinClass {
            supertypes: vec!["kotlin/Any".to_owned()],
            supertype_tys: vec![class("kotlin/Any")],
            members: Vec::new(),
            functions: Vec::new(),
            properties: Vec::new(),
            type_aliases: Vec::new(),
            constructors: vec![KotlinConstructor {
                deprecated_hidden: false,
                annotation_applications: Vec::new(),
                is_primary: true,
                params: vec![class("kotlin/Int")],
                param_names: vec!["value".to_owned()],
                param_defaults: vec![true],
                vararg: None,
                visibility: Visibility::Public,
            }],
            companion_name: None,
            type_params: Vec::new(),
            kind: TypeKind::Class,
            is_fun_interface: false,
            visibility: Visibility::Public,
            is_expect: false,
            enum_entries: Vec::new(),
            has_enum_entries: false,
            sealed_subclasses: Vec::new(),
            inline_class_property: None,
            modality: KotlinModality::Final,
            is_nested: false,
            is_inner: false,
            metadata_flags: 0,
            annotations: Vec::new(),
            nullable_member_returns: Vec::new(),
        };
        KotlinPackage {
            classes: [("fixture/Box".to_owned(), classifier)]
                .into_iter()
                .collect(),
            ..KotlinPackage::default()
        }
    }

    fn function_with_default(name: &str, parameter: &str, defaulted: bool) -> KotlinFunction {
        KotlinFunction {
            name: name.to_owned(),
            receiver: None,
            param_names: vec!["value".to_owned()],
            param_defaults: vec![defaulted],
            inline_modifiers: vec![crate::types::InlineParameterModifier::None],
            params: vec![class(parameter)],
            ret: class("kotlin/Unit"),
            formals: Vec::new(),
            vararg: None,
            visibility: Visibility::Public,
            modality: KotlinModality::Final,
            is_inline: false,
            has_reified_type_params: false,
            is_suspend: false,
            is_operator: false,
            is_infix: false,
            is_synthesized: false,
            is_expect: false,
            is_external: false,
            is_static: false,
            context_count: 0,
            context_kinds: Vec::new(),
            annotations: Vec::new(),
            annotation_applications: Vec::new(),
            return_value_status: Default::default(),
            contract: None,
            equality_bound: None,
        }
    }

    fn selected_authoritative_default() -> (DefaultSelection, KlibIrSignature) {
        let inventory = PackageInventory::from_package_inputs(vec![
            (
                vec!["fixture".to_owned()],
                KotlinPackage {
                    functions: vec![function_with_default("selected", "kotlin/Int", true)],
                    ..KotlinPackage::default()
                },
                false,
                false,
                Some("dependency".to_owned()),
            ),
            (
                vec!["fixture".to_owned()],
                KotlinPackage {
                    functions: vec![function_with_default("selected", "kotlin/Int", true)],
                    ..KotlinPackage::default()
                },
                true,
                false,
                Some("stdlib".to_owned()),
            ),
        ])
        .expect("the duplicate function is signable");
        let signature = KlibIrSignature::Public(
            inventory
                .functions(type_name("fixture"), "selected")
                .next()
                .expect("the authoritative function is selected")
                .signature
                .clone(),
        );
        (inventory.default_selection(), signature)
    }

    fn same_name_overload_selection() -> (DefaultSelection, KlibIrSignature, KlibIrSignature) {
        let inventory = PackageInventory::from_package_inputs(vec![
            (
                vec!["fixture".to_owned()],
                KotlinPackage {
                    functions: vec![
                        function_with_default("shared", "kotlin/Int", true),
                        function_with_default("shared", "kotlin/String", true),
                    ],
                    ..KotlinPackage::default()
                },
                false,
                false,
                Some("dependency".to_owned()),
            ),
            (
                vec!["fixture".to_owned()],
                KotlinPackage {
                    // The selected authoritative overload declares no default. The other
                    // dependency overload makes the coarse top-level `shared` tree eligible.
                    functions: vec![function_with_default("shared", "kotlin/Int", false)],
                    ..KotlinPackage::default()
                },
                true,
                false,
                Some("stdlib".to_owned()),
            ),
        ])
        .expect("the overloads are signable");
        let authoritative = inventory
            .functions(type_name("fixture"), "shared")
            .find(|function| function.compiler_builtin_owner)
            .expect("the authoritative overload is selected")
            .signature
            .clone();
        let dependency = inventory
            .functions(type_name("fixture"), "shared")
            .find(|function| !function.compiler_builtin_owner)
            .expect("the dependency overload remains selected")
            .signature
            .clone();
        (
            inventory.default_selection(),
            KlibIrSignature::Public(authoritative),
            KlibIrSignature::Public(dependency),
        )
    }

    #[test]
    fn constructor_defaults_are_published_on_the_ordinary_callable() {
        let mut inventory = PackageInventory::from_package_inputs(vec![(
            vec!["fixture".to_owned()],
            defaulted_box(),
            false,
            false,
            Some("fixture".to_owned()),
        )])
        .expect("the fixture is signable");
        let identity = type_name("fixture/Box");
        let signature = inventory
            .classifier(identity)
            .expect("the class is published")
            .constructors[0]
            .signature
            .clone();
        let mut defaults = ParameterDefaults::default();
        defaults.declared.insert(
            ("fixture".to_owned(), KlibIrSignature::Public(signature)),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(7))]),
        );
        inventory.attach_defaults(&defaults);

        let published = classifier_record(&inventory, &ExternalIdentities::default(), identity)
            .expect("the class record is published");
        assert_eq!(
            published.constructors[0].default_values,
            [Some(DefaultValue::Int(7))]
        );
    }

    #[test]
    fn repeated_identity_keeps_the_first_librarys_defaults() {
        let inventory = PackageInventory::from_packages(vec![(
            vec!["fixture".to_owned()],
            defaulted_box(),
            false,
        )])
        .expect("the fixture is signable");
        let signature = KlibIrSignature::Public(
            inventory
                .classifier(type_name("fixture/Box"))
                .expect("the class is published")
                .constructors[0]
                .signature
                .clone(),
        );
        let mut defaults = ParameterDefaults::default();
        defaults.record_selected(
            "fixture",
            signature.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(7))]),
            &DefaultSelection::default(),
            false,
        );
        defaults.record_selected(
            "fixture",
            signature.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(9))]),
            &DefaultSelection::default(),
            false,
        );
        assert_eq!(
            defaults.of(Some("fixture"), &signature).get(),
            [Some(DefaultValue::Int(7))]
        );
    }

    #[test]
    fn equal_signatures_keep_each_modules_own_default() {
        let mut ordinary = defaulted_box();
        ordinary
            .classes
            .get_mut("fixture/Box")
            .expect("fixture class")
            .visibility = Visibility::Internal;
        let mut friend = defaulted_box();
        friend
            .classes
            .get_mut("fixture/Box")
            .expect("fixture class")
            .visibility = Visibility::Internal;
        let mut inventory = PackageInventory::from_package_inputs(vec![
            (
                vec!["fixture".to_owned()],
                ordinary,
                false,
                false,
                Some("ordinary".to_owned()),
            ),
            (
                vec!["fixture".to_owned()],
                friend,
                false,
                true,
                Some("friend".to_owned()),
            ),
        ])
        .expect("equal declarations from distinct modules are signable");
        let signature = KlibIrSignature::Public(
            inventory
                .classifier(type_name("fixture/Box"))
                .expect("the class is published")
                .constructors[0]
                .signature
                .clone(),
        );
        let mut defaults = ParameterDefaults::default();
        defaults.record_selected(
            "ordinary",
            signature.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(7))]),
            &DefaultSelection::default(),
            false,
        );
        defaults.record_selected(
            "friend",
            signature.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(9))]),
            &DefaultSelection::default(),
            false,
        );
        inventory.attach_defaults(&defaults);

        assert_eq!(
            defaults.of(Some("ordinary"), &signature).get(),
            [Some(DefaultValue::Int(7))]
        );
        assert_eq!(
            defaults.of(Some("friend"), &signature).get(),
            [Some(DefaultValue::Int(9))]
        );
        let published = classifier_record(
            &inventory,
            &ExternalIdentities::default(),
            type_name("fixture/Box"),
        )
        .expect("the friend classifier is published");
        assert_eq!(
            published.constructors[0].default_values,
            [Some(DefaultValue::Int(9))]
        );
    }

    #[test]
    fn selected_platform_function_uses_only_authoritative_defaults() {
        let (selection, signature) = selected_authoritative_default();
        let mut defaults = ParameterDefaults::default();
        defaults.record_selected(
            "stdlib",
            signature.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(7))]),
            &selection,
            false,
        );
        assert!(defaults.of(Some("stdlib"), &signature).get().is_empty());
        defaults.record_selected(
            "stdlib",
            signature.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(9))]),
            &selection,
            true,
        );
        defaults.record_selected(
            "stdlib",
            signature.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(11))]),
            &selection,
            false,
        );
        assert_eq!(
            defaults.of(Some("stdlib"), &signature).get(),
            [Some(DefaultValue::Int(9))]
        );
    }

    #[test]
    fn selected_platform_function_without_a_constant_clears_dependency_default() {
        let (selection, signature) = selected_authoritative_default();
        let mut defaults = ParameterDefaults::default();
        // Seed a stale value directly to pin the clearing half of the replacement contract.
        let identity = ("stdlib".to_owned(), signature.clone());
        defaults.declared.insert(
            identity,
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(7))]),
        );
        defaults.record_selected(
            "stdlib",
            signature.clone(),
            DeclaredDefaults::known(vec![None]),
            &selection,
            true,
        );
        assert!(defaults.of(Some("stdlib"), &signature).get().is_empty());
    }

    #[test]
    fn same_name_tree_does_not_leak_a_dependency_default_into_authoritative_overload() {
        let (selection, authoritative, dependency) = same_name_overload_selection();
        let mut defaults = ParameterDefaults::default();
        defaults.record_selected(
            "stdlib",
            authoritative.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(7))]),
            &selection,
            false,
        );
        defaults.record_selected(
            "dependency",
            dependency.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(9))]),
            &selection,
            false,
        );
        assert!(defaults.of(Some("stdlib"), &authoritative).get().is_empty());
        assert_eq!(
            defaults.of(Some("dependency"), &dependency).get(),
            [Some(DefaultValue::Int(9))]
        );
    }

    #[test]
    fn platform_archive_does_not_replace_an_unrelated_classifier_default() {
        let inventory = PackageInventory::from_packages(vec![(
            vec!["fixture".to_owned()],
            defaulted_box(),
            false,
        )])
        .expect("the fixture is signable");
        let signature = KlibIrSignature::Public(
            inventory
                .classifier(type_name("fixture/Box"))
                .expect("the class is published")
                .constructors[0]
                .signature
                .clone(),
        );
        let selection = inventory.default_selection();
        let mut defaults = ParameterDefaults::default();
        defaults.record_selected(
            "ordinary",
            signature.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(7))]),
            &selection,
            false,
        );
        defaults.record_selected(
            "ordinary",
            signature.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(9))]),
            &selection,
            true,
        );
        assert_eq!(
            defaults.of(Some("ordinary"), &signature).get(),
            [Some(DefaultValue::Int(7))]
        );
    }

    #[test]
    fn platform_archive_does_not_replace_an_accessor_with_a_function_identity() {
        let (selection, signature) = selected_authoritative_default();
        let KlibIrSignature::Public(public) = signature else {
            unreachable!("the fixture selects a public function")
        };
        let accessor = KlibIrSignature::Accessor(KlibAccessorIdSignature::new(
            public,
            "<get-selected>".to_owned(),
            1,
            0,
        ));
        let mut defaults = ParameterDefaults::default();
        defaults.record_selected(
            "stdlib",
            accessor.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(7))]),
            &selection,
            false,
        );
        defaults.record_selected(
            "stdlib",
            accessor.clone(),
            DeclaredDefaults::known(vec![Some(DefaultValue::Int(9))]),
            &selection,
            true,
        );
        assert_eq!(
            defaults.of(Some("stdlib"), &accessor).get(),
            [Some(DefaultValue::Int(7))]
        );
    }

    #[test]
    fn a_function_without_defaults_reads_no_ir_when_its_defaults_are_asked_for() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/klib_signatures/signatures.klib");
        let archive = crate::klib::KlibArchive::open(&path).expect("the fixture opens");
        let trees = Arc::new(
            crate::metadata::klib_ir::open_declaration_trees(&archive)
                .expect("the fixture indexes"),
        );
        let signature = trees
            .function_signatures()
            .find(|signature| matches!(signature, KlibIrSignature::Public(_)))
            .expect("the fixture declares a public function")
            .clone();
        let KlibIrSignature::Public(public) = &signature else {
            unreachable!("selected above");
        };
        let mut selection = DefaultSelection::default();
        selection.insert(Some("fixture"), public);
        let mut defaults = ParameterDefaults::default();
        defaults.add_function("fixture", &trees, &signature, &selection, false);
        let declared = defaults.of(Some("fixture"), &signature);
        assert_eq!(trees.has_parameter_defaults(&signature), Some(false));
        assert_eq!(trees.decoded_tree_count(), 0, "recording reads no IR");
        assert!(declared.get().is_empty());
        assert_eq!(trees.decoded_tree_count(), 0, "it has no default to read");
    }

    #[test]
    fn a_stdlib_function_with_defaults_is_read_from_its_own_tree_once() {
        let Some(path) = crate::toolchain::kotlin_stdlib_klib(
            crate::compilation_target::CompilationTarget::Native,
        ) else {
            assert!(
                std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
                "KRUSTY_REQUIRE_KLIB is set but no Kotlin/Native stdlib KLIB is provisioned"
            );
            return;
        };
        let archive = crate::klib::KlibArchive::open(&path).expect("the stdlib opens");
        let trees = Arc::new(
            crate::metadata::klib_ir::open_declaration_trees(&archive).expect("the stdlib indexes"),
        );
        let signature = trees
            .function_signatures()
            .find(|signature| {
                matches!(signature, KlibIrSignature::Public(_))
                    && trees.has_parameter_defaults(signature) == Some(true)
            })
            .expect("the stdlib declares a function with a default")
            .clone();
        let KlibIrSignature::Public(public) = &signature else {
            unreachable!("selected above");
        };
        let mut selection = DefaultSelection::default();
        selection.insert(Some("stdlib"), public);
        let mut defaults = ParameterDefaults::default();
        defaults.add_function("stdlib", &trees, &signature, &selection, false);
        let declared = defaults.of(Some("stdlib"), &signature);
        assert_eq!(trees.decoded_tree_count(), 0, "recording reads no IR");
        let _ = declared.get();
        assert_eq!(trees.decoded_tree_count(), 1, "asking decodes one tree");
        let _ = declared.get();
        assert_eq!(trees.decoded_tree_count(), 1, "the answer is kept");
    }
}
