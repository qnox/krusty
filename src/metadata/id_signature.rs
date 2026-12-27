//! Public declaration identities stored in a KLIB serialized-IR signature table.
//!
//! Kotlin serializes a public declaration as `IdSignature.public_sig`, containing a
//! `CommonIdSignature`. Package and declaration names are paths of string-table indices, not one
//! spelling to split and later re-intern. This module preserves those paths structurally and keeps
//! the member id and semantic mask in the identity used to join metadata declarations to IR.

use super::decode::{field, require_wire, Cursor, PackageFragmentDecodeError};

mod checked_types;
mod city_hash;
mod mangling;
mod metadata_declarations;
mod signature_tree;

pub(crate) use checked_types::{kotlin_class_path, kotlin_qualified_name};
pub use mangling::{
    accessor_mangled, accessor_signature, callable_full_name, callable_mangled, callable_signature,
    class_signature, enclosing_callable_mangled, enum_entry_signature, getter_full_name,
    mangled_id, property_mangled, property_signature, Accessor, CallableShape, ClassScope,
    DeclarationContainer, ManglingError, Placement, PropertyShape, SignatureType,
    TypeParameterShape, TypeView,
};
pub(crate) use metadata_declarations::compiled_property_setter_signature;
pub use metadata_declarations::{
    compiled_constructor_signature, compiled_function_signature, constructor_signature,
    enum_class_member_signatures, member_property_accessor_signature, member_signature,
    metadata_class_signature, metadata_enum_entry_signature, package_function_signature,
    package_property_accessor_signature, package_property_signature, CompiledSignatureTypes,
    EnumClassMemberSignatures, MetadataAccessor, MetadataClass, MetadataContainer,
};
pub use signature_tree::SignatureTree;

/// The signature mask flag kotlinc sets on every declaration a Native interop library serializes
/// (`IdSignature.Flags.IS_NATIVE_INTEROP_LIBRARY`).
const NATIVE_INTEROP_LIBRARY_MASK: u64 = 0b100;

/// One exact qualified path in a public KLIB signature.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct KlibNamePath {
    /// Shared, so the many references a body makes to one declaration do not each copy its path.
    segments: std::sync::Arc<[String]>,
}

impl KlibNamePath {
    pub fn segments(&self) -> &[String] {
        &self.segments
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Whether both paths are one stored list, which is what makes a clone of a signature cheap.
    #[cfg(test)]
    pub(crate) fn shares_segments_with(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.segments, &other.segments)
    }
}

/// The package and declaration paths of a public signature, without its member id and mask: the
/// key under which a class is found from a member it declares.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct KlibDeclarationPath {
    package: KlibNamePath,
    declaration: KlibNamePath,
}

/// Kotlin's public `CommonIdSignature`, before any provider or target representation.
///
/// Both qualified paths, the member id, and the semantic mask participate in equality and hashing.
/// A member-id collision therefore cannot alias two declarations with different exact paths.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct KlibPublicIdSignature {
    package: KlibNamePath,
    declaration: KlibNamePath,
    member_id: Option<u64>,
    mask: u64,
}

impl KlibPublicIdSignature {
    /// Append this signature's identity bytes in an injective encoding: the package and
    /// declaration segments, each list and string length-prefixed, then the member id and mask.
    /// A backend that joins declarations across modules compares these bytes, never a spelling.
    pub(crate) fn write_identity(&self, bytes: &mut Vec<u8>) {
        for segments in [self.package().segments(), self.declaration().segments()] {
            bytes.extend_from_slice(&(segments.len() as u32).to_le_bytes());
            for segment in segments {
                bytes.extend_from_slice(&(segment.len() as u32).to_le_bytes());
                bytes.extend_from_slice(segment.as_bytes());
            }
        }
        match self.member_id() {
            Some(id) => {
                bytes.push(1);
                bytes.extend_from_slice(&id.to_le_bytes());
            }
            None => bytes.push(0),
        }
        bytes.extend_from_slice(&self.mask().to_le_bytes());
    }

