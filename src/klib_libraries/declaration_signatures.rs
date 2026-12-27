//! Exact public `IdSignature`s of the declarations a KLIB provider publishes.

use std::borrow::Borrow;

use super::compiled_entries::{CompiledEntries, CompiledEntry, CompiledPropertyAccessors};
use crate::fx_hash::HashMap;
use crate::libraries::{
    associated_function_parameter_identities, associated_property_parameter_identities,
    function_parameter_identities, property_parameter_identities, FunctionParameterIdentities,
    KlibCompiledFunctionParameters, PropertyParameterIdentities, TypeParameterIdentities,
};
use crate::metadata::id_signature::{
    package_function_signature, package_property_accessor_signature, package_property_signature,
    KlibAccessorIdSignature, KlibPublicIdSignature, MetadataAccessor, MetadataContainer,
};
use crate::metadata::semantic::{KotlinFunction, KotlinProperty};
use std::sync::{Arc, Mutex, OnceLock};

static TYPE_PARAMETER_IDENTITIES: OnceLock<
    Mutex<HashMap<(KlibPublicIdSignature, usize), &'static str>>,
> = OnceLock::new();

pub(super) fn type_parameter_identities(
    signature: &KlibPublicIdSignature,
    formals: &[crate::metadata::semantic::KotlinTypeParameter],
    enclosing: Option<&TypeParameterIdentities>,
) -> TypeParameterIdentities {
    TypeParameterIdentities::from_provider_with_enclosing(
        formals,
        enclosing,
        |ordinal, parameter| type_parameter_identity(signature, ordinal, &parameter.name),
    )
}

/// The identity of the `ordinal`th type parameter, spelled `name`, of the declaration its library
/// serializes at `signature`: one identity for the declaration, however often it is read.
pub(super) fn type_parameter_identity(
    signature: &KlibPublicIdSignature,
    ordinal: usize,
    name: &str,
) -> &'static str {
    let mut identities = TYPE_PARAMETER_IDENTITIES
        .get_or_init(|| Mutex::new(HashMap::default()))
        .lock()
        .unwrap();
    let identity: &'static str = identities
        .entry((signature.clone(), ordinal))
        .or_insert_with(|| crate::types::metadata_type_parameter(name));
    identity
}

/// A function joined with the identity its library serialized it under and its validated
/// parameter identities.
#[derive(Clone)]
pub(super) struct LoadedFunction {
    pub(super) declaration: KotlinFunction,
    pub(super) signature: KlibPublicIdSignature,
    pub(super) parameters: FunctionParameterIdentities,
    pub(super) type_parameters: TypeParameterIdentities,
    /// Compilation input assembly identifies the containing KLIB as the selected platform stdlib,
    /// whose compiler-owned declarations may receive package-level intrinsic roles. Ordinary
    /// dependencies remain false even when their manifests and packages mimic that stdlib.
    pub(super) compiler_builtin_owner: bool,
    /// Target-stdlib intrinsic semantics authenticated while the archive authority and complete
    /// metadata declaration are still joined.
    pub(super) target_intrinsic: Option<super::target_intrinsics::KlibIntrinsicShape>,
    /// Exact C target authenticated from an interop archive and this declaration's qualified
    /// annotation application.
    pub(super) direct_c_function: Option<crate::libraries::DirectCFunction>,
    /// This declaration's KLIB is a friend of the current compilation. Friendship is attached to
    /// the declaration while its archive identity is still known; package ownership cannot encode
    /// it because unrelated KLIBs may contribute declarations to the same package.
    pub(super) internal_friend: bool,
    /// Exact declaring KLIB module identity, when this declaration came from an archive.
    pub(super) module: Option<String>,
    /// The file-local identity the library's bodies call this top-level function private to its
    /// file by, once its IR is read.
    pub(super) file_local: Option<(u32, u32)>,
    /// The constant default of each value parameter, read from the library's IR; empty when the
    /// IR was not read or no default is a constant.
    pub(super) defaults: super::parameter_defaults::DeclaredDefaults,
    /// The parameters the function's compiled entry takes after its source parameters, which a
    /// compiler plugin appended before the library serialized it. `signature` is the identity of
    /// that compiled entry; empty for a function the plugin left as the source wrote it.
    pub(super) synthetic_parameters: Box<[crate::types::Ty]>,
    /// The applier scheme the plugin recorded on the compiled function.
    pub(super) target_scheme: Option<Box<str>>,
    pub(super) compiled_parameters: Option<Arc<KlibCompiledFunctionParameters>>,
}

