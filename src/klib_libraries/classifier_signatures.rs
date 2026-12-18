//! Exact public `IdSignature`s of the classes a KLIB provider publishes, and of their members.

use std::sync::Arc;

use super::compiled_entries::CompiledEntries;
use crate::fx_hash::{HashMap, HashSet};

use super::declaration_signatures::{
    load_function, load_property, type_parameter_identities, unsignable, KlibLibraryError,
    LoadedFunction, LoadedProperty,
};
use crate::fir::ResolvedParameterIdentity;
use crate::libraries::{
    classifier_shape, constructor_parameter_identities, declared_nested_type_alias, AliasExpansion,
    ClassTypeParameters, CompiledConstructorEntry, KlibBodyClassContract, LibraryType, TypeKind,
};
use crate::metadata::id_signature::{
    constructor_signature, enum_class_member_signatures, metadata_class_signature,
    EnumClassMemberSignatures, KlibPublicIdSignature, MetadataClass, MetadataContainer,
};
use crate::metadata::semantic::{KotlinClass, KotlinConstructor, KotlinModality};
use crate::types::{type_name, TypeName, Visibility};

/// A constructor joined with the identity its library serialized it under and its validated
/// parameter identities.
#[derive(Clone)]
pub(super) struct LoadedConstructor {
    pub(super) declaration: KotlinConstructor,
    pub(super) signature: KlibPublicIdSignature,
    pub(super) parameters: Box<[ResolvedParameterIdentity]>,
    /// As for a function, the constant default of each value parameter read from the IR.
    pub(super) defaults: super::parameter_defaults::DeclaredDefaults,
}

/// A class joined with its identity, its validated shape, and its loaded members.
#[derive(Clone)]
pub(super) struct LoadedClassifier {
    /// Authenticated serialization container facts, retained for inherited reference loading.
    pub(super) signature: KlibPublicIdSignature,
    pub(super) expect: bool,
    pub(super) native_interop_library: bool,
    /// This declaration belongs to the explicitly selected platform stdlib input.
    pub(super) compiler_builtin_owner: bool,
    /// The class's shape without its callables.
    pub(super) shape: LibraryType,
    /// Exact declaring KLIB module identity, when this classifier came from an archive.
    pub(super) module: Option<String>,
    pub(super) modality: KotlinModality,
    pub(super) is_value: bool,
    pub(super) is_external: bool,
    /// A value class's components: the value parameters its primary constructor declares, read
    /// before a private constructor leaves the published candidates. Empty for any other class.
    pub(super) value_class_components: Box<[String]>,
    pub(super) primary_constructor: Option<KlibPublicIdSignature>,
    compiled_constructors: Arc<[CompiledConstructorEntry]>,
    pub(super) type_parameters: ClassTypeParameters,
    /// Whether this classifier's KLIB is a friend of the current compilation.
    pub(super) internal_friend: bool,
    pub(super) constructors: Vec<LoadedConstructor>,
    /// The constructors private to the class, which its library's own bodies reach by their
    /// serialized identity (a delegation to a private primary constructor). They name nothing in
    /// source: only an exact dependency-identity join finds one.
    pub(super) private_constructors: Vec<LoadedConstructor>,
    /// Whether the class is private, or nested in a private class: no source names it, so it is
    /// published only for the exact dependency-identity join.
    pub(super) hidden: bool,
    /// Instance members and member extensions.
    pub(super) functions: Vec<LoadedFunction>,
    /// The `external` functions private to the class, which its library's own bodies call by their
    /// serialized identity (a private member the runtime implements). They name nothing in source:
    /// only an exact dependency-identity join finds one.
    pub(super) private_externals: Vec<LoadedFunction>,
    pub(super) properties: Vec<LoadedProperty>,
    /// The properties private to a class whose storage a target realizes itself
    /// ([`retains_private_properties`]). Like a private constructor they name nothing in source:
    /// only an exact dependency-identity join finds one, which is how its library's own bodies
    /// reach the storage.
    pub(super) private_properties: Vec<LoadedProperty>,
    /// Type aliases declared in this classifier's namespace.
    pub(super) type_aliases: Vec<AliasExpansion>,
    /// `companion { … }` block members, which metadata marks static.
    pub(super) associated_functions: Vec<LoadedFunction>,
    pub(super) associated_properties: Vec<LoadedProperty>,
    /// The members every enum class declares implicitly; `None` for any other class.
    pub(super) enum_members: Option<EnumClassMemberSignatures>,
}