    pub fn package(&self) -> &KlibNamePath {
        &self.package
    }

    pub fn declaration(&self) -> &KlibNamePath {
        &self.declaration
    }

    pub fn member_id(&self) -> Option<u64> {
        self.member_id
    }

    pub fn mask(&self) -> u64 {
        self.mask
    }

    /// The class that declares this member: the same package and the declaration path without
    /// its last segment, as a class is identified (no member id, no mask). `None` for a
    /// top-level declaration.
    pub(crate) fn owner_class(&self) -> Option<Self> {
        let (_, owner) = self.declaration.segments.split_last()?;
        if owner.is_empty() {
            return None;
        }
        Some(Self {
            package: self.package.clone(),
            declaration: KlibNamePath {
                segments: owner.into(),
            },
            member_id: None,
            mask: 0,
        })
    }

    /// This member's exact identity as a member of `class`: the same member segment, member id
    /// and mask under the class's paths. kotlinc's member ids hash the member's own mangled
    /// signature, never its owner, so an inherited member keeps them in every class.
    pub(crate) fn as_member_of(&self, class: &Self) -> Option<Self> {
        let member = self.declaration.segments.last()?;
        let mut declaration = class.declaration.segments.to_vec();
        declaration.push(member.clone());
        Some(Self {
            package: class.package.clone(),
            declaration: KlibNamePath {
                segments: declaration.into(),
            },
            member_id: self.member_id,
            mask: self.mask,
        })
    }

    /// This identity as a library that is not a Native interop library serializes it: the same
    /// declaration without the interop flag its mask carries when an interop library does.
    pub(crate) fn outside_interop_library(&self) -> Self {
        Self {
            mask: self.mask & !NATIVE_INTEROP_LIBRARY_MASK,
            ..self.clone()
        }
    }

    /// The function `name` that this class declares, identified by its mangled signature as
    /// kotlinc writes it (`invoke(1:0;1:1){}`). The mask is that of a declaration that is not
    /// `expect`.
    pub(crate) fn member_function(&self, name: &str, mangled: &str) -> Self {
        let mut declaration = self.declaration.segments.to_vec();
        declaration.push(name.to_owned());
        Self {
            package: self.package.clone(),
            declaration: KlibNamePath {
                segments: declaration.into(),
            },
            member_id: Some(city_hash::city_hash64(mangled.as_bytes())),
            mask: 0,
        }
    }

    /// The package and declaration paths of this signature, without its member id and mask.
    pub(crate) fn declaration_path(&self) -> KlibDeclarationPath {
        KlibDeclarationPath {
            package: self.package.clone(),
            declaration: self.declaration.clone(),
        }
    }

    /// The paths of the class that declares this member: its package, and its declaration path
    /// without the last segment. `None` for an empty declaration path.
    pub(crate) fn owner_path(&self) -> Option<KlibDeclarationPath> {
        let (_, owner) = self.declaration.segments.split_last()?;
        Some(KlibDeclarationPath {
            package: self.package.clone(),
            declaration: KlibNamePath {
                segments: owner.into(),
            },
        })
    }

