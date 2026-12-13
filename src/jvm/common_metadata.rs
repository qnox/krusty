//! Common semantic declarations distributed beside the JVM stdlib classfiles.
//!
//! Kotlin ships the common declarations in the distribution KLIB next to `kotlin-stdlib.jar`. Exact
//! public callable identities from it authorize language roles (floating-point range membership,
//! `enumEntries`) that are then joined to the paired platform realization. The JVM stdlib's class
//! files and `.kotlin_module` carry no such identity, which is why this KLIB is still read. Opening it
//! checks only the container: the manifest, the module header, and that the header and linkdata name
//! the same packages. The identities and their packages' fragments are decoded on the first lookup a
//! role could apply to, so a compilation that never meets one does not decode the library. Optional
//! annotation classes do not come from here: kotlinc reads them from each classpath root's
//! `.kotlin_module` (see `optional_annotations`).
//!
//! The authoritative metadata model and decoder are target-independent. This module is the JVM
//! backend's *use* of that model and consumes it directly; no JVM builtins adapter participates in
//! the KLIB provider path.

use crate::fx_hash::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::klib::{KlibArchive, KlibError};
use crate::libraries::{
    stdlib_klib_intrinsic, CompilerIntrinsic, FunctionInfo, GenericSig, StdlibKlibIntrinsic,
};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::{decode, semantic};
use crate::symbol_source::SymbolNamespace;
use crate::types::TypeName;

#[derive(Debug)]
pub(super) enum CommonExpectationError {
    Container(KlibError),
    InvalidModuleHeader {
        path: PathBuf,
        source: decode::PackageFragmentDecodeError,
    },
    InvalidFragment {
        archive: PathBuf,
        entry: String,
        source: decode::PackageFragmentDecodeError,
    },
    InvalidIr {
        path: PathBuf,
        source: crate::metadata::klib_ir::KlibIrDecodeError,
    },
    PackageInventoryMismatch {
        path: PathBuf,
        header: Vec<String>,
        fragments: Vec<String>,
    },
}

impl std::fmt::Display for CommonExpectationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Container(error) => error.fmt(formatter),
            Self::InvalidModuleHeader { path, source } => {
                write!(
                    formatter,
                    "invalid KLIB module header {}: {source}",
                    path.display()
                )
            }
            Self::InvalidFragment {
                archive,
                entry,
                source,
            } => write!(
                formatter,
                "invalid KLIB metadata fragment {entry:?} in {}: {source}",
                archive.display()
            ),
            Self::InvalidIr { path, source } => {
                write!(formatter, "invalid KLIB declaration identities in {}: {source}", path.display())
            }
            Self::PackageInventoryMismatch {
                path,
                header,
                fragments,
            } => write!(
                formatter,
                "KLIB module header {} names packages {header:?}, but linkdata contains {fragments:?}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for CommonExpectationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Container(error) => Some(error),
            Self::InvalidModuleHeader { source, .. } | Self::InvalidFragment { source, .. } => {
                Some(source)
            }
            Self::InvalidIr { source, .. } => Some(source),
            Self::PackageInventoryMismatch { .. } => None,
        }
    }
}

impl From<KlibError> for CommonExpectationError {
    fn from(error: KlibError) -> Self {
        Self::Container(error)
    }
}

type RoleInventory = Result<Vec<CommonPackageFunctionRole>, Arc<CommonExpectationError>>;

#[derive(Default)]
pub(super) struct CommonExpectationIndex {
    /// The selected KLIB, opened and container-checked; `None` when no KLIB was selected.
    archive: Option<KlibArchive>,
    /// Role-bearing identities, read from `archive` on the first lookup a role could apply to.
    package_function_roles: OnceLock<RoleInventory>,
}

#[derive(Clone)]
struct CommonPackageFunctionRole {
    identity: StdlibKlibIntrinsic,
    package: TypeName,
    name: &'static str,
    generic_sig: GenericSig,
}

impl CommonExpectationIndex {
    pub fn load(path: Option<PathBuf>) -> Result<Arc<Self>, Arc<CommonExpectationError>> {
        type LoadResult = Result<Arc<CommonExpectationIndex>, Arc<CommonExpectationError>>;
        type SharedIndex = Arc<OnceLock<LoadResult>>;
        static CACHE: OnceLock<Mutex<HashMap<PathBuf, SharedIndex>>> = OnceLock::new();
        let Some(path) = path else {
            return Ok(Arc::new(Self::default()));
        };
        let cache = CACHE.get_or_init(|| {
            crate::jvm::classpath::track_process_cache(&CACHE);
            Mutex::new(HashMap::default())
        });
        let shared = cache
            .lock()
            .map_err(|_| {
                Arc::new(CommonExpectationError::Container(
                    KlibError::PoisonedCache { path: path.clone() },
                ))
            })?
            .entry(path.clone())
            .or_insert_with(|| Arc::new(OnceLock::new()))
            .clone();
        shared
            .get_or_init(|| Self::read(&path).map(Arc::new).map_err(Arc::new))
            .clone()
    }