impl LoadedClassifier {
    pub(super) fn body_contract(
        &self,
        classifier: TypeName,
        module: String,
    ) -> KlibBodyClassContract {
        KlibBodyClassContract {
            module,
            signature: self.signature.clone(),
            classifier,
            parameters: self.type_parameters.klib_body_parameters(),
            kind: self.shape.kind,
            modality: self.modality,
            is_value: self.is_value,
            is_inner: self.shape.outer_instance.is_some(),
            is_expect: self.expect,
            is_external: self.is_external,
            primary_constructor: self.primary_constructor.clone(),
            primary_constructor_visibility: self.primary_constructor.as_ref().and_then(|primary| {
                self.declared_constructors()
                    .find(|constructor| constructor.signature == *primary)
                    .map(|constructor| constructor.declaration.visibility)
            }),
            compiled_constructors: self.compiled_constructors.clone(),
            hidden: self.hidden,
            struct_type: None,
            struct_layout: None,
        }
    }

    /// Every constructor the class declares: the published ones, then the private ones. A
    /// position in this order names one constructor for an exact dependency-identity join.
    pub(super) fn declared_constructors(&self) -> impl Iterator<Item = &LoadedConstructor> {
        self.constructors.iter().chain(&self.private_constructors)
    }
}

/// Whether the class `local` of `package` keeps its private properties for exact dependency
/// joins. A target that lays out `kotlin.Throwable` itself realizes the storage its library's
/// bodies read through private accessors (`stackTrace`, `stackTraceStrings`), so the standard
/// library's own declaration of that class publishes them.
fn retains_private_properties(
    package: &[String],
    local: &str,
    compiler_builtin_owner: bool,
) -> bool {
    compiler_builtin_owner && package == ["kotlin"] && local == "Throwable"
}

/// The library a package fragment's classes are loaded for.
#[derive(Clone, Copy)]
pub(super) struct ClassOrigin<'a> {
    /// The declaring KLIB module, when the fragment came from an archive.
    pub(super) module: Option<&'a str>,
    /// The KLIB is a C-interop library.
    pub(super) native_interop_library: bool,
    /// The library's serialized functions, which pair a member with its compiled entry.
    pub(super) compiled: &'a CompiledEntries,
}