    /// Public class identity for an already-resolved classifier.
    ///
    /// KLIB serialized IR names classifier types by the same structural package/declaration paths
    /// as metadata. This conversion stays at that serialization boundary and walks the interned
    /// nesting relation; it never renders a name and parses it back for lookup.
    pub(crate) fn classifier(classifier: crate::types::TypeName) -> Self {
        let classes = checked_types::kotlin_class_path(classifier)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let package = classifier
            .package()
            .split('/')
            .filter(|segment| !segment.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        Self {
            package: KlibNamePath {
                segments: package.into(),
            },
            declaration: KlibNamePath {
                segments: classes.into(),
            },
            member_id: None,
            mask: 0,
        }
    }

    /// The identity of the entry `name` of the enum class `classifier`: the class's paths with the
    /// entry's name appended, and neither a member id nor a mask, as kotlinc serializes it.
    pub(crate) fn enum_entry(classifier: crate::types::TypeName, name: &str) -> Self {
        let class = Self::classifier(classifier);
        let mut declaration = class.declaration.segments.to_vec();
        declaration.push(name.to_owned());
        Self {
            declaration: KlibNamePath {
                segments: declaration.into(),
            },
            ..class
        }
    }

    /// The signature Kotlin/Native's `klib dump-metadata-signatures` renders as `line`:
    /// `<package>/<declaration path>|<mangled name>[<mask in binary>]`, with `null` for a
    /// declaration that has no member id. `None` when `line` is not in that form.
    pub fn from_rendered(line: &str) -> Option<Self> {
        let (package, rest) = line.split_once('/')?;
        let (declaration, rest) = rest.split_once('|')?;
        let (mangled, mask) = rest.strip_suffix(']')?.rsplit_once('[')?;
        let path = |text: &str| {
            let segments = text.split('.').map(str::to_owned).collect::<Vec<_>>();
            segments
                .iter()
                .all(|segment| !segment.is_empty())
                .then(|| KlibNamePath {
                    segments: segments.into(),
                })
        };
        Some(Self {
            package: if package.is_empty() {
                KlibNamePath {
                    segments: std::sync::Arc::default(),
                }
            } else {
                path(package)?
            },
            declaration: path(declaration)?,
            member_id: match mangled {
                "null" => None,
                mangled => Some(city_hash::city_hash64(mangled.as_bytes())),
            },
            mask: u64::from_str_radix(mask, 2).ok()?,
        })
    }

    /// Whether this is one exact externally serialized declaration identity.
    ///
    /// This is intentionally stricter than matching a declaration spelling: both qualified paths,
    /// the ABI member id, and the semantic mask participate. Compiler-owned roles may therefore be
    /// attached to a trusted KLIB declaration without granting the role to another declaration that
    /// merely has the same name or source signature.
    pub(crate) fn matches_exact(
        &self,
        package: &[&str],
        declaration: &[&str],
        member_id: u64,
        mask: u64,
    ) -> bool {
        self.package
            .segments()
            .iter()
            .map(String::as_str)
            .eq(package.iter().copied())
            && self
                .declaration
                .segments()
                .iter()
                .map(String::as_str)
                .eq(declaration.iter().copied())
            && self.member_id == Some(member_id)
            && self.mask == mask
    }
}

/// Kotlin's `AccessorIdSignature`: a getter or setter of a public property, named by the
/// property's identity, the accessor's name (`<get-size>`) and the accessor's own member id.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct KlibAccessorIdSignature {
    property: KlibPublicIdSignature,
    name: std::sync::Arc<str>,
    member_id: u64,
    mask: u64,
}

impl KlibAccessorIdSignature {
    pub(crate) fn new(
        property: KlibPublicIdSignature,
        name: String,
        member_id: u64,
        mask: u64,
    ) -> Self {
        Self {
            property,
            name: name.into(),
            member_id,
            mask,
        }
    }

    pub fn property(&self) -> &KlibPublicIdSignature {
        &self.property
    }

    /// This identity as a library that is not a Native interop library serializes it: see
    /// [`KlibPublicIdSignature::outside_interop_library`].
    pub(crate) fn outside_interop_library(&self) -> Self {
        Self {
            property: self.property.outside_interop_library(),
            mask: self.mask & !NATIVE_INTEROP_LIBRARY_MASK,
            ..self.clone()
        }
    }