    /// Role of the exact common declaration actualized by one normalized JVM callable.
    ///
    /// The caller must first prove that the physical callable came from the JVM stdlib paired with
    /// this KLIB. Signature facts only join that realization to an already-role-bearing identity;
    /// they never create the role themselves. Missing or ambiguous identity records fail closed.
    /// A lookup no role identity could match never reads the KLIB; the first one that could reads
    /// the role inventory, and a failure to read it is returned to every such lookup.
    pub(super) fn package_function_role(
        &self,
        common_metadata_source: bool,
        package: TypeName,
        name: &str,
        candidate: &FunctionInfo,
    ) -> Result<Option<CompilerIntrinsic>, Arc<CommonExpectationError>> {
        if !common_metadata_source {
            return Ok(None);
        }
        let Some(signature) = candidate.generic_sig.as_ref() else {
            return Ok(None);
        };
        // The inventory only holds identities the role table names, each with the table's own
        // package, name, and shape, so a candidate no table entry accepts matches none of them.
        if !StdlibKlibIntrinsic::ALL.iter().any(|identity| {
            identity.package() == package
                && identity.name() == name
                && identity.accepts_source(candidate)
        }) {
            return Ok(None);
        }
        let roles = self.package_function_roles()?;
        let mut matches = roles.iter().filter(|declaration| {
            declaration.package == package
                && declaration.name == name
                && declaration.generic_sig == *signature
                && declaration.identity.accepts_source(candidate)
        });
        let Some(declaration) = matches.next() else {
            return Ok(None);
        };
        Ok(matches
            .next()
            .is_none()
            .then(|| declaration.identity.compiler_intrinsic()))
    }

    pub(super) fn attach(
        &self,
        common_metadata_source: bool,
        namespace: SymbolNamespace,
        name: &str,
        candidate: &mut FunctionInfo,
    ) -> Result<(), Arc<CommonExpectationError>> {
        let SymbolNamespace::Package(package) = namespace else {
            return Ok(());
        };
        if let Some(role) =
            self.package_function_role(common_metadata_source, package, name, candidate)?
        {
            candidate.callable.compiler_intrinsic = Some(role);
        }
        Ok(())
    }

    fn package_function_roles(
        &self,
    ) -> Result<&[CommonPackageFunctionRole], Arc<CommonExpectationError>> {
        self.package_function_roles
            .get_or_init(|| match &self.archive {
                Some(archive) => read_package_function_roles(archive).map_err(Arc::new),
                None => Ok(Vec::new()),
            })
            .as_deref()
            .map_err(Arc::clone)
    }

    #[cfg(test)]
    fn with_roles(roles: Vec<CommonPackageFunctionRole>) -> Self {
        Self {
            archive: None,
            package_function_roles: OnceLock::from(Ok(roles)),
        }
    }