/// Load every class of one package fragment whose package has exactly these segments.
///
/// A private class is visible only inside its own file, and so is everything nested in it. A
/// private member or constructor is visible only inside its class, although its library's IR
/// still signs it publicly. None of them is published to a dependent. A class or
/// member whose exact signature `declared` already holds is a duplicate of one already published
/// and is skipped.
pub(super) fn load_package_classes(
    package: &[String],
    mut classes: HashMap<String, KotlinClass>,
    declared: &mut HashSet<(Option<String>, KlibPublicIdSignature)>,
    internal_friend: bool,
    compiler_builtin_owner: bool,
    origin: ClassOrigin<'_>,
) -> Result<Vec<(TypeName, LoadedClassifier)>, KlibLibraryError> {
    let ClassOrigin {
        module,
        native_interop_library,
        compiled,
    } = origin;
    let prefix = if package.is_empty() {
        String::new()
    } else {
        format!("{}/", package.join("/"))
    };
    let mut names = classes.keys().cloned().collect::<Vec<_>>();
    // An enclosing class sorts before every class nested in it.
    names.sort();
    let mut scopes: HashMap<String, ClassTypeParameters> = HashMap::default();
    let mut published = Vec::new();
    for name in names {
        let local = name
            .strip_prefix(&prefix)
            .ok_or_else(|| unsignable(package, &name, "class lies outside its package"))?
            .to_owned();
        let segments = local.split('.').collect::<Vec<_>>();
        let enclosing = segments[..segments.len() - 1]
            .iter()
            .enumerate()
            .map(|(depth, _)| format!("{prefix}{}", segments[..=depth].join(".")))
            .collect::<Vec<_>>();
        let chain_keys = enclosing
            .iter()
            .chain(std::iter::once(&name))
            .collect::<Vec<_>>();
        // The classes around each declaration, outermost first, as its signatures name them.
        let mut containers = Vec::with_capacity(chain_keys.len());
        // A class private to its class, or nested in one, no source names: only its library's own
        // bodies reach its members, by their exact identity.
        let mut hidden = false;
        for (key, simple) in chain_keys.iter().zip(&segments) {
            let class = classes.get(key.as_str()).ok_or_else(|| {
                unsignable(
                    package,
                    &local,
                    format!("enclosing class {key} is absent from its fragment"),
                )
            })?;
            hidden |= class.visibility == Visibility::Private;
            containers.push((*simple, class.type_params.clone(), class.is_expect));
        }
        let chain = containers
            .iter()
            .map(|(name, type_params, expect)| MetadataClass {
                name,
                type_params,
                expect: *expect,
            })
            .collect::<Vec<_>>();
        let class = &classes[&name];
        let captured = match enclosing.last() {
            Some(owner) if class.is_inner => Some(scopes.get(owner).ok_or_else(|| {
                unsignable(package, &local, "inner class has no enclosing class scope")
            })?),
            _ => None,
        };

        let (own, outer) = chain.split_last().expect("a class has a name");
        let around = MetadataContainer {
            package,
            classes: outer,
            native_interop_library,
        };
        let signature = metadata_class_signature(around, *own);
        let identities = type_parameter_identities(
            &signature,
            &class.type_params,
            captured.map(ClassTypeParameters::identities),
        );
        let type_parameters = ClassTypeParameters::of(class, identities, captured);
        scopes.insert(name.clone(), type_parameters.clone());
        if !declared.insert((module.map(str::to_owned), signature)) {
            continue;
        }
        let inside = MetadataContainer {
            classes: &chain,
            ..around
        };
        let identity = type_name(&name);
        let outer_instance = enclosing
            .last()
            .filter(|_| class.is_inner)
            .map(|owner| type_name(owner));
        let mut shape = classifier_shape(identity, &name, class, &type_parameters, outer_instance)
            .map_err(|error| unsignable(package, &local, error))?;
        shape.mapped_collection =
            super::collection_roles::normalize(identity, compiler_builtin_owner, &shape)
                .map_err(|error| unsignable(package, &local, error))?;
        shape.runtime_exception = super::runtime_exception_layouts::normalize(
            identity,
            compiler_builtin_owner,
            &shape,
            class.properties.iter().any(|property| !property.is_static),
        );
        let enum_members = (class.kind == TypeKind::Enum)
            .then(|| enum_class_member_signatures(inside, class.has_enum_entries))
            .transpose()
            .map_err(|error| unsignable(package, &local, error))?;
        let compiled_constructors = compiled
            .pair_constructors(inside, &class.constructors)
            .map_err(|error| unsignable(package, &format!("{local}.<init>"), error.detail))?;
        let constructor_signatures = class
            .constructors
            .iter()
            .zip(&compiled_constructors)
            .map(|(constructor, compiled)| match compiled {
                Some(compiled) => Ok(compiled.signature.clone()),
                None => constructor_signature(inside, constructor)
                    .map_err(|error| unsignable(package, &format!("{local}.<init>"), error)),
            })
            .collect::<Result<Vec<_>, _>>()?;

        let mut primaries = class
            .constructors
            .iter()
            .zip(&constructor_signatures)
            .filter(|(constructor, _)| constructor.is_primary)
            .map(|(_, signature)| signature.clone());
        let primary_constructor = primaries.next();
        let value_class_components =
            if crate::metadata::semantic::class_is_value(class.metadata_flags) {
                class
                    .constructors
                    .iter()
                    .find(|constructor| constructor.is_primary)
                    .map(|primary| primary.param_names.clone().into_boxed_slice())
                    .unwrap_or_default()
            } else {
                Box::default()
            };
        if primaries.next().is_some() {
            return Err(unsignable(
                package,
                &local,
                "duplicate primary constructor declarations",
            ));
        }

        // The class itself stays in place: a class nested in it still reads it as its container.
        let class = classes.get_mut(&name).expect("the class was just read");
        let mut constructors = Vec::new();
        let mut private_constructors = Vec::new();
        for (declaration, signature) in std::mem::take(&mut class.constructors)
            .into_iter()
            .zip(constructor_signatures)
        {
            if !declared.insert((module.map(str::to_owned), signature.clone())) {
                continue;
            }
            let parameters = constructor_parameter_identities(&declaration)
                .map_err(|error| unsignable(package, &format!("{local}.<init>"), error))?;
            let private = declaration.visibility == Visibility::Private;
            let loaded = LoadedConstructor {
                declaration,
                signature,
                parameters,
                defaults: Default::default(),
            };
            if private {
                private_constructors.push(loaded);
            } else {
                constructors.push(loaded);
            }
        }
        let mut functions = Vec::new();
        let mut associated_functions = Vec::new();
        let mut private_externals = Vec::new();
        // A private member is no candidate of its class: only its library's own bodies call
        // one. An external one has no body to lower, so it is retained for the exact
        // dependency-identity join that finds its realization.
        let retained_functions: Vec<_> = std::mem::take(&mut class.functions)
            .into_iter()
            .filter(|declaration| {
                declaration.visibility != Visibility::Private || declaration.is_external
            })
            .collect();
        let entries =
            super::declaration_signatures::pair_functions(inside, &retained_functions, compiled)?;
        for (declaration, entry) in retained_functions.into_iter().zip(entries) {
            let private = declaration.visibility == Visibility::Private;
            let path = format!("{local}.{}", declaration.name);
            let mut loaded = load_function(
                inside,
                &path,
                declaration,
                Some(type_parameters.identities()),
                internal_friend,
                entry,
            )?;
            loaded.compiler_builtin_owner = compiler_builtin_owner;
            loaded.module = module.map(str::to_owned);
            if !declared.insert((module.map(str::to_owned), loaded.signature.clone())) {
                continue;
            }
            if private {
                private_externals.push(loaded);
                continue;
            }
            if loaded.declaration.is_static {
                associated_functions.push(loaded);
            } else {
                functions.push(loaded);
            }
        }
        let mut properties = Vec::new();
        let mut associated_properties = Vec::new();
        let mut private_properties = Vec::new();
        let retain_private = retains_private_properties(package, &local, compiler_builtin_owner);
        for declaration in std::mem::take(&mut class.properties) {
            let private = declaration.visibility == Visibility::Private;
            if private && !(retain_private && !declaration.is_static) {
                continue;
            }
            let path = format!("{local}.{}", declaration.name);
            let mut loaded = load_property(
                inside,
                &path,
                declaration,
                Some(type_parameters.identities()),
                internal_friend,
                compiled,
            )?;
            loaded.compiler_builtin_owner = compiler_builtin_owner;
            loaded.module = module.map(str::to_owned);
            if !declared.insert((module.map(str::to_owned), loaded.signature.clone())) {
                continue;
            }
            if private {
                private_properties.push(loaded);
            } else if loaded.declaration.is_static {
                associated_properties.push(loaded);
            } else {
                properties.push(loaded);
            }
        }
        let type_aliases = std::mem::take(&mut class.type_aliases)
            .into_iter()
            .filter(|alias| alias.visibility != Visibility::Private)
            .map(|alias| {
                declared_nested_type_alias(identity, &alias, type_parameters.enclosing())
                    .map_err(|error| unsignable(package, &format!("{local}.{}", alias.name), error))
            })
            .collect::<Result<Vec<_>, _>>()?;
        published.push((
            identity,
            LoadedClassifier {
                signature: metadata_class_signature(around, *own),
                expect: class.is_expect,
                native_interop_library,
                compiler_builtin_owner,
                shape,
                hidden,
                module: module.map(str::to_owned),
                modality: class.modality,
                is_value: crate::metadata::semantic::class_is_value(class.metadata_flags),
                is_external: crate::metadata::semantic::class_is_external(class.metadata_flags),
                value_class_components,
                primary_constructor,
                compiled_constructors: compiled_constructors.into_iter().flatten().collect(),
                type_parameters,
                internal_friend,
                constructors,
                private_constructors,
                functions,
                private_externals,
                properties,
                private_properties,
                type_aliases,
                associated_functions,
                associated_properties,
                enum_members,
            },
        ));
    }
    Ok(published)
}