/// A property joined with the identities its library serialized it and its accessors under, and
/// its validated parameter identities.
#[derive(Clone)]
pub(super) struct LoadedProperty {
    /// Archive authority retained before an accessor's exact external identity is published.
    pub(super) compiler_builtin_owner: bool,
    pub(super) declaration: KotlinProperty,
    pub(super) signature: KlibPublicIdSignature,
    pub(super) getter: KlibAccessorIdSignature,
    /// Present exactly for a `var`.
    pub(super) setter: Option<KlibAccessorIdSignature>,
    pub(super) parameters: PropertyParameterIdentities,
    pub(super) type_parameters: TypeParameterIdentities,
    /// Whether the KLIB that declares this property is a friend of this compilation.
    pub(super) internal_friend: bool,
    /// Exact declaring KLIB module identity, when this declaration came from an archive.
    pub(super) module: Option<String>,
    /// The struct member the getter reads in place, authenticated from an interop archive.
    pub(super) getter_member: Option<crate::libraries::CStructMember>,
    /// The struct member the setter writes in place.
    pub(super) setter_member: Option<crate::libraries::CStructMember>,
    /// The C function whose result the getter of a top-level interop property dereferences.
    pub(super) getter_dereference: Option<crate::libraries::DirectCFunction>,
    pub(super) compiled_getter: Option<Arc<KlibCompiledFunctionParameters>>,
    pub(super) compiled_setter: Option<Arc<KlibCompiledFunctionParameters>>,
}

/// A declaration the provider cannot publish, because its identity or its parameter identities
/// cannot be computed from its metadata. Publishing it without them would leave a selected call
/// with no IR body to join, or with parameters of no known source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KlibLibraryError {
    package: Vec<String>,
    declaration: String,
    detail: String,
}

impl KlibLibraryError {
    pub fn package(&self) -> &[String] {
        &self.package
    }

    pub fn declaration(&self) -> &str {
        &self.declaration
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl std::fmt::Display for KlibLibraryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "cannot load KLIB declaration {} in package `{}`: {}",
            self.declaration,
            self.package.join("."),
            self.detail
        )
    }
}

impl std::error::Error for KlibLibraryError {}

/// The compiled entry of each of `declarations`, which sit together in `container`: `None` for
/// one its library declares under the identity its metadata mangles to.
pub(super) fn pair_functions(
    container: MetadataContainer<'_>,
    declarations: &[impl Borrow<KotlinFunction>],
    compiled: &CompiledEntries,
) -> Result<Vec<Option<CompiledEntry>>, KlibLibraryError> {
    compiled.pair(container, declarations).map_err(|error| {
        unsignable(
            container.package,
            &declarations[error.index].borrow().name,
            error.detail,
        )
    })
}

/// [`pair_functions`] for top-level functions of the package with exactly these segments.
pub(super) fn pair_package_functions(
    package: &[String],
    native_interop_library: bool,
    declarations: &[impl Borrow<KotlinFunction>],
    compiled: &CompiledEntries,
) -> Result<Vec<Option<CompiledEntry>>, KlibLibraryError> {
    pair_functions(
        top_level(package, native_interop_library),
        declarations,
        compiled,
    )
}

/// Load one top-level function of the package with exactly these segments and validate its
/// parameter identities.
pub(super) fn load_package_function(
    package: &[String],
    declaration: KotlinFunction,
    internal_friend: bool,
    module: Option<&str>,
    native_interop_library: bool,
    compiled: Option<CompiledEntry>,
) -> Result<LoadedFunction, KlibLibraryError> {
    let path = declaration.name.clone();
    let mut loaded = load_function(
        top_level(package, native_interop_library),
        &path,
        declaration,
        None,
        internal_friend,
        compiled,
    )?;
    loaded.module = module.map(str::to_owned);
    Ok(loaded)
}

/// Load one top-level property of the package with exactly these segments, together with its
/// accessors, and validate its parameter identities and compile-time value.
pub(super) fn load_package_property(
    package: &[String],
    declaration: KotlinProperty,
    internal_friend: bool,
    module: Option<&str>,
    native_interop_library: bool,
    compiled: &CompiledEntries,
) -> Result<LoadedProperty, KlibLibraryError> {
    let path = declaration.name.clone();
    let mut loaded = load_property(
        top_level(package, native_interop_library),
        &path,
        declaration,
        None,
        internal_friend,
        compiled,
    )?;
    loaded.module = module.map(str::to_owned);
    loaded.getter_dereference = match super::direct_c_calls::authenticate_dereference(
        package,
        native_interop_library,
        &loaded.declaration,
    )? {
        Some(function) => Some(function),
        None => match super::direct_c_calls::authenticate_global(
            package,
            native_interop_library,
            &loaded.declaration,
        )? {
            Some(function) => Some(function),
            None => super::direct_c_calls::authenticate_address(
                package,
                native_interop_library,
                &loaded.declaration,
            )?,
        },
    };
    Ok(loaded)
}

fn top_level(package: &[String], native_interop_library: bool) -> MetadataContainer<'_> {
    MetadataContainer {
        package,
        classes: &[],
        native_interop_library,
    }
}