    /// Open the selected KLIB and check its container. Declarations are read on demand.
    fn read(path: &Path) -> Result<Self, CommonExpectationError> {
        let archive = KlibArchive::open(path)?;
        archive.manifest()?;
        let module_header = archive.module_header()?;
        let module_header = decode::parse_module_header(&module_header).map_err(|source| {
            CommonExpectationError::InvalidModuleHeader {
                path: path.join("default/linkdata/module"),
                source,
            }
        })?;
        let fragments = archive.package_fragments();
        let fragment_packages = fragments
            .iter()
            .map(|fragment| fragment.package_fqname.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let mut header_packages = module_header.package_fragment_names;
        header_packages.sort();
        if header_packages != fragment_packages {
            return Err(CommonExpectationError::PackageInventoryMismatch {
                path: path.join("default/linkdata/module"),
                header: header_packages,
                fragments: fragment_packages,
            });
        }
        Ok(Self {
            archive: Some(archive),
            package_function_roles: OnceLock::new(),
        })
    }
}

/// The role-bearing public identities of `archive`. Every fragment of a package that declares one
/// crosses the checked boundary before the identity is trusted, even though only the IR identity
/// carries the role.
fn read_package_function_roles(
    archive: &KlibArchive,
) -> Result<Vec<CommonPackageFunctionRole>, CommonExpectationError> {
    let path = archive.path();
    let roles = match crate::metadata::klib_ir::read_public_declaration_signatures(archive) {
        Ok(signatures) => signatures
            .into_iter()
            .filter_map(common_package_function_role)
            .collect::<Vec<_>>(),
        Err(crate::metadata::klib_ir::KlibIrDecodeError::Missing { .. }) => Vec::new(),
        Err(source) => {
            return Err(CommonExpectationError::InvalidIr {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    for fragment in archive.package_fragments() {
        let package_path = fragment.package_fqname.replace('.', "/");
        if !roles.iter().any(|role| role.package.matches(&package_path)) {
            continue;
        }
        let bytes = archive.read(&fragment.entry)?;
        semantic::parse_package_fragment_checked(&bytes).map_err(|source| {
            CommonExpectationError::InvalidFragment {
                archive: path.to_path_buf(),
                entry: fragment.entry,
                source,
            }
        })?;
    }
    Ok(roles)
}

/// Language role carried by exact public identities from the trusted common stdlib KLIB. These
/// member ids are Kotlin's stable public identities for the floating-point `rangeTo` and
/// `rangeUntil` declarations and for the zero-argument `enumEntries` declaration. A same-named or
/// same-shaped declaration has a different complete identity and therefore never enters this
/// inventory.
fn common_package_function_role(
    identity: KlibPublicIdSignature,
) -> Option<CommonPackageFunctionRole> {
    let identity = stdlib_klib_intrinsic(&identity)?;
    Some(CommonPackageFunctionRole {
        identity,
        package: identity.package(),
        name: identity.name(),
        generic_sig: identity.generic_signature(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::{classpath::Classpath, jvm_libraries::JvmLibraries};
    use super::{common_package_function_role, CommonExpectationError, CommonExpectationIndex};
    use crate::diag::{DiagSink, Severity, Span};
    use crate::features::Session;
    use crate::klib::KlibError;
    use crate::libraries::{CompilerIntrinsic, FnKind, FunctionInfo, LibraryCallable};
    use crate::metadata::id_signature::decode_public_id_signature;
    use crate::source::SourceInput;
    use crate::symbol_source::{SymbolNamespace, SymbolSource};
    use crate::types::{type_name, Ty};
    use std::path::Path;

    const VALID_MODULE_HEADER: &[u8] = b"\x0a\x15<unpackedExampleKlib>\x3a\x00";
    const VALID_ROOT_FRAGMENT: &[u8] = b"\x0a\x1d\x0a\x04main\x0a\x06kotlin\x0a\x04Unit\x0a\x07main.kt\x12\x0c\x0a\x02\x10\x01\x0a\x06\x08\x00\x10\x02\x18\x00\x1a\x1c\x1a\x07\x10\x00\x38\x00\xe0\x0a\x03\xf2\x01\x04\x0a\x02\x30\x01\xd8\x0a\xff\xff\xff\xff\xff\xff\xff\xff\xff\x01\xe0\x0a\x00\xea\x0a\x00";

    fn push_varint(mut value: u64, bytes: &mut Vec<u8>) {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            bytes.push(byte | if value == 0 { 0 } else { 0x80 });
            if value == 0 {
                return;
            }
        }
    }

    fn bytes_field(number: u64, value: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        push_varint((number << 3) | 2, &mut bytes);
        push_varint(value.len() as u64, &mut bytes);
        bytes.extend_from_slice(value);
        bytes
    }

    fn floating_range_identity(
        name: &str,
        member_id: u64,
    ) -> crate::metadata::id_signature::KlibPublicIdSignature {
        let mut package = Vec::new();
        push_varint(0, &mut package);
        push_varint(1, &mut package);
        let mut common = bytes_field(1, &package);
        common.extend(bytes_field(2, &[2]));
        push_varint((6 << 3) | 1, &mut common);
        common.extend(member_id.to_le_bytes());
        let encoded = bytes_field(1, &common);
        decode_public_id_signature(&encoded, &["kotlin", "ranges", name].map(str::to_string))
            .expect("valid public identity")
            .expect("public identity")
    }

    fn floating_range_candidate(role: &super::CommonPackageFunctionRole) -> FunctionInfo {
        let mut candidate = FunctionInfo::plain(
            FnKind::Extension,
            role.generic_sig.receiver,
            LibraryCallable::library(
                type_name("kotlin/ranges/RangesKt"),
                role.name,
                vec![Ty::Double, Ty::Double],
                role.generic_sig.ret,
                role.generic_sig.ret,
                "(DD)Lkotlin/ranges/ClosedFloatingPointRange;",
            ),
        );
        candidate.generic_sig = Some(role.generic_sig.clone());
        candidate.flags.operator = true;
        candidate
    }

    #[test]
    fn floating_range_role_requires_the_exact_common_declaration_identity() {
        const DOUBLE_RANGE_TO: u64 = 692_997_638_542_153_957;
        const DOUBLE_RANGE_UNTIL: u64 = 742_649_461_109_916_381;
        let exact =
            common_package_function_role(floating_range_identity("rangeTo", DOUBLE_RANGE_TO))
                .expect("the exact common identity owns the role");
        let open =
            common_package_function_role(floating_range_identity("rangeUntil", DOUBLE_RANGE_UNTIL))
                .expect("the exact open-end identity owns the role");
        assert_eq!(open.name, "rangeUntil");
        assert_eq!(
            open.generic_sig.ret,
            Ty::obj_args("kotlin/ranges/OpenEndRange", &[Ty::Double])
        );
        assert!(common_package_function_role(floating_range_identity(
            "rangeUntil",
            DOUBLE_RANGE_UNTIL + 1,
        ))
        .is_none());

        let candidate = floating_range_candidate(&exact);
        let missing_identity = CommonExpectationIndex::default();
        assert_eq!(
            missing_identity.package_function_role(
                true,
                crate::types::wk::kotlin_ranges_package(),
                "rangeTo",
                &candidate,
            )
            .expect("the role inventory reads"),
            None,
            "a trusted JVM declaration with the same owner and shape has no role without the exact common identity",
        );
    }

    #[test]
    fn floating_range_role_requires_the_paired_jvm_dependency() {
        const DOUBLE_RANGE_TO: u64 = 692_997_638_542_153_957;
        let exact =
            common_package_function_role(floating_range_identity("rangeTo", DOUBLE_RANGE_TO))
                .expect("the exact common identity owns the role");
        let candidate = floating_range_candidate(&exact);
        let index = CommonExpectationIndex::with_roles(vec![exact]);
        assert_eq!(
            index.package_function_role(
                false,
                crate::types::wk::kotlin_ranges_package(),
                "rangeTo",
                &candidate,
            )
            .expect("the role inventory reads"),
            None,
            "an identical owner and signature from another JVM dependency cannot actualize the common identity",
        );
        assert_eq!(
            index
                .package_function_role(
                    true,
                    crate::types::wk::kotlin_ranges_package(),
                    "rangeTo",
                    &candidate,
                )
                .expect("the role inventory reads"),
            Some(CompilerIntrinsic::FloatingRangeMembership),
        );
        assert_eq!(
            index.package_function_role(
                true,
                crate::types::wk::kotlin_ranges_package(),
                "otherRange",
                &candidate,
            )
            .expect("the role inventory reads"),
            None,
            "the paired owner and shape cannot actualize an identity under another source declaration name",
        );
    }

    #[test]
    fn paired_stdlib_provider_publishes_only_the_exact_floating_range_identities() {
        let Some(stdlib) = crate::toolchain::stdlib_jar() else {
            return;
        };
        let libraries = JvmLibraries::new(std::sync::Arc::new(Classpath::new(vec![stdlib])))
            .expect("stdlib provider");
        for (name, range) in [
            ("rangeTo", "kotlin/ranges/ClosedFloatingPointRange"),
            ("rangeUntil", "kotlin/ranges/OpenEndRange"),
        ] {
            let symbols = libraries.symbols(
                SymbolNamespace::Package(crate::types::wk::kotlin_ranges_package()),
                name,
            );
            let functions = match &symbols.callables {
                crate::libraries::Callables::Functions(functions)
                | crate::libraries::Callables::Both { functions, .. } => functions,
                _ => panic!("{name} is missing from the paired stdlib provider"),
            };

            for scalar in [Ty::Double, Ty::Float] {
                let expected_range = Ty::obj_args(range, &[scalar]);
                let matches = functions
                    .overloads
                    .iter()
                    .filter(|function| {
                        function.generic_sig.as_ref().is_some_and(|signature| {
                            signature.receiver == Some(scalar)
                                && signature.params == [scalar]
                                && signature.ret == expected_range
                        })
                    })
                    .collect::<Vec<_>>();
                assert_eq!(matches.len(), 1, "one exact {scalar:?}.{name} identity");
                assert_eq!(
                    matches[0].callable.compiler_intrinsic,
                    Some(CompilerIntrinsic::FloatingRangeMembership),
                );
            }
            assert_eq!(
                functions
                    .overloads
                    .iter()
                    .filter(|function| {
                        function.callable.compiler_intrinsic
                            == Some(CompilerIntrinsic::FloatingRangeMembership)
                    })
                    .count(),
                2,
                "generic Comparable.{name} and unrelated overloads remain ordinary declarations",
            );
        }
    }

    fn enum_entries_identity(
        member_id: u64,
    ) -> crate::metadata::id_signature::KlibPublicIdSignature {
        let mut package = Vec::new();
        push_varint(0, &mut package);
        push_varint(1, &mut package);
        let mut common = bytes_field(1, &package);
        common.extend(bytes_field(2, &[2]));
        push_varint((6 << 3) | 1, &mut common);
        common.extend(member_id.to_le_bytes());
        let encoded = bytes_field(1, &common);
        decode_public_id_signature(
            &encoded,
            &["kotlin", "enums", "enumEntries"].map(str::to_string),
        )
        .expect("valid public identity")
        .expect("public identity")
    }

    fn enum_entries_candidate(role: &super::CommonPackageFunctionRole) -> FunctionInfo {
        let mut candidate = FunctionInfo::plain(
            FnKind::TopLevel,
            None,
            crate::libraries::LibraryCallable::library(
                type_name("kotlin/enums/EnumEntriesKt"),
                role.name,
                Vec::new(),
                role.generic_sig.ret,
                role.generic_sig.ret,
                "()Lkotlin/enums/EnumEntries;",
            ),
        );
        candidate.generic_sig = Some(role.generic_sig.clone());
        candidate.flags.reified = true;
        candidate.flags.inline = crate::libraries::InlineKind::MustInline;
        candidate
    }

    #[test]
    fn enum_entries_role_requires_the_exact_common_declaration_identity() {
        const ENUM_ENTRIES: u64 = 1_918_022_784_687_648_499;
        const ENUM_ENTRIES_FROM_PROVIDER: u64 = 16_990_762_899_543_326_496;
        const ENUM_ENTRIES_FROM_ARRAY: u64 = 1_252_104_220_106_890_916;
        let exact = common_package_function_role(enum_entries_identity(ENUM_ENTRIES))
            .expect("the zero-argument common identity owns the role");
        assert_eq!(exact.name, "enumEntries");
        assert!(exact.generic_sig.params.is_empty());
        assert!(
            common_package_function_role(enum_entries_identity(ENUM_ENTRIES_FROM_PROVIDER))
                .is_none()
        );
        assert!(
            common_package_function_role(enum_entries_identity(ENUM_ENTRIES_FROM_ARRAY)).is_none()
        );
        assert!(common_package_function_role(enum_entries_identity(ENUM_ENTRIES + 1)).is_none());

        let candidate = enum_entries_candidate(&exact);
        let missing_identity = CommonExpectationIndex::default();
        assert_eq!(
            missing_identity
                .package_function_role(true, type_name("kotlin/enums"), "enumEntries", &candidate,)
                .expect("the role inventory reads"),
            None,
            "the same owner and signature have no role without the exact common identity",
        );
    }

    #[test]
    fn enum_entries_role_requires_the_paired_jvm_dependency() {
        const ENUM_ENTRIES: u64 = 1_918_022_784_687_648_499;
        let exact = common_package_function_role(enum_entries_identity(ENUM_ENTRIES))
            .expect("the zero-argument common identity owns the role");
        let candidate = enum_entries_candidate(&exact);
        let index = CommonExpectationIndex::with_roles(vec![exact]);
        assert_eq!(
            index.package_function_role(false, type_name("kotlin/enums"), "enumEntries", &candidate)
            .expect("the role inventory reads"),
            None,
            "an identical owner and signature from another JVM dependency cannot actualize the common identity",
        );
        assert_eq!(
            index
                .package_function_role(true, type_name("kotlin/enums"), "enumEntries", &candidate)
                .expect("the role inventory reads"),
            Some(CompilerIntrinsic::EnumEntries),
        );
        let mut ordinary = candidate.clone();
        ordinary.flags.reified = false;
        ordinary.flags.inline = crate::libraries::InlineKind::None;
        assert_eq!(
            index
                .package_function_role(true, type_name("kotlin/enums"), "enumEntries", &ordinary)
                .expect("the role inventory reads"),
            None,
            "a non-reified same signature is not the inline declaration",
        );
    }

    #[test]
    fn paired_stdlib_provider_publishes_only_the_zero_argument_enum_entries_identity() {
        let Some(stdlib) = crate::toolchain::stdlib_jar() else {
            return;
        };
        let libraries = JvmLibraries::new(std::sync::Arc::new(Classpath::new(vec![stdlib])))
            .expect("stdlib provider");
        let symbols = libraries.symbols(
            SymbolNamespace::Package(type_name("kotlin/enums")),
            "enumEntries",
        );
        let functions = match &symbols.callables {
            crate::libraries::Callables::Functions(functions)
            | crate::libraries::Callables::Both { functions, .. } => functions,
            _ => panic!("enumEntries is missing from the paired stdlib provider"),
        };
        let realized = functions
            .overloads
            .iter()
            .filter(|function| {
                function.callable.compiler_intrinsic == Some(CompilerIntrinsic::EnumEntries)
            })
            .collect::<Vec<_>>();
        let described = functions
            .overloads
            .iter()
            .map(|function| {
                (
                    function.generic_sig.clone(),
                    function.flags.reified,
                    function.flags.inline,
                    function.callable.compiler_intrinsic,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            realized.len(),
            1,
            "only the zero-argument declaration is the intrinsic; signatures: {described:?}"
        );
        assert!(
            crate::libraries::StdlibKlibIntrinsic::EnumEntries.accepts_source(realized[0]),
            "the paired JVM declaration keeps the exact source-shaped common signature"
        );
        assert!(
            !crate::libraries::StdlibKlibIntrinsic::EnumEntries
                .accepts_normalized_klib(realized[0]),
            "a paired JVM declaration must not be reinterpreted as provider-normalized KLIB metadata"
        );
        let signature = realized[0]
            .generic_sig
            .as_ref()
            .expect("the realized declaration has a generic signature");
        assert!(signature.params.is_empty());
        assert_eq!(signature.formals, ["T"]);
        let ordinary_one_argument = functions
            .overloads
            .iter()
            .filter(|function| {
                function.callable.compiler_intrinsic.is_none()
                    && function
                        .generic_sig
                        .as_ref()
                        .is_some_and(|signature| signature.params.len() == 1)
            })
            .count();
        assert_eq!(
            ordinary_one_argument, 2,
            "the array and provider overloads stay ordinary; signatures: {described:?}"
        );
    }

    fn write_empty_zip(path: &Path) {
        // A complete empty archive. The tests select this path as kotlin-stdlib and then diagnose
        // the sibling KLIB; the jar itself is not a class catalog.
        std::fs::write(
            path,
            [
                0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
        )
        .expect("write empty classpath archive");
    }

    fn write(root: &Path, entry: &str, contents: &[u8]) {
        let path = root.join(entry);
        std::fs::create_dir_all(path.parent().expect("fixture entry parent"))
            .expect("create fixture entry parent");
        std::fs::write(path, contents).expect("write fixture entry");
    }

    fn write_valid_root_klib(root: &Path) {
        write(root, "default/manifest", b"unique_name=fixture\n");
        write(root, "default/linkdata/module", VALID_MODULE_HEADER);
        write(
            root,
            "default/linkdata/root_package/0_.knm",
            VALID_ROOT_FRAGMENT,
        );
    }

    #[test]
    fn corrupt_common_expectation_dependency_is_a_frontend_diagnostic_contract() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "krusty-common-expectation-error-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).expect("create dependency directory");
        let stdlib = directory.join("kotlin-stdlib.jar");
        write_empty_zip(&stdlib);
        let klib = directory.join("kotlin-stdlib-wasm-js.klib");
        std::fs::write(&klib, b"not a zip").expect("write corrupt common KLIB");

        let provider = JvmLibraries::new(std::sync::Arc::new(Classpath::new(vec![stdlib])));
        let mut diagnostics = DiagSink::new();
        let analysis = crate::frontend::analyze_source_set_in(
            &[SourceInput::kotlin("fun answer() = 42")],
            crate::frontend::PlatformProvider::jvm(provider),
            &Session::default(),
            &mut diagnostics,
        );
        assert_eq!(analysis.files.len(), 1);
        assert_eq!(analysis.types.len(), 1);
        assert!(analysis.types[0].is_none());
        assert_eq!(
            diagnostics.diags.len(),
            1,
            "dependency initialization emits no unresolved-reference cascades"
        );
        let diagnostic = &diagnostics.diags[0];
        assert_eq!(diagnostic.file, 0);
        assert_eq!(diagnostic.span, Span::new(0, 0));
        assert_eq!(diagnostic.severity, Severity::Error);
        assert_eq!(
            diagnostic.msg,
            format!("cannot load Kotlin common-expectation dependency: invalid KLIB zip {}: invalid Zip archive: Could not find EOCD", klib.display())
        );
        assert!(analysis.symbols.libraries.validate_initialization().is_ok());
    }

    #[test]
    fn selected_common_klib_validates_manifest_module_and_package_inventory() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "krusty-common-expectation-validation-{}-{unique}",
            std::process::id()
        ));

        let missing_manifest = directory.join("missing-manifest");
        write(
            &missing_manifest,
            "default/linkdata/module",
            VALID_MODULE_HEADER,
        );
        match CommonExpectationIndex::read(&missing_manifest) {
            Err(CommonExpectationError::Container(KlibError::MissingEntry { archive, entry })) => {
                assert_eq!(archive, missing_manifest);
                assert_eq!(entry, "default/manifest");
            }
            Err(error) => panic!("unexpected missing-manifest error: {error}"),
            Ok(_) => panic!("KLIB without manifest initialized"),
        }

        let invalid_manifest = directory.join("invalid-manifest");
        write(&invalid_manifest, "default/manifest", b"unique_name=\xff\n");
        write(
            &invalid_manifest,
            "default/linkdata/module",
            VALID_MODULE_HEADER,
        );
        match CommonExpectationIndex::read(&invalid_manifest) {
            Err(CommonExpectationError::Container(KlibError::InvalidManifest { path, source })) => {
                assert_eq!(path, invalid_manifest.join("default/manifest"));
                assert_eq!(
                    source,
                    crate::klib::KlibManifestError::InvalidUtf8 { valid_up_to: 12 }
                );
            }
            Err(error) => panic!("unexpected invalid-manifest error: {error}"),
            Ok(_) => panic!("KLIB with invalid manifest initialized"),
        }

        let missing_module = directory.join("missing-module");
        write(
            &missing_module,
            "default/manifest",
            b"unique_name=fixture\n",
        );
        match CommonExpectationIndex::read(&missing_module) {
            Err(CommonExpectationError::Container(KlibError::MissingEntry { archive, entry })) => {
                assert_eq!(archive, missing_module);
                assert_eq!(entry, "default/linkdata/module");
            }
            Err(error) => panic!("unexpected missing-module error: {error}"),
            Ok(_) => panic!("KLIB without module header initialized"),
        }

        let empty_module = directory.join("empty-module");
        write(&empty_module, "default/manifest", b"unique_name=fixture\n");
        write(&empty_module, "default/linkdata/module", &[]);
        match CommonExpectationIndex::read(&empty_module) {
            Err(CommonExpectationError::InvalidModuleHeader { path, source }) => {
                assert_eq!(path, empty_module.join("default/linkdata/module"));
                assert_eq!(source.offset, 0);
                assert_eq!(source.detail, "empty KLIB module header");
            }
            Err(error) => panic!("unexpected empty-module error: {error}"),
            Ok(_) => panic!("KLIB with empty module header initialized"),
        }

        let invalid_fragment = directory.join("invalid-fragment");
        write(
            &invalid_fragment,
            "default/manifest",
            b"unique_name=fixture\n",
        );
        write(
            &invalid_fragment,
            "default/linkdata/module",
            VALID_MODULE_HEADER,
        );
        write(
            &invalid_fragment,
            "default/linkdata/root_package/0_.knm",
            &[0x22, 0x02, 0x08],
        );
        let index = match CommonExpectationIndex::read(&invalid_fragment) {
            Ok(index) => index,
            Err(error) => panic!("opening reads no declaration fragment: {error}"),
        };
        assert!(
            index
                .package_function_roles()
                .expect("a KLIB without IR identities has no role inventory")
                .is_empty(),
            "no package declares a role identity, so no fragment is read"
        );

        let package_mismatch = directory.join("package-mismatch");
        write_valid_root_klib(&package_mismatch);
        let root = package_mismatch.join("default/linkdata/root_package/0_.knm");
        let named = package_mismatch.join("default/linkdata/package_demo/0_demo.knm");
        std::fs::create_dir_all(named.parent().expect("named fragment parent"))
            .expect("create named fragment parent");
        std::fs::rename(root, named).expect("move fragment into mismatching package");
        match CommonExpectationIndex::read(&package_mismatch) {
            Err(CommonExpectationError::PackageInventoryMismatch {
                path,
                header,
                fragments,
            }) => {
                assert_eq!(path, package_mismatch.join("default/linkdata/module"));
                assert_eq!(header, [""]);
                assert_eq!(fragments, ["demo"]);
            }
            Err(error) => panic!("unexpected package-mismatch error: {error}"),
            Ok(_) => panic!("KLIB with mismatching package inventory initialized"),
        }

        for (tag, declaration) in [(0x4a, "function"), (0x52, "property")] {
            let fragment = [
                0x0a, 0x03, 0x0a, 0x01, b'C', 0x12, 0x06, 0x0a, 0x04, 0x10, 0x00, 0x18, 0x00, 0x22,
                0x06, 0x18, 0x00, tag, 0x02, 0x10, 0x80,
            ];
            let error = crate::metadata::semantic::parse_package_fragment_checked(&fragment)
                .err()
                .expect("truncated nested declaration must fail the whole fragment");
            assert_eq!(error.offset, 21);
            assert_eq!(error.detail, format!("truncated {declaration} declaration"));
        }
    }

    fn exact_initialization_diagnostic(
        tag: &str,
        configure: impl FnOnce(&Path),
    ) -> (std::path::PathBuf, Vec<crate::diag::Diagnostic>) {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "krusty-common-expectation-{tag}-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).expect("create diagnostic fixture directory");
        let stdlib = directory.join("kotlin-stdlib.jar");
        write_empty_zip(&stdlib);
        let klib = directory.join("kotlin-stdlib-wasm-js.klib");
        configure(&klib);
        let mut diagnostics = DiagSink::new();
        let analysis = crate::frontend::analyze_source_set_in(
            &[SourceInput::kotlin("fun answer() = missing")],
            crate::frontend::PlatformProvider::jvm(JvmLibraries::new(std::sync::Arc::new(
                Classpath::new(vec![stdlib]),
            ))),
            &Session::default(),
            &mut diagnostics,
        );
        assert_eq!(analysis.files.len(), 1);
        assert!(analysis.types[0].is_none());
        assert_eq!(
            diagnostics.diags.len(),
            1,
            "no unresolved-reference cascade"
        );
        assert_eq!(diagnostics.diags[0].file, 0);
        assert_eq!(diagnostics.diags[0].span, Span::new(0, 0));
        assert_eq!(diagnostics.diags[0].severity, Severity::Error);
        (klib, diagnostics.diags)
    }

    #[test]
    fn invalid_header_and_package_mismatch_are_exact_frontend_diagnostics() {
        let (header_klib, header) = exact_initialization_diagnostic("header", |klib| {
            write(klib, "default/manifest", b"unique_name=fixture\n");
            write(klib, "default/linkdata/module", &[0x08, 0x01]);
        });
        assert_eq!(
            header[0].msg,
            format!(
                "cannot load Kotlin common-expectation dependency: invalid KLIB module header {}: field in KLIB module header has wire type 0, expected 2 at byte 1",
                header_klib.join("default/linkdata/module").display()
            )
        );

        let (mismatch_klib, mismatch) = exact_initialization_diagnostic("mismatch", |klib| {
            write(klib, "default/manifest", b"unique_name=fixture\n");
            write(klib, "default/linkdata/module", VALID_MODULE_HEADER);
            write(
                klib,
                "default/linkdata/package_demo/0_demo.knm",
                VALID_ROOT_FRAGMENT,
            );
        });
        assert_eq!(
            mismatch[0].msg,
            format!(
                "cannot load Kotlin common-expectation dependency: KLIB module header {} names packages [\"\"], but linkdata contains [\"demo\"]",
                mismatch_klib.join("default/linkdata/module").display()
            )
        );
    }

    /// The paired stdlib and its common KLIB, copied beside each other with the first fragment of
    /// `kotlin.ranges`, a package that declares role identities, replaced by a truncated one.
    fn paired_stdlib_with_corrupt_range_fragment(
        stdlib: &Path,
        fragment: &[u8],
    ) -> (std::path::PathBuf, std::path::PathBuf, String) {
        use std::io::Write as _;
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "krusty-common-expectation-lazy-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).expect("create paired stdlib directory");
        let copied_stdlib = directory.join("kotlin-stdlib.jar");
        std::fs::copy(stdlib, &copied_stdlib).expect("copy the paired stdlib");
        let source = stdlib.with_file_name("kotlin-stdlib-wasm-js.klib");
        let klib = directory.join("kotlin-stdlib-wasm-js.klib");
        let mut original = zip::ZipArchive::new(
            std::fs::File::open(&source).expect("open the paired common KLIB"),
        )
        .expect("read the paired common KLIB");
        let mut copy = zip::ZipWriter::new(
            std::fs::File::create(&klib).expect("create the corrupted common KLIB"),
        );
        let mut corrupted = None;
        for index in 0..original.len() {
            let entry = original.by_index_raw(index).expect("read a KLIB entry");
            let name = entry.name().expect("a KLIB entry name").to_string();
            if corrupted.is_none()
                && name.starts_with("default/linkdata/package_kotlin.ranges/")
                && name.ends_with(".knm")
            {
                drop(entry);
                copy.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
                    .expect("start the corrupt fragment");
                copy.write_all(fragment)
                    .expect("write the corrupt fragment");
                corrupted = Some(name);
            } else {
                copy.raw_copy_file(entry).expect("copy a KLIB entry");
            }
        }
        copy.finish().expect("finish the corrupted common KLIB");
        let entry = corrupted.expect("kotlin.ranges declares a fragment");
        (copied_stdlib, klib, entry)
    }

    fn analyze_with_stdlib(stdlib: &Path, source: &str) -> Vec<crate::diag::Diagnostic> {
        let mut diagnostics = DiagSink::new();
        crate::frontend::analyze_source_set_in(
            &[SourceInput::kotlin(source)],
            crate::frontend::PlatformProvider::jvm(JvmLibraries::new(std::sync::Arc::new(
                Classpath::new(vec![stdlib.to_path_buf()]),
            ))),
            &Session::default(),
            &mut diagnostics,
        );
        diagnostics.diags
    }

    #[test]
    fn role_package_fragments_are_validated_on_the_first_lookup_a_role_could_apply_to() {
        let Some(stdlib) = crate::toolchain::stdlib_jar() else {
            return;
        };
        if !stdlib
            .with_file_name("kotlin-stdlib-wasm-js.klib")
            .is_file()
        {
            return;
        }
        let malformed_function = [
            0x0a, 0x03, 0x0a, 0x01, b'C', 0x12, 0x06, 0x0a, 0x04, 0x10, 0x00, 0x18, 0x00, 0x22,
            0x06, 0x18, 0x00, 0x4a, 0x02, 0x10, 0x80,
        ];
        let (copied_stdlib, klib, entry) =
            paired_stdlib_with_corrupt_range_fragment(&stdlib, &malformed_function);

        let unrelated = analyze_with_stdlib(&copied_stdlib, "fun answer() = 42");
        assert_eq!(
            unrelated.len(),
            0,
            "no lookup a role could apply to reads the corrupt fragment: {:?}",
            unrelated
                .iter()
                .map(|diagnostic| &diagnostic.msg)
                .collect::<Vec<_>>()
        );

        let range = analyze_with_stdlib(&copied_stdlib, "fun range() = 1.0..2.0");
        assert_eq!(range.len(), 1, "no unresolved-reference cascade");
        assert_eq!(range[0].file, 0);
        assert_eq!(range[0].span, Span::new(0, 0));
        assert_eq!(range[0].severity, Severity::Error);
        assert_eq!(
            range[0].msg,
            format!(
                "cannot load Kotlin common-expectation dependency: invalid KLIB metadata fragment {entry:?} in {}: truncated function declaration at byte 21",
                klib.display()
            )
        );

        std::fs::remove_dir_all(copied_stdlib.parent().expect("fixture directory"))
            .expect("remove the paired stdlib fixture");
    }
}