    /// This accessor's exact identity as a member of `class`, whose property keeps its member id:
    /// see [`KlibPublicIdSignature::as_member_of`].
    pub(crate) fn as_member_of(&self, class: &KlibPublicIdSignature) -> Option<Self> {
        Some(Self {
            property: self.property.as_member_of(class)?,
            name: self.name.clone(),
            member_id: self.member_id,
            mask: self.mask,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn member_id(&self) -> u64 {
        self.member_id
    }

    pub fn mask(&self) -> u64 {
        self.mask
    }
}

/// The exact serialized-IR identity of one dependency declaration a KLIB provider publishes.
///
/// A function, property, or class carries its public signature; a property accessor carries the
/// accessor signature nested in its property's. This is the join key between a selected metadata
/// declaration and its decoded IR body; it is never derived from a declaration spelling.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum KlibDeclarationSignature {
    Public(KlibPublicIdSignature),
    Accessor(KlibAccessorIdSignature),
    /// A top-level function private to its file, by its file-local identity: the KLIB's file
    /// index and that file's signature slot. No provider publishes it; only a body of its own
    /// module calls it, so it names a declaration only together with that module.
    FileLocal {
        file: u32,
        slot: u32,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KlibIdSignatureDecodeError {
    offset: usize,
    detail: String,
}

impl KlibIdSignatureDecodeError {
    pub fn offset(&self) -> usize {
        self.offset
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl std::fmt::Display for KlibIdSignatureDecodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} at byte {}", self.detail, self.offset)
    }
}

impl std::error::Error for KlibIdSignatureDecodeError {}

impl From<PackageFragmentDecodeError> for KlibIdSignatureDecodeError {
    fn from(error: PackageFragmentDecodeError) -> Self {
        let (offset, detail) = error.into_parts();
        Self { offset, detail }
    }
}

#[derive(Clone, Copy)]
struct StringIndex {
    value: u64,
    offset: usize,
}

fn signature_error(cursor: &Cursor<'_>, detail: impl Into<String>) -> KlibIdSignatureDecodeError {
    KlibIdSignatureDecodeError {
        offset: cursor.position(),
        detail: detail.into(),
    }
}

fn push_string_index(
    indices: &mut Vec<StringIndex>,
    cursor: &mut Cursor<'_>,
    wire: u64,
    context: &str,
) -> Result<(), KlibIdSignatureDecodeError> {
    match wire {
        0 => {
            let offset = cursor.position();
            indices.push(StringIndex {
                value: cursor.varint(context)?,
                offset,
            });
        }
        2 => {
            let (bytes, base) = cursor.length_delimited(context)?;
            let mut packed = Cursor::new(bytes, base);
            while !packed.at_end() {
                let offset = packed.position();
                indices.push(StringIndex {
                    value: packed.varint(context)?,
                    offset,
                });
            }
        }
        _ => {
            return Err(signature_error(
                cursor,
                format!("field in {context} has wire type {wire}, expected 0 or 2"),
            ));
        }
    }
    Ok(())
}

fn path(
    indices: Vec<StringIndex>,
    strings: &[String],
    context: &str,
) -> Result<KlibNamePath, KlibIdSignatureDecodeError> {
    let mut segments = Vec::with_capacity(indices.len());
    for index in indices {
        if index.value > i32::MAX as u64 {
            return Err(KlibIdSignatureDecodeError {
                offset: index.offset,
                detail: format!(
                    "{context} string index {} is outside the non-negative int32 range",
                    index.value
                ),
            });
        }
        let value = usize::try_from(index.value).map_err(|_| KlibIdSignatureDecodeError {
            offset: index.offset,
            detail: format!(
                "{context} string index {} exceeds the host range",
                index.value
            ),
        })?;
        let segment = strings
            .get(value)
            .cloned()
            .ok_or_else(|| KlibIdSignatureDecodeError {
                offset: index.offset,
                detail: format!("{context} references absent string {value}"),
            })?;
        segments.push(segment);
    }
    Ok(KlibNamePath {
        segments: segments.into(),
    })
}

/// kotlinc writes a package path as its qualified name split at the dots, so the root package is
/// one empty segment. Every other boundary names the root package by the empty path, and its
/// deserializer joins the segments back into the same empty name, so both spellings are one
/// package.
fn root_package_as_empty(package: KlibNamePath) -> KlibNamePath {
    match &*package.segments {
        [segment] if segment.is_empty() => KlibNamePath {
            segments: std::sync::Arc::default(),
        },
        _ => package,
    }
}

fn decode_common_signature(
    bytes: &[u8],
    base: usize,
    strings: &[String],
) -> Result<KlibPublicIdSignature, KlibIdSignatureDecodeError> {
    let mut cursor = Cursor::new(bytes, base);
    let mut package = Vec::new();
    let mut declaration = Vec::new();
    let mut old_member_id = None;
    let mut member_id = None;
    let mut mask = None;
    let mut debug_info = None;
    while !cursor.at_end() {
        let (field, wire) = field(&mut cursor, "CommonIdSignature")?;
        match field {
            1 => push_string_index(&mut package, &mut cursor, wire, "package path")?,
            2 => push_string_index(&mut declaration, &mut cursor, wire, "declaration path")?,
            3 => {
                require_wire(&cursor, wire, 0, "pre-2.4 member id")?;
                if old_member_id
                    .replace(cursor.varint("pre-2.4 member id")?)
                    .is_some()
                {
                    return Err(signature_error(&cursor, "duplicate pre-2.4 member id"));
                }
            }
            4 => {
                require_wire(&cursor, wire, 0, "signature mask")?;
                if mask.replace(cursor.varint("signature mask")?).is_some() {
                    return Err(signature_error(&cursor, "duplicate signature mask"));
                }
            }
            5 => {
                require_wire(&cursor, wire, 0, "signature debug-info id")?;
                if debug_info
                    .replace(cursor.varint("signature debug-info id")?)
                    .is_some()
                {
                    return Err(signature_error(
                        &cursor,
                        "duplicate signature debug-info id",
                    ));
                }
            }
            6 => {
                require_wire(&cursor, wire, 1, "member id")?;
                if member_id.replace(cursor.fixed64("member id")?).is_some() {
                    return Err(signature_error(&cursor, "duplicate member id"));
                }
            }
            _ => cursor.skip(wire, "CommonIdSignature field")?,
        }
    }
    // Kotlin 2.4 moved the id from int64 field 3 to fixed64 field 6. Its authoritative
    // deserializer chooses the current field when both occur and consults the old one only when
    // field 6 is absent.
    let member_id = member_id.or(old_member_id);
    Ok(KlibPublicIdSignature {
        package: root_package_as_empty(path(package, strings, "package path")?),
        declaration: path(declaration, strings, "declaration path")?,
        member_id,
        mask: mask.unwrap_or(0),
    })
}

/// Decode an `IdSignature` table entry when it is Kotlin's public `CommonIdSignature` form.
///
/// `Ok(None)` means the entry contains exactly one well-framed non-public signature kind. Any
/// missing, duplicated, truncated, or ill-typed identity is an error; callers must not
/// recover by matching declaration spellings or parameter tuples.
pub fn decode_public_id_signature(
    bytes: &[u8],
    strings: &[String],
) -> Result<Option<KlibPublicIdSignature>, KlibIdSignatureDecodeError> {
    let mut cursor = Cursor::new(bytes, 0);
    let mut public = None;
    let mut kind = None;
    while !cursor.at_end() {
        let (field, wire) = field(&mut cursor, "IdSignature")?;
        if (1..=7).contains(&field) {
            if kind.replace(field).is_some() {
                return Err(signature_error(
                    &cursor,
                    "IdSignature contains more than one identity kind",
                ));
            }
            let expected = if field == 4 { 0 } else { 2 };
            require_wire(&cursor, wire, expected, "IdSignature kind")?;
            if field == 1 {
                let (bytes, base) = cursor.length_delimited("public IdSignature")?;
                public = Some(decode_common_signature(bytes, base, strings)?);
            } else if wire == 0 {
                cursor.varint("non-public IdSignature")?;
            } else {
                cursor.length_delimited("non-public IdSignature")?;
            }
        } else {
            cursor.skip(wire, "IdSignature field")?;
        }
    }
    if kind.is_none() {
        return Err(KlibIdSignatureDecodeError {
            offset: 0,
            detail: "IdSignature has no identity kind".to_string(),
        });
    }
    Ok(public)
}

#[cfg(test)]
mod tests {
    use crate::fx_hash::HashSet;

    use super::*;

    #[test]
    fn a_rendered_signature_is_the_signature_mangling_computes() {
        let package = ["platform".to_owned(), "posix".to_owned()];
        let computed = callable_signature(
            DeclarationContainer::<crate::metadata::semantic::KotlinType> {
                package: &package,
                classes: &[],
                native_interop_library: true,
            },
            &CallableShape {
                name: "pthread_self",
                contexts: Vec::new(),
                receiver: None,
                params: Vec::new(),
                vararg: None,
                type_parameters: Vec::new(),
                expect: false,
                placement: Placement::Ordinary,
            },
        )
        .expect("a parameterless function is signable");
        assert_eq!(
            KlibPublicIdSignature::from_rendered(
                "platform.posix/pthread_self|pthread_self(){}[100]"
            ),
            Some(computed)
        );
        assert_eq!(
            KlibPublicIdSignature::from_rendered("platform.posix/timespec.Companion|null[100]"),
            Some(KlibPublicIdSignature {
                package: KlibNamePath {
                    segments: std::sync::Arc::new(package.clone()),
                },
                declaration: KlibNamePath {
                    segments: vec!["timespec".to_owned(), "Companion".to_owned()].into(),
                },
                member_id: None,
                mask: 4,
            })
        );
        for malformed in [
            "platform.posix/pthread_self(){}[100]",
            "platform.posix/pthread_self|pthread_self(){}[12]",
            "platform.posix/pthread_self|pthread_self(){}",
            "platform..posix/pthread_self|pthread_self(){}[100]",
        ] {
            assert_eq!(
                KlibPublicIdSignature::from_rendered(malformed),
                None,
                "{malformed}"
            );
        }
    }

    fn varint(mut value: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            bytes.push(if value == 0 { byte } else { byte | 0x80 });
            if value == 0 {
                return bytes;
            }
        }
    }

    fn varint_field(into: &mut Vec<u8>, field: u64, value: u64) {
        into.extend(varint(field << 3));
        into.extend(varint(value));
    }

    fn bytes_field(into: &mut Vec<u8>, field: u64, value: &[u8]) {
        into.extend(varint(field << 3 | 2));
        into.extend(varint(value.len() as u64));
        into.extend(value);
    }

    fn fixed64_field(into: &mut Vec<u8>, field: u64, value: u64) {
        into.extend(varint(field << 3 | 1));
        into.extend(value.to_le_bytes());
    }

    fn public_signature(
        package: &[u64],
        declaration: &[u64],
        member_id: u64,
        mask: u64,
    ) -> Vec<u8> {
        let mut common = Vec::new();
        let package = package
            .iter()
            .flat_map(|index| varint(*index))
            .collect::<Vec<_>>();
        bytes_field(&mut common, 1, &package);
        for index in declaration {
            varint_field(&mut common, 2, *index);
        }
        fixed64_field(&mut common, 6, member_id);
        varint_field(&mut common, 4, mask);
        let mut signature = Vec::new();
        bytes_field(&mut signature, 1, &common);
        signature
    }

    #[test]
    fn public_signature_preserves_exact_segmented_identity() {
        let strings = ["fixture", "api", "Widget", "evaluate"]
            .map(str::to_string)
            .to_vec();
        let bytes = public_signature(&[0, 1], &[2, 3], 0xfedc_ba98_7654_3210, 5);
        let signature = decode_public_id_signature(&bytes, &strings)
            .expect("valid public signature")
            .expect("public identity");

        assert_eq!(signature.package().segments(), ["fixture", "api"]);
        assert_eq!(signature.declaration().segments(), ["Widget", "evaluate"]);
        assert_eq!(signature.member_id(), Some(0xfedc_ba98_7654_3210));
        assert_eq!(signature.mask(), 5);
    }

    #[test]
    fn root_package_single_empty_segment_is_the_empty_package_path() {
        let strings = ["", "chained"].map(str::to_string).to_vec();
        let written = decode_public_id_signature(&public_signature(&[0], &[1], 0x55, 0), &strings)
            .expect("valid root-package signature")
            .expect("public root-package signature");
        let empty = decode_public_id_signature(&public_signature(&[], &[1], 0x55, 0), &strings)
            .expect("valid empty-package signature")
            .expect("public empty-package signature");

        assert_eq!(written.package().segments(), [] as [String; 0]);
        assert_eq!(written, empty);
    }

    #[test]
    fn colliding_member_ids_do_not_alias_distinct_qualified_declarations() {
        let strings = ["alpha_fixture", "beta_fixture", "Node"]
            .map(str::to_string)
            .to_vec();
        let first = decode_public_id_signature(&public_signature(&[0], &[2], 0x55, 0), &strings)
            .expect("valid first signature")
            .expect("public first signature");
        let second = decode_public_id_signature(&public_signature(&[1], &[2], 0x55, 0), &strings)
            .expect("valid second signature")
            .expect("public second signature");

        assert_ne!(first, second);
        assert_eq!(HashSet::from_iter([first, second]).len(), 2);
    }

    #[test]
    fn malformed_public_signatures_report_exact_failures() {
        let strings = ["fixture".to_string()];

        let missing = public_signature(&[0], &[3], 7, 0);
        let error = decode_public_id_signature(&missing, &strings).expect_err("absent string");
        assert_eq!(error.offset(), 6);
        assert_eq!(
            error.detail(),
            "declaration path references absent string 3"
        );

        let outside_int32 = public_signature(&[0], &[i32::MAX as u64 + 1], 7, 0);
        let error = decode_public_id_signature(&outside_int32, &strings)
            .expect_err("out-of-range string index");
        assert_eq!(error.offset(), 6);
        assert_eq!(
            error.detail(),
            "declaration path string index 2147483648 is outside the non-negative int32 range"
        );

        let truncated = vec![0x0a, 0x09, 0x31];
        let error =
            decode_public_id_signature(&truncated, &strings).expect_err("truncated public payload");
        assert_eq!(error.offset(), 2);
        assert_eq!(error.detail(), "truncated public IdSignature");
    }

    #[test]
    fn current_member_id_takes_precedence_over_the_pre_2_4_field() {
        let mut common = Vec::new();
        varint_field(&mut common, 3, 7);
        fixed64_field(&mut common, 6, 8);
        let mut bytes = Vec::new();
        bytes_field(&mut bytes, 1, &common);

        let signature = decode_public_id_signature(&bytes, &[])
            .expect("both schema generations are well formed")
            .expect("public signature");
        assert_eq!(signature.member_id(), Some(8));
    }

    #[test]
    fn non_public_and_ambiguous_identity_kinds_are_distinct() {
        let strings = Vec::new();
        let mut private = Vec::new();
        bytes_field(&mut private, 2, &[]);
        assert_eq!(
            decode_public_id_signature(&private, &strings).expect("well-framed private identity"),
            None
        );

        let mut ambiguous = private;
        varint_field(&mut ambiguous, 4, 1);
        let error = decode_public_id_signature(&ambiguous, &strings)
            .expect_err("oneof collision must not pick a spelling path");
        assert_eq!(
            error.detail(),
            "IdSignature contains more than one identity kind"
        );
    }
}