/// Load one function in `container`, reported as `path` when it cannot be loaded.
///
/// Metadata marks static exactly the declarations named through a classifier with no value
/// operand: a `companion { … }` block member and a companion extension. A companion extension's
/// written receiver names its classifier and is no parameter of its body.
pub(super) fn load_function(
    container: MetadataContainer<'_>,
    path: &str,
    declaration: KotlinFunction,
    enclosing: Option<&TypeParameterIdentities>,
    internal_friend: bool,
    compiled: Option<CompiledEntry>,
) -> Result<LoadedFunction, KlibLibraryError> {
    let package = container.package;
    let signature = package_function_signature(container, &declaration)
        .map_err(|error| unsignable(package, path, error))?;
    // The identity a call links to is the compiled entry's, which a plugin's appended parameters
    // change; the metadata's own signature stays what the source wrote.
    let (signature, synthetic_parameters, target_scheme, compiled_parameters) = match compiled {
        Some(CompiledEntry {
            signature,
            synthetic_parameters,
            target_scheme,
            compiled_parameters,
        }) => (
            signature,
            synthetic_parameters,
            target_scheme,
            Some(compiled_parameters),
        ),
        None => (signature, Box::default(), None, None),
    };
    let parameters = if declaration.is_static {
        associated_function_parameter_identities(&declaration)
    } else {
        function_parameter_identities(&declaration)
    }
    .map_err(|error| unsignable(package, path, error))?;
    let type_parameters = type_parameter_identities(&signature, &declaration.formals, enclosing);
    Ok(LoadedFunction {
        declaration,
        signature,
        parameters,
        type_parameters,
        compiler_builtin_owner: false,
        target_intrinsic: None,
        direct_c_function: None,
        internal_friend,
        module: None,
        file_local: None,
        defaults: Default::default(),
        synthetic_parameters,
        target_scheme,
        compiled_parameters,
    })
}

/// Load one property in `container` together with its accessors, reported as `path` when it
/// cannot be loaded. As for functions, a static property's written receiver is no parameter.
pub(super) fn load_property(
    container: MetadataContainer<'_>,
    path: &str,
    declaration: KotlinProperty,
    enclosing: Option<&TypeParameterIdentities>,
    internal_friend: bool,
    compiled: &CompiledEntries,
) -> Result<LoadedProperty, KlibLibraryError> {
    let package = container.package;
    let fail = |error: &dyn std::fmt::Display| unsignable(package, path, error);
    let signature =
        package_property_signature(container, &declaration).map_err(|error| fail(&error))?;
    let getter =
        package_property_accessor_signature(container, &declaration, MetadataAccessor::Getter)
            .map_err(|error| fail(&error))?;
    let compiled_accessors = compiled
        .pair_property(container, &declaration, &getter)
        .map_err(|reason| unsignable(package, path, reason))?;
    let (setter, compiled_getter, compiled_setter) = match compiled_accessors {
        Some(CompiledPropertyAccessors { getter, setter }) => {
            let (setter, parameters) = match setter {
                Some(setter) => (Some(setter.signature), Some(setter.parameters)),
                None => (None, None),
            };
            (setter, Some(getter), parameters)
        }
        None => {
            let setter = declaration
                .is_var
                .then(|| {
                    package_property_accessor_signature(
                        container,
                        &declaration,
                        MetadataAccessor::Setter,
                    )
                })
                .transpose()
                .map_err(|error| fail(&error))?;
            (setter, None, None)
        }
    };
    let parameters = if declaration.is_static {
        associated_property_parameter_identities(&declaration)
    } else {
        property_parameter_identities(&declaration)
    }
    .map_err(|error| fail(&error))?;
    let type_parameters = type_parameter_identities(&signature, &declaration.formals, enclosing);
    // A constant read is folded at its use site, so a `const val` without its value would leave
    // the read with nothing to fold.
    if declaration.is_const && declaration.constant.is_none() {
        return Err(fail(&format!(
            "const property {} has no compile-time value",
            declaration.name
        )));
    }
    let getter_member = super::struct_members::authenticate(
        container.native_interop_library,
        &declaration.getter_modifiers,
    );
    let setter_member = declaration
        .is_var
        .then(|| {
            super::struct_members::authenticate(
                container.native_interop_library,
                &declaration.setter_modifiers,
            )
        })
        .flatten();
    Ok(LoadedProperty {
        compiler_builtin_owner: false,
        getter_member,
        setter_member,
        getter_dereference: None,
        compiled_getter,
        compiled_setter,
        declaration,
        signature,
        getter,
        setter,
        parameters,
        type_parameters,
        internal_friend,
        module: None,
    })
}

pub(super) fn unsignable(
    package: &[String],
    declaration: &str,
    error: impl std::fmt::Display,
) -> KlibLibraryError {
    KlibLibraryError {
        package: package.to_vec(),
        declaration: declaration.to_string(),
        detail: error.to_string(),
    }
}
