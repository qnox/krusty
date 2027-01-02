//! Shared Kotlin-metadata type and string-table encoder.
//!
//! A `Type` protobuf has the same schema inside packages, classes, properties, constructors,
//! contracts, and type aliases. Keep that schema here; the surrounding declaration builders only
//! decide which field contains the encoded type.

use crate::fx_hash::HashMap;
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use crate::metadata::{protobuf::Pb, serialize_string_table_types};
use crate::spelling::Spelled;
use crate::types::{Ty, TyKind, TypeName};

/// kotlinc's `JvmNameResolverBase.PREDEFINED_STRINGS`, indexed by `Record.predefined_index`.
/// This is also the decoder's canonical table; a test below prevents the two directions drifting.
pub(crate) const PREDEFINED_STRINGS: &[&str] = &[
    "kotlin/Any",
    "kotlin/Nothing",
    "kotlin/Unit",
    "kotlin/Throwable",
    "kotlin/Number",
    "kotlin/Byte",
    "kotlin/Double",
    "kotlin/Float",
    "kotlin/Int",
    "kotlin/Long",
    "kotlin/Short",
    "kotlin/Boolean",
    "kotlin/Char",
    "kotlin/CharSequence",
    "kotlin/String",
    "kotlin/Comparable",
    "kotlin/Enum",
    "kotlin/Array",
    "kotlin/ByteArray",
    "kotlin/DoubleArray",
    "kotlin/FloatArray",
    "kotlin/IntArray",
    "kotlin/LongArray",
    "kotlin/ShortArray",
    "kotlin/BooleanArray",
    "kotlin/CharArray",
    "kotlin/Cloneable",
    "kotlin/Annotation",
    "kotlin/collections/Iterable",
    "kotlin/collections/MutableIterable",
    "kotlin/collections/Collection",
    "kotlin/collections/MutableCollection",
    "kotlin/collections/List",
    "kotlin/collections/MutableList",
    "kotlin/collections/Set",
    "kotlin/collections/MutableSet",
    "kotlin/collections/Map",
    "kotlin/collections/MutableMap",
    "kotlin/collections/Map.Entry",
    "kotlin/collections/MutableMap.MutableEntry",
    "kotlin/collections/Iterator",
    "kotlin/collections/MutableIterator",
    "kotlin/collections/ListIterator",
    "kotlin/collections/MutableListIterator",
];

pub struct StringTable<'a> {
    strings: Vec<String>,
    records: Vec<Pb>,
    /// kotlinc's `JvmStringTable.map`: ONE map for plain strings (keyed by themselves) and class ids
    /// (keyed by the `pkg/Outer.Inner` name, not the stored `Lpkg/Outer$Inner;`). A class id whose
    /// name equals an earlier plain string reuses that string, and a later plain string equal to a
    /// recorded class name reuses the class id's index.
    names: HashMap<String, u32>,
    /// Indices of LOCAL class-name strings (`StringTableTypes.localName`, packed field 5): the
    /// string is the RAW internal name of a local/anonymous class, used as a class id verbatim.
    local_names: Vec<u32>,
    /// Indices of literal class ids; each opens a new `Record` rather than extending a plain run.
    record_starts: Vec<u32>,
    /// Classifiers declared in executable code (or nested in one): named by their raw internal
    /// name, marked local, wherever a class id is interned.
    local_classifiers: crate::fx_hash::HashSet<TypeName>,
    /// The local classifiers kotlinc gives no raw-name replacement: enum entry bodies, whose ids
    /// keep their `pkg/Enum.ENTRY` spelling.
    enum_entry_bodies: crate::fx_hash::HashSet<TypeName>,
    /// Exact anonymous declaration identities; their references use the same raw ID as their declaration.
    anonymous_classifiers: crate::fx_hash::HashSet<TypeName>,
    /// Explicit declaration approximation for non-denotable intersection types. Metadata has no
    /// classifier context of its own, so a target that emits intersections must supply the checked
    /// semantic lookup at the serialization boundary; absence is an error, never invariant fallback.
    intersection_approximation: Option<&'a dyn Fn(Ty) -> Option<Ty>>,
    /// Checked declaration lookup for `inner` classifiers. It distinguishes a known non-inner
    /// declaration from a classifier missing at the backend boundary.
    classifier_applications: ClassifierApplications<'a>,
    /// `Some` when the messages are written for a KLIB `PackageFragment` rather than a JVM
    /// `@Metadata` annotation: the two carry the same declaration schema but name classes and
    /// place types differently (see [`KlibTables`]).
    klib: Option<KlibTables>,
    /// Declaration names of the classifiers and type aliases this metadata abbreviates. A nested
    /// alias's semantic identity is a `/` child; its metadata class id joins the owner's segments
    /// with `$`, which only the declaration name can say.
    pub(crate) declaration_names: Option<DeclarationNameLookup<'a>>,
}

/// Own name evidence for a classifier or type alias already bound in this compilation.
pub type DeclarationNameLookup<'a> =
    &'a dyn Fn(
        crate::libraries::ClassifierDeclarationKey,
    ) -> Option<Option<crate::types::ClassifierDeclarationName>>;

/// What a KLIB fragment records beside its plain strings, and how it differs from the JVM carrier.
///
/// A class is named through the fragment's `QualifiedNameTable` — one `QualifiedName` per package or
/// class segment, each pointing at its parent — instead of a `d2` string with a `StringTableTypes`
/// record. And a declaration's types live in its container's `TypeTable` (the package's, or each
/// class's own), referenced by id (`return_type_id`, `Argument.type_id`, …) rather than inlined.
/// Both tables intern in first-use order, which is the order the serializer builds messages in, so
/// a type is interned at the moment it is attached, after its arguments.
#[derive(Default)]
struct KlibTables {
    common_annotation_fields: bool,
    qualified_names: Vec<Pb>,
    qualified_index: HashMap<Vec<u8>, u32>,
    /// One table per open container, innermost last.
    type_tables: Vec<KlibTypeTable>,
}

#[derive(Default)]
struct KlibTypeTable {
    types: Vec<Pb>,
    index: HashMap<Vec<u8>, u32>,
}

/// `QualifiedName.kind`: what one segment of a qualified name is.
#[derive(Clone, Copy)]
enum QualifiedNameKind {
    Class = 0,
    /// The protobuf default, so a package segment omits the field.
    Package = 1,
}

/// Where an `inner` classifier's flattened semantic application splits: its own leading
/// `own_arguments`, then the arguments of `outer`, the class whose instance it captures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InnerClassifier {
    pub outer: TypeName,
    pub own_arguments: usize,
}

/// Declaration-owned application layout. Lexical formals remain in semantic applications but do
/// not become arguments of a JVM local classifier. An inner instance instead records its outer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassifierApplication {
    Direct,
    LexicalCapture {
        own_arguments: usize,
        captured_arguments: usize,
    },
    Inner(InnerClassifier),
    /// An `inner` classifier of a local class, in a JVM annotation. Its outer class has no
    /// metadata identity, so kotlinc records the classifier's own arguments alone.
    InnerOfLocal {
        own_arguments: usize,
    },
}

/// Missing declaration evidence stops emission; direct and captured layouts are explicit facts.
pub type ClassifierApplications<'a> =
    &'a dyn Fn(TypeName) -> Result<ClassifierApplication, TypeName>;

fn direct_classifier_application(_: TypeName) -> Result<ClassifierApplication, TypeName> {
    Ok(ClassifierApplication::Direct)
}

/// Checked type facts supplied by a metadata-emitting target.
#[derive(Clone)]
pub struct MetadataTypeLookups<'a> {
    pub declaration_names: Option<DeclarationNameLookup<'a>>,
    pub intersection_approximation: Option<&'a dyn Fn(Ty) -> Option<Ty>>,
    pub classifier_applications: ClassifierApplications<'a>,
    pub local_classifiers: crate::fx_hash::HashSet<TypeName>,
    pub enum_entry_bodies: crate::fx_hash::HashSet<TypeName>,
    pub anonymous_classifiers: crate::fx_hash::HashSet<TypeName>,
}

impl Default for MetadataTypeLookups<'_> {
    fn default() -> Self {
        Self {
            declaration_names: None,
            intersection_approximation: None,
            // Standalone metadata-builder tests declare no inner classifiers. Production emitters
            // replace this with their frozen checked classifier view.
            classifier_applications: &direct_classifier_application,
            local_classifiers: Default::default(),
            enum_entry_bodies: Default::default(),
            anonymous_classifiers: Default::default(),
        }
    }
}

impl Default for StringTable<'_> {
    fn default() -> Self {
        Self {
            strings: Vec::new(),
            records: Vec::new(),
            names: HashMap::default(),
            local_names: Vec::new(),
            record_starts: Vec::new(),
            local_classifiers: Default::default(),
            enum_entry_bodies: Default::default(),
            anonymous_classifiers: Default::default(),
            intersection_approximation: None,
            classifier_applications: &direct_classifier_application,
            klib: None,
            declaration_names: None,
        }
    }
}

impl<'a> StringTable<'a> {
    pub(crate) fn with_local_classifiers(
        local_classifiers: &crate::fx_hash::HashSet<TypeName>,
        enum_entry_bodies: &crate::fx_hash::HashSet<TypeName>,
        anonymous_classifiers: &crate::fx_hash::HashSet<TypeName>,
        intersection_approximation: Option<&'a dyn Fn(Ty) -> Option<Ty>>,
        classifier_applications: ClassifierApplications<'a>,
    ) -> Self {
        StringTable {
            local_classifiers: local_classifiers.clone(),
            enum_entry_bodies: enum_entry_bodies.clone(),
            anonymous_classifiers: anonymous_classifiers.clone(),
            intersection_approximation,
            classifier_applications,
            ..StringTable::default()
        }
    }

    /// A table for a KLIB `PackageFragment`: plain strings, qualified names and type tables.
    pub fn klib(classifier_applications: ClassifierApplications<'a>) -> Self {
        Self {
            classifier_applications,
            klib: Some(KlibTables::default()),
            ..Self::default()
        }
    }

    /// The same table, approximating a non-denotable intersection with `approximate`.
    pub fn with_intersection_approximation(
        self,
        approximate: &'a dyn Fn(Ty) -> Option<Ty>,
    ) -> Self {
        Self {
            intersection_approximation: Some(approximate),
            ..self
        }
    }

    /// Project a checked application onto this carrier's metadata policy. KLIB retains its existing
    /// flattened applications; a JVM inner type with a local outer records no outer type.
    fn classifier_application(
        &self,
        classifier: TypeName,
    ) -> Result<ClassifierApplication, TypeEncodeError> {
        (self.classifier_applications)(classifier)
            .map(|application| match application {
                ClassifierApplication::LexicalCapture { .. } if self.is_klib() => {
                    ClassifierApplication::Direct
                }
                ClassifierApplication::Inner(inner)
                    if self.local_classifiers.contains(&inner.outer) =>
                {
                    if self.is_klib() {
                        ClassifierApplication::Direct
                    } else {
                        ClassifierApplication::InnerOfLocal {
                            own_arguments: inner.own_arguments,
                        }
                    }
                }
                other => other,
            })
            .map_err(TypeEncodeError::MissingClassifier)
    }

    pub(crate) fn is_klib(&self) -> bool {
        self.klib.is_some()
    }

    pub(crate) fn set_klib_annotation_fields(
        &mut self,
        reference: crate::kotlin_version::ReferenceProfile,
    ) {
        self.klib
            .as_mut()
            .expect("only a KLIB table uses the KLIB annotation protocol")
            .common_annotation_fields =
            reference.at_least(crate::kotlin_version::KotlinVersion::V2_5_0);
    }

    pub(crate) fn uses_legacy_klib_annotation_fields(&self) -> bool {
        self.klib
            .as_ref()
            .is_some_and(|tables| !tables.common_annotation_fields)
    }

    /// The field a type carries its annotations in.
    pub(crate) fn type_annotation_field(&self) -> u32 {
        if self.uses_legacy_klib_annotation_fields() {
            170
        } else {
            100
        }
    }

    /// Open a container's `TypeTable`; the declarations attached until [`Self::close_type_table`]
    /// reference types in it. A no-op for the JVM carrier, which inlines types.
    pub fn open_type_table(&mut self) {
        if let Some(klib) = &mut self.klib {
            klib.type_tables.push(KlibTypeTable::default());
        }
    }

    /// The `TypeTable` message of the innermost open container, or `None` when it holds no type.
    pub fn close_type_table(&mut self) -> Option<Pb> {
        let table = self.klib.as_mut()?.type_tables.pop()?;
        (!table.types.is_empty()).then(|| {
            let mut message = Pb::new();
            for ty in &table.types {
                message.repeated_message(1, ty); // TypeTable.type = 1
            }
            message
        })
    }

    /// The id of `ty` in the innermost open type table, interning it there; `None` for the JVM
    /// carrier, whose messages inline every type.
    pub fn type_id(&mut self, ty: &Pb) -> Option<u32> {
        let table = self
            .klib
            .as_mut()?
            .type_tables
            .last_mut()
            .expect("a KLIB type is attached inside an open container");
        let key = ty.canonical().into_bytes();
        if let Some(&id) = table.index.get(&key) {
            return Some(id);
        }
        let id = table.types.len() as u32;
        table.types.push(ty.clone());
        table.index.insert(key, id);
        Some(id)
    }

    /// Attach `ty` to `message`: inline as `inline_field` for the JVM carrier, by type-table id as
    /// `id_field` for a KLIB.
    pub fn put_type(&mut self, message: &mut Pb, inline_field: u32, id_field: u32, ty: &Pb) {
        match self.type_id(ty) {
            Some(id) => message.field_varint(id_field, u64::from(id)),
            None => message.field_message(inline_field, ty),
        }
    }

    /// The serialized `QualifiedNameTable` of a KLIB fragment.
    pub fn qualified_name_table(&self) -> Pb {
        let mut table = Pb::new();
        for name in self.klib.iter().flat_map(|klib| &klib.qualified_names) {
            table.repeated_message(1, name); // QualifiedNameTable.qualified_name = 1
        }
        table
    }

    /// The serialized `StringTable` of a KLIB fragment.
    pub fn string_table(&self) -> Pb {
        let mut table = Pb::new();
        for string in &self.strings {
            table.field_bytes(1, string.as_bytes()); // StringTable.string = 1
        }
        table
    }

    /// The qualified-name id of the package `segments`, interning each enclosing package first;
    /// `None` for the root package, which has no entry.
    pub fn klib_package(&mut self, segments: &[&str]) -> Option<u32> {
        let mut parent = None;
        for segment in segments {
            parent = Some(self.klib_qualified_name(parent, segment, QualifiedNameKind::Package));
        }
        parent
    }

    fn klib_qualified_name(
        &mut self,
        parent: Option<u32>,
        short_name: &str,
        kind: QualifiedNameKind,
    ) -> u32 {
        let short_name = self.local(short_name);
        let mut name = Pb::new();
        if let Some(parent) = parent {
            name.field_varint(1, u64::from(parent)); // QualifiedName.parent_qualified_name = 1
        }
        name.field_varint(2, u64::from(short_name)); // QualifiedName.short_name = 2
        if let QualifiedNameKind::Class = kind {
            name.field_varint(3, kind as u64); // QualifiedName.kind = 3
        }
        let klib = self
            .klib
            .as_mut()
            .expect("qualified names exist only in a KLIB fragment");
        let key = name.as_bytes().to_vec();
        if let Some(&index) = klib.qualified_index.get(&key) {
            return index;
        }
        let index = klib.qualified_names.len() as u32;
        klib.qualified_names.push(name);
        klib.qualified_index.insert(key, index);
        index
    }

    /// A classifier's qualified-name id: its package's segments, then each enclosing class, then
    /// itself, every parent interned before its child.
    fn klib_class_id(&mut self, classifier: TypeName) -> u32 {
        let mut nested = Vec::new();
        let mut outer = classifier;
        while let Some(owner) = outer.nested_owner() {
            nested.push(
                outer
                    .nested_segment_within(owner)
                    .expect("a recorded nested owner must own the classifier segment"),
            );
            outer = owner;
        }
        let mut package = Vec::new();
        let mut path = outer.parent();
        while let Some(segment) = path.filter(|segment| *segment != TypeName::ROOT) {
            package.push(segment.segment_ref());
            path = segment.parent();
        }
        package.reverse();
        let parent = self.klib_package(&package);
        let mut id =
            self.klib_qualified_name(parent, outer.segment_ref(), QualifiedNameKind::Class);
        for segment in nested.into_iter().rev() {
            id = self.klib_qualified_name(Some(id), segment, QualifiedNameKind::Class);
        }
        id
    }

    /// Append `string` with its own `record`, registered under `name` in [`Self::names`].
    fn push(&mut self, name: String, string: String, record: Pb) -> u32 {
        let index = self.strings.len() as u32;
        self.strings.push(string);
        self.records.push(record);
        self.names.insert(name, index);
        index
    }

    /// kotlinc's `getStringIndex`: any string recorded under this name, a class id included.
    pub fn local(&mut self, string: &str) -> u32 {
        if let Some(&index) = self.names.get(string) {
            return index;
        }
        self.push(string.to_owned(), string.to_owned(), Pb::new())
    }

    /// The predefined class name at `predefined` (`kotlin/Any`), interned as kotlinc's
    /// `getQualifiedClassNameIndex` does: an empty string carrying the predefined index.
    pub(crate) fn builtin(&mut self, predefined: usize) -> u32 {
        let name = PREDEFINED_STRINGS[predefined];
        if self.klib.is_some() {
            let mut segments = name.split('.');
            let top_level = segments.next().expect("split yields at least one segment");
            let classifier = segments.fold(crate::types::type_name(top_level), |owner, nested| {
                owner.nested_child(nested)
            });
            return self.klib_class_id(classifier);
        }
        if let Some(index) = self.non_local_name(name) {
            return index;
        }
        let mut record = Pb::new();
        record.field_varint(2, predefined as u64);
        self.push(name.to_owned(), String::new(), record)
    }

    /// The index recorded under class name `name`, when it is not a local class name.
    fn non_local_name(&self, name: &str) -> Option<u32> {
        self.names
            .get(name)
            .copied()
            .filter(|index| !self.local_names.contains(index))
    }

    pub fn class_id(&mut self, classifier: TypeName) -> u32 {
        if self.klib.is_some() {
            assert!(
                !self.local_classifiers.contains(&classifier),
                "a KLIB fragment does not record local classifiers"
            );
            return self.klib_class_id(classifier);
        }
        if self.local_classifiers.contains(&classifier) {
            if self.anonymous_classifiers.contains(&classifier) {
                return self.anonymous_class_id(classifier);
            }
            let literal = self.local_class_literal(classifier);
            return self.class_literal(literal, true);
        }
        if let Some(predefined) = predefined_index(classifier) {
            return self.builtin(predefined);
        }
        if let Some(names) = self.declaration_names {
            let key = crate::libraries::ClassifierDeclarationKey::Ordinary(classifier);
            match crate::metadata::class_id::ResolvedClassId::resolve(key, names) {
                Ok(resolved) => {
                    return self
                        .declaration_class_id(&resolved)
                        .expect("a resolved ordinary declaration encodes to a metadata class ID");
                }
                // Synthesized function classifiers (`kotlin/FunctionN`, `SuspendFunctionN`,
                // `KFunctionN`), builtin annotation markers when stdlib is absent, and plain
                // Java/external classifiers without a Kotlin declaration-name record are absent
                // from `declaration_names` and use their canonical internal spelling.
                Err(
                    crate::metadata::class_id::ClassIdError::MissingDeclaration(_)
                    | crate::metadata::class_id::ClassIdError::UnknownName(_),
                ) => {}
                Err(error) => {
                    panic!("cannot encode metadata class ID for {classifier}: {error}");
                }
            }
        }
        let encoded = class_id_of(classifier);
        if encoded.descriptor_shortcut {
            if let Some(index) = self.non_local_name(&encoded.literal) {
                return index;
            }
            let mut record = Pb::new();
            record.field_varint(3, 2); // DESC_TO_CLASS_ID
            return self.push(
                encoded.literal,
                format!("L{};", classifier.render()),
                record,
            );
        }
        self.class_literal(encoded.literal, false)
    }

    /// Serialize the name of the type-alias declaration selected during resolution.
    fn alias_class_id(&mut self, classifier: TypeName) -> Result<u32, TypeEncodeError> {
        let missing = || TypeEncodeError::MissingClassifier(classifier);
        let names = self.declaration_names.ok_or_else(missing)?;
        let alias = crate::libraries::ClassifierDeclarationKey::TypeAlias(classifier);
        let resolved = crate::metadata::class_id::ResolvedClassId::resolve(alias, names)
            .map_err(|_| missing())?;
        self.declaration_class_id(&resolved).map_err(|_| missing())
    }

    fn anonymous_class_id(&mut self, classifier: TypeName) -> u32 {
        self.class_literal(classifier.render(), true)
    }

    /// A declaration's class ID, using its retained segments in either metadata carrier.
    pub(crate) fn declaration_class_id(
        &mut self,
        class: &crate::metadata::class_id::ResolvedClassId,
    ) -> Result<u32, crate::metadata::class_id::ClassIdError> {
        let Some((package, names)) = class.declaration() else {
            if self.klib.is_some() {
                return Err(crate::metadata::class_id::ClassIdError::LocalInKlib(
                    class.classifier(),
                ));
            }
            assert!(
                self.local_classifiers.contains(&class.classifier()),
                "a raw class ID requires local provenance"
            );
            if class.is_anonymous() {
                return Ok(self.anonymous_class_id(class.classifier()));
            }
            return Ok(self.class_id(class.classifier()));
        };
        let package = package.render();
        if self.klib.is_some() {
            let parts = package
                .split('/')
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>();
            let mut parent = self.klib_package(&parts);
            for name in names {
                parent = Some(self.klib_qualified_name(parent, name, QualifiedNameKind::Class));
            }
            return Ok(parent.expect("a resolved class ID has a declaration segment"));
        }
        let prefix = if package.is_empty() {
            String::new()
        } else {
            format!("{package}/")
        };
        let relative = names.iter().map(AsRef::as_ref).collect::<Vec<&str>>();
        let literal = format!("{prefix}{}", relative.join("."));
        if let Some(predefined) = PREDEFINED_STRINGS.iter().position(|name| *name == literal) {
            return Ok(self.builtin(predefined));
        }
        if let Some(index) = self.non_local_name(&literal) {
            return Ok(index);
        }
        if !package.contains('$') && names.iter().all(|name| !name.contains('$')) {
            let mut record = Pb::new();
            record.field_varint(3, 2);
            return Ok(self.push(literal, format!("L{prefix}{};", relative.join("$")), record));
        }
        Ok(self.class_literal(literal, false))
    }

    /// A local classifier's id: the raw internal name of the classifier declared in executable
    /// code, then `.`-separated segments for the classes nested in it (`app/AKt$make$Local.In`).
    /// An enum entry body keeps its ordinary class id instead (`app/Coded.A.In`).
    fn local_class_literal(&self, classifier: TypeName) -> String {
        let mut nested = Vec::new();
        let mut outer = classifier;
        while let Some(owner) = outer
            .nested_owner()
            .filter(|owner| self.local_classifiers.contains(owner))
        {
            nested.push(
                outer
                    .nested_segment_within(owner)
                    .expect("a recorded nested owner must own the classifier segment"),
            );
            outer = owner;
        }
        let mut literal = if self.enum_entry_bodies.contains(&outer) {
            let enum_root = outer
                .existing_nested_owners()
                .into_iter()
                .rev()
                .find(|owner| self.enum_entry_bodies.contains(owner))
                .unwrap_or(outer);
            if let Some(enum_owner) = enum_root.nested_owner() {
                nested.push(
                    outer
                        .nested_segment_within(enum_owner)
                        .expect("a recorded nested owner must own the classifier segment"),
                );
                outer = enum_owner;
            }
            match self.declaration_names {
                Some(names) => {
                    let key = crate::libraries::ClassifierDeclarationKey::Ordinary(outer);
                    let resolved = crate::metadata::class_id::ResolvedClassId::resolve(key, names)
                        .unwrap_or_else(|error| {
                            panic!("enum entry body owner {outer} missing from metadata declaration names: {error}")
                        });
                    let (package, segments) = resolved
                        .declaration()
                        .expect("resolved enum entry body owner has a declared name");
                    if package == TypeName::ROOT {
                        segments.join(".")
                    } else {
                        format!("{}/{}", package.render(), segments.join("."))
                    }
                }
                None => class_id_of(outer).literal,
            }
        } else {
            outer.render()
        };
        for segment in nested.into_iter().rev() {
            literal.push('.');
            for ch in segment.chars() {
                literal.push(if ch == '$' { '.' } else { ch });
            }
        }
        literal
    }

    /// kotlinc's `JvmStringTable.getQualifiedClassNameIndex` for a class id stored literally (a
    /// local classifier, or a name with a `$`): it reuses an equal string only when that string's
    /// locality matches, and always opens a new record, which the plain strings after it extend.
    fn class_literal(&mut self, literal: String, local: bool) -> u32 {
        if let Some(&index) = self.names.get(&literal) {
            if local == self.local_names.contains(&index) {
                return index;
            }
        }
        let index = self.push(literal.clone(), literal, Pb::new());
        if local {
            self.local_names.push(index);
        }
        self.record_starts.push(index);
        index
    }

    pub(crate) fn serialize_types(&self) -> Pb {
        serialize_string_table_types(&self.records, &self.local_names, &self.record_starts)
    }

    pub(crate) fn into_strings(self) -> Vec<String> {
        self.strings
    }
}

fn predefined_index(classifier: TypeName) -> Option<usize> {
    PREDEFINED_STRINGS
        .iter()
        .position(|candidate| is_class_id(classifier, candidate))
}

/// Whether `classifier` is the class `class_id` names: a `/`-separated package path and top-level
/// class, then one `.`-separated segment per nesting level (`kotlin/collections/Map.Entry`).
/// Nesting is compared through the classifier's recorded owners, never through a flattened `$`
/// spelling, so `Map.Entry` is its nested `Entry` of `Map` and nothing else.
fn is_class_id(classifier: TypeName, class_id: &str) -> bool {
    let mut segments = class_id.split('.');
    let top_level = segments.next().expect("split yields at least one segment");
    let nested: Vec<&str> = segments.collect();
    let mut current = classifier;
    for segment in nested.iter().rev() {
        let Some(owner) = current.nested_owner() else {
            return false;
        };
        if current.nested_segment_within(owner) != Some(*segment) {
            return false;
        }
        current = owner;
    }
    current.nested_owner().is_none() && current.matches(top_level)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TypeEncodeError {
    MissingTypeParameter(String),
    MissingClassifier(TypeName),
    MissingIntersectionApproximation(Ty),
    NonMetadataType(Ty),
    /// A declaration whose type the resolution engine never determined reached `@Metadata`.
    NotDetermined,
    /// An inner classifier's application supplies fewer arguments than the classifier declares.
    InnerClassifierArity {
        classifier: TypeName,
        arguments: usize,
        own: usize,
    },
    LexicalClassifierArity {
        classifier: TypeName,
        arguments: usize,
        own: usize,
        captured: usize,
    },
}

impl fmt::Display for TypeEncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotDetermined => {
                write!(f, "a not-determined declaration type reached @Metadata")
            }
            Self::MissingTypeParameter(name) => {
                write!(
                    f,
                    "type parameter '{name}' is absent from the declaration table"
                )
            }
            Self::MissingClassifier(classifier) => write!(
                f,
                "classifier '{}' is absent from checked metadata facts",
                classifier.render()
            ),
            Self::MissingIntersectionApproximation(ty) => {
                write!(
                    f,
                    "intersection type '{}' reached @Metadata without checked declaration approximation",
                    ty.source_name()
                )
            }
            Self::NonMetadataType(ty) => {
                write!(
                    f,
                    "semantic type '{}' cannot appear in Kotlin metadata",
                    ty.source_name()
                )
            }
            Self::InnerClassifierArity {
                classifier,
                arguments,
                own,
            } => write!(
                f,
                "inner classifier '{}' declares {own} own type parameters but its application has {arguments} arguments",
                classifier.render()
            ),
            Self::LexicalClassifierArity {
                classifier,
                arguments,
                own,
                captured,
            } => write!(
                f,
                "local classifier '{}' declares {own} own and {captured} captured type parameters but its application has {arguments} arguments",
                classifier.render()
            ),
        }
    }
}

/// How a `Type` refers to each type parameter in scope, keyed by source and semantic name.
///
/// Ids follow kotlinc's per-declaration `Interner`: a scope's own parameters take the ids after its
/// parent's, and a parameter a local class captures from an enclosing declaration takes the next id
/// of the scope that first writes it. A member of a local class is a child scope, so a captured
/// parameter first written there is numbered for that member only.
#[derive(Clone, Debug, Default)]
pub(crate) struct TypeParameters {
    references: HashMap<String, TypeParameterRef>,
    admits_null: HashMap<String, DeclaredNullability>,
    captured: Rc<CapturedScope>,
}

/// One in-scope type parameter as a `Type` records it. kotlinc's serializer names a parameter the
/// declaration being written owns (`Type.type_parameter_name`, f9) and addresses an enclosing
/// declaration's by table id (`Type.type_parameter`, f7), never both.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum TypeParameterRef {
    /// Owned by an enclosing declaration, an inner class's outer class included: its joint id.
    Id(u64),
    /// Owned by the declaration being written, by its source name.
    Named(String),
    /// Captured by a local or anonymous class from an enclosing declaration: numbered on first
    /// use, and recorded by id alone, as kotlinc does.
    CapturedOnUse,
}

/// The captured parameters one declaration scope has numbered, after `first_index` ids that its
/// parent and its own parameters hold.
#[derive(Debug, Default)]
struct CapturedScope {
    parent: Option<Rc<CapturedScope>>,
    first_index: u64,
    interned: RefCell<Vec<String>>,
}

impl CapturedScope {
    fn find(&self, name: &str) -> Option<u64> {
        self.parent
            .as_ref()
            .and_then(|parent| parent.find(name))
            .or_else(|| {
                let interned = self.interned.borrow();
                let position = interned.iter().position(|interned| interned == name)?;
                Some(self.first_index + position as u64)
            })
    }

    fn intern(&self, name: &str) -> u64 {
        self.find(name).unwrap_or_else(|| {
            let mut interned = self.interned.borrow_mut();
            interned.push(name.to_owned());
            self.first_index + interned.len() as u64 - 1
        })
    }

    fn size(&self) -> u64 {
        self.first_index + self.interned.borrow().len() as u64
    }
}

impl TypeParameters {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// A classifier's scope: its `own_count` parameters hold ids `0..own_count`, and each of
    /// `captured` is numbered after them on first use.
    pub(crate) fn classifier(own_count: usize, captured: impl IntoIterator<Item = String>) -> Self {
        Self {
            references: captured
                .into_iter()
                .map(|name| (name, TypeParameterRef::CapturedOnUse))
                .collect(),
            admits_null: HashMap::default(),
            captured: Rc::new(CapturedScope {
                parent: None,
                first_index: own_count as u64,
                interned: RefCell::default(),
            }),
        }
    }

    /// A member declaration's scope within this one, and the first id of its `own_count` own
    /// parameters. Captured parameters it numbers itself come after those.
    pub(crate) fn member(&self, own_count: usize) -> (Self, u64) {
        let first_own = self.captured.size();
        let child = Self {
            references: self.references.clone(),
            admits_null: self.admits_null.clone(),
            captured: Rc::new(CapturedScope {
                parent: Some(Rc::clone(&self.captured)),
                first_index: first_own + own_count as u64,
                interned: RefCell::default(),
            }),
        };
        (child, first_own)
    }

    pub(crate) fn insert(&mut self, name: String, reference: TypeParameterRef) {
        self.admits_null.remove(&name);
        self.references.insert(name, reference);
    }

    pub(crate) fn insert_with_nullability(
        &mut self,
        name: String,
        reference: TypeParameterRef,
        admits_null: DeclaredNullability,
    ) {
        self.admits_null.insert(name.clone(), admits_null);
        self.references.insert(name, reference);
    }

    pub(crate) fn extend_named_with_nullability<'a>(
        &mut self,
        entries: impl IntoIterator<Item = (&'a str, &'a str, DeclaredNullability)>,
    ) {
        for (source, semantic, admits_null) in entries {
            let reference = TypeParameterRef::Named(source.to_owned());
            self.insert_with_nullability(source.to_owned(), reference.clone(), admits_null);
            self.insert_with_nullability(semantic.to_owned(), reference, admits_null);
        }
    }

    /// Whether the compact `TyParam` occurrence `name` with `bound` is the definitely-non-null
    /// form of its declaration's parameter: the declaration admits `null`, and the occurrence's
    /// bound is what tightening that declaration yields (`Any` for an unbounded parameter), not a
    /// class bound the declaration does not record.
    pub(crate) fn tightens_declared_parameter(&self, name: &str, bound: Ty) -> bool {
        match self.admits_null.get(name).copied() {
            Some(DeclaredNullability::Unbounded) => bound == Ty::obj("kotlin/Any"),
            Some(DeclaredNullability::NullableBound) => true,
            Some(DeclaredNullability::NonNull) | None => false,
        }
    }

    fn get(&self, name: &str) -> Option<&TypeParameterRef> {
        self.references.get(name)
    }
}

impl Extend<(String, TypeParameterRef)> for TypeParameters {
    fn extend<I: IntoIterator<Item = (String, TypeParameterRef)>>(&mut self, iter: I) {
        for (name, reference) in iter {
            self.insert(name, reference);
        }
    }
}

impl IntoIterator for TypeParameters {
    type Item = (String, TypeParameterRef);
    type IntoIter = std::collections::hash_map::IntoIter<String, TypeParameterRef>;

    fn into_iter(self) -> Self::IntoIter {
        self.references.into_iter()
    }
}

impl FromIterator<(String, TypeParameterRef)> for TypeParameters {
    fn from_iter<I: IntoIterator<Item = (String, TypeParameterRef)>>(iter: I) -> Self {
        let mut parameters = Self::new();
        parameters.extend(iter);
        parameters
    }
}

#[derive(Clone, Debug, Default)]
pub struct MetadataTypeParameter {
    pub name: String,
    pub reified: bool,
    pub variance: crate::types::TypeVariance,
    pub upper_bounds: Vec<Ty>,
    /// How source spelled each of `upper_bounds` — `<T : Cargo>` records the alias on the bound's
    /// `Type`. Parallel to `upper_bounds`; a short or empty vec leaves the rest unabbreviated.
    pub upper_bound_spellings: Vec<Spelled>,
}

/// What a declaration records about the nullability of one of its type parameters.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DeclaredNullability {
    /// A bound that excludes `null`.
    NonNull,
    /// No bound: the implicit `Any?`.
    Unbounded,
    /// Explicit bounds, all of which admit `null` (`T : CharSequence?`).
    NullableBound,
}

pub(crate) fn declared_nullability(bounds: &[Ty]) -> DeclaredNullability {
    if bounds.is_empty() {
        DeclaredNullability::Unbounded
    } else if bounds.iter().all(|bound| bound.upper_bound_admits_null()) {
        DeclaredNullability::NullableBound
    } else {
        DeclaredNullability::NonNull
    }
}

/// A parameter whose bounds the declaration does not record has no declaration evidence, so it
/// never licenses the compact flag.
pub(crate) fn declared_nullability_of_recorded(bounds: Option<&Vec<Ty>>) -> DeclaredNullability {
    bounds.map_or(DeclaredNullability::NonNull, |bounds| {
        declared_nullability(bounds)
    })
}

pub(crate) fn ir_declared_nullability(bounds: &[(Ty, bool)]) -> DeclaredNullability {
    let bounds: Vec<Ty> = bounds.iter().map(|(bound, _)| *bound).collect();
    declared_nullability(&bounds)
}

/// Whether `ty` encodes a definitely-non-null type-parameter occurrence whose compact `TyParam`
/// representation tightens a declaration parameter that admits `null`.
pub(crate) fn ty_contains_definitely_non_null(ty: Ty, type_parameters: &TypeParameters) -> bool {
    match ty.kind() {
        TyKind::DefinitelyNotNull(_) => true,
        TyKind::Nullable(inner) => {
            !matches!(inner.kind(), TyKind::TyParam(..))
                && ty_contains_definitely_non_null(inner, type_parameters)
        }
        TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner)
        | TyKind::RawProjection(inner) => ty_contains_definitely_non_null(inner, type_parameters),
        TyKind::TyParam(name, bound) => {
            !bound.upper_bound_admits_null()
                && type_parameters.tightens_declared_parameter(name.as_str(), bound)
        }
        TyKind::Obj(_, args) => args
            .iter()
            .any(|arg| ty_contains_definitely_non_null(*arg, type_parameters)),
        TyKind::Fun(sig) => {
            sig.params
                .iter()
                .any(|param| ty_contains_definitely_non_null(*param, type_parameters))
                || ty_contains_definitely_non_null(sig.ret, type_parameters)
        }
        TyKind::Intersection(parts) => parts
            .iter()
            .any(|part| ty_contains_definitely_non_null(*part, type_parameters)),
        _ => false,
    }
}

/// Encode a type whose source spelling cannot name a `typealias` — a synthesized member's
/// signature, a builtin classifier, a contract conclusion. Declared types reachable from source
/// must use [`encode_declared_type`] so an alias spelling becomes `Type.abbreviated_type`.
pub(crate) fn encode_type(
    strings: &mut StringTable<'_>,
    ty: Ty,
    type_parameters: &TypeParameters,
) -> Result<Pb, TypeEncodeError> {
    encode_type_with_parameter(
        strings,
        ty,
        Spelled::NONE,
        type_parameters,
        None,
        Expansion::Expanded,
    )
}

/// Encode a DECLARED type together with how source spelled it, so a `typealias` at any node of the
/// tree is recorded as `Type.abbreviated_type` (field 13) next to its expanded classifier.
pub(crate) fn encode_declared_type(
    strings: &mut StringTable<'_>,
    ty: Ty,
    spelled: &Spelled,
    type_parameters: &TypeParameters,
) -> Result<Pb, TypeEncodeError> {
    encode_type_with_parameter(
        strings,
        ty,
        spelled,
        type_parameters,
        None,
        Expansion::Expanded,
    )
}

/// Encode a type AS SOURCE WROTE IT: every node that named a `typealias` becomes a bare
/// `Type.type_alias_name` reference instead of its expanded classifier, recursively, and no node
/// carries an `abbreviated_type` (there is nothing to abbreviate — the whole tree is the spelling).
///
/// This is `TypeAlias.underlying_type` (field 4). kotlinc writes the alias's right-hand side there
/// exactly as written and its fully expanded form in `expanded_type` (field 6), so
/// `typealias CargoBox = PBox<Cargo, Cargo>` records `PBox<Cargo, Cargo>` in f4 — argument nodes
/// included — and `PBox<Payload, Payload>` with per-argument abbreviations in f6.
pub(crate) fn encode_spelled_type(
    strings: &mut StringTable<'_>,
    ty: Ty,
    spelled: &Spelled,
    type_parameters: &TypeParameters,
) -> Result<Pb, TypeEncodeError> {
    encode_type_with_parameter(
        strings,
        ty,
        spelled,
        type_parameters,
        None,
        Expansion::AsSpelled,
    )
}

/// Which of the two forms of a declared type an encode call is producing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Expansion {
    /// The expanded classifier, with any `typealias` spelling recorded alongside as
    /// `Type.abbreviated_type`. Every declared type in a signature takes this form.
    Expanded,
    /// The spelling itself: aliases stay alias references and nothing is abbreviated. Only
    /// `TypeAlias.underlying_type` takes this form.
    AsSpelled,
}

/// A Java raw occurrence, as kotlinc's JVM serializer writes a raw type: the flexible interval
/// from each formal's erasure (`Box<CharSequence!>`) up to the all-star application of the
/// provider's upper face `upper_bound` (`Box<*>?`), both faces marked with `JvmProtoBuf.is_raw`
/// (field 101).
/// `faces` is the nullability of the lower and upper face: an unannotated occurrence's upper face
/// only, both for `@Nullable`, neither for `@NotNull`.
fn encode_raw_type(
    strings: &mut StringTable<'_>,
    (owner, arguments): (TypeName, &[Ty]),
    (lower_nullable, upper_nullable): (bool, bool),
    upper_bound: Option<Ty>,
    type_parameters: &TypeParameters,
    expansion: Expansion,
) -> Result<Pb, TypeEncodeError> {
    let erasures = arguments
        .iter()
        .map(|argument| argument.raw_binding_read())
        .collect::<Vec<_>>();
    let nullability = |nullable: bool, ty: Ty| if nullable { Ty::nullable(ty) } else { ty };
    let mut message = encode_type_with_parameter(
        strings,
        nullability(lower_nullable, Ty::obj_args_name(owner, &erasures)),
        Spelled::NONE,
        type_parameters,
        None,
        expansion,
    )?;
    let upper_owner = upper_bound.and_then(Ty::obj_internal).unwrap_or(owner);
    let stars = vec![Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any"))); arguments.len()];
    let mut upper = encode_type_with_parameter(
        strings,
        nullability(upper_nullable, Ty::obj_args_name(upper_owner, &stars)),
        Spelled::NONE,
        type_parameters,
        None,
        expansion,
    )?;
    upper.field_varint(JVM_TYPE_IS_RAW, 1);
    message.field_varint(JVM_TYPE_IS_RAW, 1);
    let capability = strings.local("kotlin.jvm.PlatformType");
    message.field_varint(4, capability as u64);
    strings.put_type(&mut message, 5, 8, &upper); // Type.flexible_upper_bound(_id) = 5 / 8
    Ok(message)
}

/// `JvmProtoBuf.is_raw`, the JVM extension of `Type` marking both faces of a raw type.
const JVM_TYPE_IS_RAW: u32 = 101;

pub(crate) fn encode_indexed_type_parameter(
    strings: &mut StringTable<'_>,
    ty: Ty,
    index: u32,
) -> Result<Pb, TypeEncodeError> {
    encode_type_with_parameter(
        strings,
        ty,
        Spelled::NONE,
        &TypeParameters::new(),
        Some(index as u64),
        Expansion::Expanded,
    )
}

fn encode_type_with_parameter(
    strings: &mut StringTable<'_>,
    ty: Ty,
    spelled: &Spelled,
    type_parameters: &TypeParameters,
    forced_parameter: Option<u64>,
    expansion: Expansion,
) -> Result<Pb, TypeEncodeError> {
    // As-spelled, an aliased node IS the alias reference — its expanded classifier never appears.
    if expansion == Expansion::AsSpelled && spelled.alias.is_some() {
        if let Some(reference) = encode_alias_reference(
            strings,
            spelled,
            ty.is_nullable(),
            type_parameters,
            // `underlying_type` is the spelling all the way down.
            Expansion::AsSpelled,
        )? {
            return Ok(reference);
        }
    }
    // Only a platform interval's upper face admits null on its own; a Java collection's `(Mutable)`
    // interval is flexible in its mutability alone, with both faces as nullable as the occurrence.
    let (nullable, flexible, mutability_only, base) = match ty.kind() {
        TyKind::Nullable(inner) => match inner.kind() {
            TyKind::MutabilityFlexible(inner) => (true, true, true, inner),
            _ => (true, false, false, inner),
        },
        TyKind::PlatformNullable(inner) => (false, true, false, inner),
        TyKind::MutabilityFlexible(inner) => (false, true, true, inner),
        _ => (false, spelled.flexible_upper_bound.is_some(), false, ty),
    };
    if let (TyKind::Obj(owner, arguments), true) = (base.kind(), base.is_raw_application()) {
        let upper_bound = if mutability_only {
            spelled.mutability_upper_bound
        } else {
            spelled.flexible_upper_bound
        };
        return encode_raw_type(
            strings,
            (owner, &arguments),
            (nullable, nullable || (flexible && !mutability_only)),
            upper_bound,
            type_parameters,
            expansion,
        );
    }
    if flexible {
        // A provider has already normalized the exact upper face. Encode the lower first, then the
        // upper, and intern the capability last, matching kotlinc's string-table visitation order.
        // Occurrence-level flexibility may live only in the declaration spelling sidecar: the
        // shared semantic type deliberately keeps a selected Kotlin argument rigid. Clear the mark
        // while encoding each face so it describes this node once rather than recursing.
        let mut face = spelled.clone();
        face.flexible_upper_bound = None;
        face.mutability_upper_bound = None;
        let faces = |face: Ty| if nullable { Ty::nullable(face) } else { face };
        let mut message = encode_type_with_parameter(
            strings,
            faces(base),
            &face,
            type_parameters,
            forced_parameter,
            expansion,
        )?;
        let upper = if mutability_only {
            faces(spelled.mutability_upper_bound.unwrap_or(base))
        } else {
            Ty::nullable(spelled.flexible_upper_bound.unwrap_or(base))
        };
        let upper = encode_type_with_parameter(
            strings,
            upper,
            &face,
            type_parameters,
            forced_parameter,
            expansion,
        )?;
        let capability = strings.local("kotlin.jvm.PlatformType");
        message.field_varint(4, capability as u64);
        strings.put_type(&mut message, 5, 8, &upper); // Type.flexible_upper_bound(_id) = 5 / 8
        return Ok(message);
    }
    let mut message = Pb::new();
    if let Some(index) = forced_parameter {
        if nullable {
            message.field_varint(3, 1);
        }
        message.field_varint(7, index);
        return Ok(message);
    }

    match base.kind() {
        // The engine turns an undetermined declaration into a decline before anything is written,
        // so a pending type here is a broken invariant rather than a shape to encode.
        TyKind::Pending | TyKind::Var(..) | TyKind::Captured(..) => {
            return Err(TypeEncodeError::NotDetermined)
        }
        TyKind::DefinitelyNotNull(inner) => {
            let mut intersection = spelled.clone();
            intersection.definitely_non_null = true;
            return encode_type_with_parameter(
                strings,
                inner,
                &intersection,
                type_parameters,
                forced_parameter,
                expansion,
            );
        }
        TyKind::TyParam(name, bound) => {
            let reference = type_parameters.get(name.as_str()).ok_or_else(|| {
                TypeEncodeError::MissingTypeParameter(name.to_owned().to_string())
            })?;
            if nullable {
                message.field_varint(3, 1);
            }
            let compact_definitely_non_null = !nullable
                && !bound.upper_bound_admits_null()
                && type_parameters.tightens_declared_parameter(name.as_str(), bound);
            if spelled.definitely_non_null || compact_definitely_non_null {
                message.field_varint(1, 2); // Type.flags: DEFINITELY_NOT_NULL_TYPE
            }
            match reference {
                TypeParameterRef::Id(id) => message.field_varint(7, *id),
                TypeParameterRef::CapturedOnUse => {
                    message.field_varint(7, type_parameters.captured.intern(name.as_str()));
                }
                TypeParameterRef::Named(source_name) => {
                    message.field_varint(9, strings.local(source_name) as u64);
                }
            }
            let annotations = type_annotations(strings, spelled);
            add_type_annotations(&mut message, strings, annotations);
        }
        TyKind::Obj(classifier_name, arguments) => {
            // kotlinc interns the enclosing classifier before recursively interning its arguments,
            // even though protobuf field order writes `argument` before `class_name`.
            let classifier = strings.class_id(classifier_name);
            let application = strings.classifier_application(classifier_name)?;
            let (own_arguments, inner) = match application {
                ClassifierApplication::Direct => (arguments.len(), None),
                ClassifierApplication::Inner(inner) => (inner.own_arguments, Some(inner)),
                ClassifierApplication::InnerOfLocal { own_arguments } => (own_arguments, None),
                ClassifierApplication::LexicalCapture {
                    own_arguments,
                    captured_arguments,
                } => {
                    if arguments.len() != own_arguments + captured_arguments {
                        return Err(TypeEncodeError::LexicalClassifierArity {
                            classifier: classifier_name,
                            arguments: arguments.len(),
                            own: own_arguments,
                            captured: captured_arguments,
                        });
                    }
                    (own_arguments, None)
                }
            };
            if own_arguments > arguments.len() {
                return Err(TypeEncodeError::InnerClassifierArity {
                    classifier: classifier_name,
                    arguments: arguments.len(),
                    own: own_arguments,
                });
            }
            let (own, outer_arguments) = arguments.split_at(own_arguments);
            encode_arguments(
                &mut message,
                strings,
                own,
                spelled,
                type_parameters,
                expansion,
            )?;
            // The semantic and spelling trees use the same flattened order: this classifier's
            // arguments first, then each enclosing inner classifier's. The recursive outer node
            // owns the spelling tail so aliases, type-use annotations and definitely-non-null
            // flags stay attached to the captured outer arguments.
            let outer_spelling = Spelled {
                args: spelled.args.iter().skip(own_arguments).cloned().collect(),
                ..Spelled::default()
            };
            let outer = inner
                .map(|inner| {
                    encode_type_with_parameter(
                        strings,
                        Ty::obj_args_name(inner.outer, outer_arguments),
                        &outer_spelling,
                        type_parameters,
                        None,
                        expansion,
                    )
                })
                .transpose()?;
            if nullable {
                message.field_varint(3, 1);
            }
            message.field_varint(6, classifier as u64);
            if let Some(outer) = &outer {
                strings.put_type(&mut message, 10, 11, outer); // Type.outer_type(_id) = 10 / 11
            }
            let annotations = type_annotations(strings, spelled);
            if expansion == Expansion::Expanded {
                encode_abbreviation(&mut message, strings, spelled, nullable, type_parameters)?;
            }
            add_type_annotations(&mut message, strings, annotations);
        }
        TyKind::Unit => {
            encode_classifier(&mut message, strings, "kotlin/Unit", nullable);
            let annotations = type_annotations(strings, spelled);
            encode_abbreviation(&mut message, strings, spelled, nullable, type_parameters)?;
            add_type_annotations(&mut message, strings, annotations);
        }
        TyKind::Nothing => {
            encode_classifier(&mut message, strings, "kotlin/Nothing", nullable);
            let annotations = type_annotations(strings, spelled);
            encode_abbreviation(&mut message, strings, spelled, nullable, type_parameters)?;
            add_type_annotations(&mut message, strings, annotations);
        }
        TyKind::Fun(signature) => {
            let arity = signature.params.len() + usize::from(signature.suspend);
            // Kotlin metadata has synthesized `kotlin.Function$arity` classifiers beyond the 23
            // numbered JVM interfaces. The JVM representation becomes `FunctionN`, but metadata
            // must retain the complete source-level function shape and arity.
            let classifier = crate::types::type_name(&format!("kotlin/Function{arity}"));
            let classifier = strings.class_id(classifier);
            let mut arguments = signature.params.clone();
            if signature.suspend {
                arguments.push(Ty::obj_args(
                    "kotlin/coroutines/Continuation",
                    &[signature.ret],
                ));
                arguments.push(Ty::nullable(Ty::obj("kotlin/Any")));
            } else {
                arguments.push(signature.ret);
            }
            // A function type's metadata arguments are SYNTHESIZED (`params… + ret`, or the CPS
            // `Continuation`/`Any?` pair for a suspend one). `spelling_of_ref` lays an arrow type's
            // component spellings out in that same order, so they zip positionally; a spelling that
            // came from a NAMED alias has no argument list and contributes nothing here, which is
            // right — its arguments belong to the abbreviation, not to the expansion.
            encode_arguments(
                &mut message,
                strings,
                &arguments,
                spelled,
                type_parameters,
                expansion,
            )?;
            if nullable {
                message.field_varint(3, 1);
            }
            message.field_varint(6, classifier as u64);
            let mut annotations = type_annotations(strings, spelled);
            // kotlinc interns every annotation of the node before its abbreviation, the function
            // type's own ones included.
            if signature.has_receiver {
                annotations.push(extension_function_annotation(strings));
            }
            if signature.context_count > 0 {
                annotations.push(context_function_annotation(
                    strings,
                    signature.context_count,
                ));
            }
            if expansion == Expansion::Expanded {
                encode_abbreviation(&mut message, strings, spelled, nullable, type_parameters)?;
            }
            add_type_annotations(&mut message, strings, annotations);
            if signature.suspend {
                message.field_varint(1, 1); // Type.flags: SUSPEND_TYPE
            }
        }
        TyKind::Intersection(parts) => {
            let semantic = if nullable {
                Ty::nullable(Ty::from(TyKind::Intersection(parts)))
            } else {
                Ty::from(TyKind::Intersection(parts))
            };
            let approximated = strings
                .intersection_approximation
                .and_then(|approximate| approximate(semantic))
                .ok_or(TypeEncodeError::MissingIntersectionApproximation(semantic))?;
            return encode_type_with_parameter(
                strings,
                approximated,
                spelled,
                type_parameters,
                forced_parameter,
                expansion,
            );
        }
        TyKind::Null
        | TyKind::Error
        | TyKind::Nullable(_)
        | TyKind::PlatformNullable(_)
        | TyKind::MutabilityFlexible(_)
        | TyKind::InProjection(_)
        | TyKind::OutProjection(_)
        | TyKind::StarProjection(_)
        | TyKind::RawProjection(_) => return Err(TypeEncodeError::NonMetadataType(ty)),
    }
    Ok(message)
}

fn encode_classifier(
    message: &mut Pb,
    strings: &mut StringTable<'_>,
    classifier: &str,
    nullable: bool,
) {
    if nullable {
        message.field_varint(3, 1);
    }
    let index = PREDEFINED_STRINGS
        .iter()
        .position(|candidate| *candidate == classifier)
        .expect("canonical Kotlin metadata classifier must be predefined");
    message.field_varint(6, strings.builtin(index) as u64);
}

fn encode_arguments(
    message: &mut Pb,
    strings: &mut StringTable<'_>,
    arguments: &[Ty],
    spelled: &Spelled,
    type_parameters: &TypeParameters,
    expansion: Expansion,
) -> Result<(), TypeEncodeError> {
    for (index, argument) in arguments.iter().enumerate() {
        if argument.is_star_projection() {
            let mut encoded_argument = Pb::new();
            // Type.Argument.Projection.STAR. A star has no nested Type message: its bound is a
            // frontend semantic read fact, not part of the Kotlin metadata wire representation.
            encoded_argument.field_varint(1, 3);
            message.repeated_message(2, &encoded_argument);
            continue;
        }
        let (projection, argument) = match argument.kind() {
            TyKind::InProjection(inner) => (Some(0), inner),
            TyKind::OutProjection(inner) => (Some(1), inner),
            _ => (None, *argument),
        };
        let mut encoded_argument = Pb::new();
        if let Some(projection) = projection {
            encoded_argument.field_varint(1, projection);
        }
        // A use-site projection wraps the argument; the abbreviation belongs to the type INSIDE it
        // (`List<out Cargo>` records `Argument{projection, type={Payload, abbreviated=Cargo}}`).
        let argument = encode_type_with_parameter(
            strings,
            argument,
            spelled.arg(index),
            type_parameters,
            None,
            expansion,
        )?;
        // Argument.type(_id) = 2 / 3
        strings.put_type(&mut encoded_argument, 2, 3, &argument);
        message.repeated_message(2, &encoded_argument);
    }
    Ok(())
}

/// A `Type` that names a `typealias` DIRECTLY through `Type.type_alias_name` (field 12) with no
/// `class_name` — the shape of both `Type.abbreviated_type`'s payload and a
/// `TypeAlias.underlying_type` whose right-hand side spells another alias.
///
/// Its arguments are the AS-SPELLED ones, which is why they come from `alias_args` rather than
/// from any expanded `Ty`. Returns `None` when nothing was spelled as an alias here.
pub(crate) fn encode_alias_reference(
    strings: &mut StringTable<'_>,
    spelled: &Spelled,
    nullable: bool,
    type_parameters: &TypeParameters,
    arguments: Expansion,
) -> Result<Option<Pb>, TypeEncodeError> {
    let Some(alias) = spelled.alias else {
        return Ok(None);
    };
    // Like every other `Type`, the classifier reference interns BEFORE its arguments — the rule
    // that keeps `d2` in kotlinc's order.
    let alias_id = strings.alias_class_id(alias)?;
    let mut message = Pb::new();
    for (ty, argument_spelling) in &spelled.alias_args {
        if ty.is_star_projection() {
            let mut encoded_argument = Pb::new();
            encoded_argument.field_varint(1, 3);
            message.repeated_message(2, &encoded_argument);
            continue;
        }
        let (projection, ty) = match ty.kind() {
            TyKind::InProjection(inner) => (Some(0), inner),
            TyKind::OutProjection(inner) => (Some(1), inner),
            _ => (None, *ty),
        };
        let mut encoded_argument = Pb::new();
        if let Some(projection) = projection {
            encoded_argument.field_varint(1, projection);
        }
        let argument = encode_type_with_parameter(
            strings,
            ty,
            argument_spelling,
            type_parameters,
            None,
            arguments,
        )?;
        // Argument.type(_id) = 2 / 3
        strings.put_type(&mut encoded_argument, 2, 3, &argument);
        message.repeated_message(2, &encoded_argument);
    }
    if nullable {
        message.field_varint(3, 1);
    }
    message.field_varint(12, alias_id as u64); // Type.type_alias_name = 12
                                               // The reference records only what this occurrence wrote, never what the alias's own right-hand
                                               // side applies to its expansion.
    for annotation in &spelled.annotations {
        let annotation = encode_type_annotation(strings, annotation.checked());
        message.field_message(strings.type_annotation_field(), &annotation);
    }
    Ok(Some(message))
}

/// Append `Type.abbreviated_type` (field 13) when source spelled a `typealias` at this node.
///
/// The abbreviated `Type` is a full message in its own right: it repeats the node's `nullable` flag
/// (a declared `Cargo?` is nullable on BOTH forms) unless the alias's own expansion supplied it
/// (`MaybeNames` for `typealias MaybeNames = Names?`), carries the alias's AS-SPELLED arguments — a
/// different arity from the expanded type's — and names the alias through `Type.type_alias_name`
/// (field 12) INSTEAD of `class_name`. Like every other `Type`, its classifier reference interns
/// before its arguments, which is what keeps `d2` in kotlinc's order.
fn encode_abbreviation(
    message: &mut Pb,
    strings: &mut StringTable<'_>,
    spelled: &Spelled,
    nullable: bool,
    type_parameters: &TypeParameters,
) -> Result<(), TypeEncodeError> {
    // An ABBREVIATION's own arguments are EXPANDED, each carrying its own abbreviation:
    // `Boxed<Cargo>` writes `abbreviated_type = {argument={Payload, abbreviated={Cargo}}, Boxed}`,
    // NOT a bare `Cargo` reference. This is the one place the two alias-reference forms differ, and
    // it is read off kotlinc 2.4.10 rather than inferred.
    let nullable = nullable && !spelled.alias_absorbs_nullability;
    let Some(abbreviated) = encode_alias_reference(
        strings,
        spelled,
        nullable,
        type_parameters,
        Expansion::Expanded,
    )?
    else {
        return Ok(());
    };
    strings.put_type(message, 13, 14, &abbreviated); // Type.abbreviated_type(_id) = 13 / 14
    Ok(())
}

/// Append the source annotations `@Metadata` records on this (expanded) type occurrence as
/// `Type.annotation` (extension field 100): those an alias named here applies to its expansion,
/// then the occurrence's own, each in source order, then the `@ParameterName` of a named
/// function-type parameter. See [`Spelled::expansion_annotations`].
///
/// kotlinc interns these annotations BEFORE the node's abbreviation even though `abbreviated_type`
/// (f13) is written ahead of them, so callers build the messages first with [`type_annotations`].
fn add_type_annotations(message: &mut Pb, strings: &StringTable<'_>, annotations: Vec<Pb>) {
    for annotation in &annotations {
        message.field_message(strings.type_annotation_field(), annotation);
    }
}

/// The `Type.annotation` messages of one occurrence, interning their strings now.
fn type_annotations(strings: &mut StringTable<'_>, spelled: &Spelled) -> Vec<Pb> {
    let inherited = spelled.expansion_annotations.iter();
    let mut annotations = inherited
        .chain(&spelled.annotations)
        .map(|annotation| encode_type_annotation(strings, annotation.checked()))
        .collect::<Vec<_>>();
    if let Some(name) = spelled.parameter_name.as_deref() {
        annotations.push(parameter_name_annotation(strings, name));
    }
    if spelled.enhanced_nullability {
        annotations.push(enhanced_nullability_annotation(strings));
    }
    annotations
}

fn enhanced_nullability_annotation(strings: &mut StringTable<'_>) -> Pb {
    let annotation_id = strings.class_id(crate::types::type_name(
        "kotlin/jvm/internal/EnhancedNullability",
    ));
    let mut annotation = Pb::new();
    annotation.field_varint(1, annotation_id as u64);
    annotation
}

/// A type-use annotation application as a metadata `Annotation` message, with its argument values.
fn encode_type_annotation(
    strings: &mut StringTable<'_>,
    annotation: &crate::types::ResolvedAnnotation,
) -> Pb {
    crate::metadata::builder::annotation_pb(
        strings,
        &crate::ir::AppliedAnnotation::from(annotation),
    )
}

/// `@ParameterName(name = "…")` on a named function-type parameter's type.
fn parameter_name_annotation(strings: &mut StringTable<'_>, name: &str) -> Pb {
    let annotation_id = strings.class_id(crate::types::type_name("kotlin/ParameterName"));
    let argument_name = strings.local("name");
    let mut value = Pb::new();
    value.field_varint(1, 8); // Annotation.Argument.Value.Type.STRING
    value.field_varint(5, strings.local(name) as u64); // string_value
    let mut argument = Pb::new();
    argument.field_varint(1, argument_name as u64);
    argument.field_message(2, &value);
    let mut annotation = Pb::new();
    annotation.field_varint(1, annotation_id as u64);
    annotation.field_message(2, &argument);
    annotation
}

fn extension_function_annotation(strings: &mut StringTable<'_>) -> Pb {
    let annotation_id = strings.class_id(crate::types::type_name("kotlin/ExtensionFunctionType"));
    let mut annotation = Pb::new();
    annotation.field_varint(1, annotation_id as u64);
    annotation
}

/// `@ContextFunctionTypeParams(count = N)` on a context function type. The count is the number of
/// leading context parameters; they stay ordinary type arguments of `FunctionN`.
fn context_function_annotation(strings: &mut StringTable<'_>, count: usize) -> Pb {
    let annotation_id =
        strings.class_id(crate::types::type_name("kotlin/ContextFunctionTypeParams"));
    let mut value = Pb::new();
    value.field_varint(1, 3); // Annotation.Argument.Value.Type.INT
    value.field_varint(
        2,
        zigzag_i64(i64::try_from(count).expect("context count fits")),
    );
    let mut argument = Pb::new();
    argument.field_varint(1, strings.local("count") as u64);
    argument.field_message(2, &value);
    let mut annotation = Pb::new();
    annotation.field_varint(1, annotation_id as u64);
    annotation.field_message(2, &argument);
    annotation
}

fn zigzag_i64(value: i64) -> u64 {
    ((value as u64) << 1) ^ ((value >> 63) as u64)
}

pub(crate) fn encode_metadata_type_parameter(
    strings: &mut StringTable<'_>,
    index: usize,
    parameter: &MetadataTypeParameter,
    type_parameters: &TypeParameters,
) -> Result<Pb, TypeEncodeError> {
    let mut message = Pb::new();
    message.field_varint(1, index as u64);
    message.field_varint(2, strings.local(&parameter.name) as u64);
    if parameter.reified {
        message.field_varint(3, 1);
    }
    match parameter.variance {
        crate::types::TypeVariance::In => message.field_varint(4, 0),
        crate::types::TypeVariance::Out => message.field_varint(4, 1),
        crate::types::TypeVariance::Invariant => {}
    }
    let mut bound_ids = Vec::new();
    for (index, bound) in parameter.upper_bounds.iter().enumerate() {
        let spelled = parameter
            .upper_bound_spellings
            .get(index)
            .unwrap_or(Spelled::NONE);
        let bound = encode_declared_type(strings, *bound, spelled, type_parameters)?;
        match strings.type_id(&bound) {
            Some(id) => bound_ids.push(u64::from(id)),
            None => message.field_message(5, &bound), // TypeParameter.upper_bound = 5
        }
    }
    // TypeParameter.upper_bound_id = 6, packed.
    message.field_packed_varints(6, &bound_ids);
    Ok(message)
}

pub(crate) fn encode_type_parameter(
    strings: &mut StringTable<'_>,
    index: usize,
    name: &str,
    reified: bool,
) -> Pb {
    encode_metadata_type_parameter(
        strings,
        index,
        &MetadataTypeParameter {
            name: name.to_owned(),
            reified,
            variance: crate::types::TypeVariance::Invariant,
            upper_bounds: Vec::new(),
            upper_bound_spellings: Vec::new(),
        },
        &TypeParameters::new(),
    )
    .expect("an unbounded type parameter is always metadata-encodable")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predefined_table_matches_decoder() {
        assert_eq!(PREDEFINED_STRINGS, crate::jvm::metadata::PREDEFINED_STRINGS);
    }

    #[test]
    fn one_encoder_preserves_nullability_generics_and_projections() {
        let mut strings = StringTable::default();
        let ty = Ty::nullable(Ty::obj_args(
            "sample/Box",
            &[Ty::in_projection(Ty::String), Ty::out_projection(Ty::Int)],
        ));
        let encoded = encode_type(&mut strings, ty, &TypeParameters::new()).unwrap();
        assert_eq!(
            encoded.as_bytes(),
            &[
                0x12, 0x06, 0x08, 0x00, 0x12, 0x02, 0x30, 0x01, // in String
                0x12, 0x06, 0x08, 0x01, 0x12, 0x02, 0x30, 0x02, // out Int
                0x18, 0x01, // nullable
                0x30, 0x00, // sample/Box (interned before its arguments)
            ]
        );
    }

    #[test]
    fn source_star_encodes_without_its_frontend_read_bound() {
        let mut strings = StringTable::default();
        let hidden_owner_parameter = Ty::ty_param("S", Ty::obj("kotlin/Any"));
        let ty = Ty::obj_args(
            "sample/Box",
            &[Ty::star_projection(Ty::obj_args(
                "sample/Box",
                &[hidden_owner_parameter],
            ))],
        );

        let encoded = encode_type(&mut strings, ty, &TypeParameters::new()).unwrap();
        assert_eq!(
            encoded.as_bytes(),
            &[
                0x12, 0x02, 0x08, 0x03, // STAR, deliberately with no nested Type message
                0x30, 0x00, // sample/Box
            ]
        );
    }

    #[test]
    fn unresolved_type_parameter_is_an_error() {
        let mut strings = StringTable::default();
        let result = encode_type(
            &mut strings,
            Ty::ty_param("T", Ty::obj("kotlin/Any")),
            &TypeParameters::new(),
        );
        let Err(error) = result else {
            panic!("an undeclared type parameter was encoded")
        };
        assert_eq!(error, TypeEncodeError::MissingTypeParameter("T".into()));
    }

    #[test]
    fn a_missing_checked_classifier_fact_is_an_error() {
        let missing = |classifier| Err(classifier);
        let mut strings = StringTable::with_local_classifiers(
            &Default::default(),
            &Default::default(),
            &Default::default(),
            None,
            &missing,
        );
        let classifier = crate::types::type_name("sample/Missing");

        let Err(error) = encode_type(
            &mut strings,
            Ty::obj_args_name(classifier, &[Ty::String]),
            &TypeParameters::new(),
        ) else {
            panic!("a type without checked classifier facts was encoded")
        };
        assert_eq!(error, TypeEncodeError::MissingClassifier(classifier));
    }

    #[test]
    fn an_inner_application_cannot_omit_its_own_arguments() {
        let outer = crate::types::type_name("sample/Outer");
        let inner = outer.nested_child("Inner");
        let lookup = |classifier| {
            (classifier == inner)
                .then_some(ClassifierApplication::Inner(InnerClassifier {
                    outer,
                    own_arguments: 2,
                }))
                .ok_or(classifier)
        };
        let mut strings = StringTable::with_local_classifiers(
            &Default::default(),
            &Default::default(),
            &Default::default(),
            None,
            &lookup,
        );

        let Err(error) = encode_type(
            &mut strings,
            Ty::obj_args_name(inner, &[Ty::String]),
            &TypeParameters::new(),
        ) else {
            panic!("an inner type without its own arguments was encoded")
        };
        assert_eq!(
            error,
            TypeEncodeError::InnerClassifierArity {
                classifier: inner,
                arguments: 1,
                own: 2,
            }
        );
    }

    #[test]
    fn a_local_application_encodes_own_arguments_and_omits_lexical_captures() {
        let classifier = crate::types::type_name("sample/Holder");
        let lookup = |name| {
            Ok(if name == classifier {
                ClassifierApplication::LexicalCapture {
                    own_arguments: 1,
                    captured_arguments: 1,
                }
            } else {
                ClassifierApplication::Direct
            })
        };
        let mut strings = StringTable::with_local_classifiers(
            &Default::default(),
            &Default::default(),
            &Default::default(),
            None,
            &lookup,
        );
        let encoded = encode_type(
            &mut strings,
            Ty::obj_args_name(classifier, &[Ty::Int, Ty::String]),
            &TypeParameters::new(),
        )
        .unwrap();
        let mut own_only = StringTable::default();
        let expected = encode_type(
            &mut own_only,
            Ty::obj_args_name(classifier, &[Ty::Int]),
            &TypeParameters::new(),
        )
        .unwrap();

        assert_eq!(encoded.as_bytes(), expected.as_bytes());
    }

    #[test]
    fn a_klib_fragment_keeps_lexical_captures_in_the_semantic_application() {
        let classifier = crate::types::type_name("sample/Holder");
        let lookup = |name| {
            Ok(if name == classifier {
                ClassifierApplication::LexicalCapture {
                    own_arguments: 1,
                    captured_arguments: 1,
                }
            } else {
                ClassifierApplication::Direct
            })
        };
        let application = Ty::obj_args_name(classifier, &[Ty::Int, Ty::String]);
        let encode = |lookup: &dyn Fn(TypeName) -> Result<ClassifierApplication, TypeName>| {
            let mut strings = StringTable::klib(lookup);
            strings.open_type_table();
            let encoded = encode_type(&mut strings, application, &TypeParameters::new())
                .expect("the semantic application is metadata")
                .as_bytes()
                .to_vec();
            let table = strings
                .close_type_table()
                .map(|table| table.as_bytes().to_vec());
            (encoded, table)
        };

        assert_eq!(encode(&lookup), encode(&direct_classifier_application));
    }

    #[test]
    fn an_intersection_requires_an_explicit_declaration_approximation() {
        let intersection = Ty::intersection(&[
            Ty::obj_args("sample/Box", &[Ty::Int]),
            Ty::obj_args("sample/Box", &[Ty::String]),
        ]);
        let mut strings = StringTable::default();
        let Err(error) = encode_type(&mut strings, intersection, &TypeParameters::new()) else {
            panic!("an intersection without a declaration approximation was encoded")
        };
        assert_eq!(
            error,
            TypeEncodeError::MissingIntersectionApproximation(intersection)
        );
    }

    #[test]
    fn definitely_non_null_type_parameter_sets_the_metadata_type_flag() {
        let mut strings = StringTable::default();
        let parameters = TypeParameters::from_iter([("T".to_owned(), TypeParameterRef::Id(0))]);
        let encoded = encode_declared_type(
            &mut strings,
            Ty::ty_param("T", Ty::obj("kotlin/Any")),
            &Spelled {
                definitely_non_null: true,
                ..Spelled::default()
            },
            &parameters,
        )
        .unwrap();

        assert_eq!(encoded.as_bytes(), &[0x08, 0x02, 0x38, 0x00]);
    }

    #[test]
    fn platform_type_encodes_a_nullable_flexible_upper_bound() {
        let mut strings = StringTable::default();
        let lower = Ty::obj_args("kotlin/collections/MutableList", &[Ty::String]);
        let upper = Ty::obj_args("kotlin/collections/List", &[Ty::String]);
        let encoded = encode_declared_type(
            &mut strings,
            Ty::platform_nullable(lower),
            &Spelled {
                flexible_upper_bound: Some(upper),
                ..Spelled::default()
            },
            &TypeParameters::new(),
        )
        .unwrap();
        assert_eq!(
            strings.strings.last().map(String::as_str),
            Some("kotlin.jvm.PlatformType")
        );
        let capability = strings.names["kotlin.jvm.PlatformType"];
        let bytes = encoded.canonical().as_bytes().to_vec();
        assert_eq!(
            bytes[0], 0x12,
            "the lower bound's argument is encoded first"
        );
        let at = bytes
            .windows(2)
            .position(|pair| pair == [0x20, capability as u8])
            .expect("the flexibility capability is encoded");
        assert_eq!(
            bytes
                .windows(2)
                .filter(|pair| *pair == [0x20, capability as u8])
                .count(),
            1,
            "one flexible occurrence carries one capability"
        );
        assert_eq!(
            bytes[at + 2],
            0x2a,
            "the upper bound follows the capability"
        );
    }

    #[test]
    fn declaration_spelling_can_publish_flexibility_without_changing_semantic_type() {
        let mut strings = StringTable::default();
        let encoded = encode_declared_type(
            &mut strings,
            Ty::String,
            &Spelled {
                flexible_upper_bound: Some(Ty::String),
                ..Spelled::default()
            },
            &TypeParameters::new(),
        )
        .unwrap();

        let capability = strings.names["kotlin.jvm.PlatformType"];
        let canonical = encoded.canonical();
        let bytes = canonical.as_bytes();
        assert_eq!(
            bytes,
            &[0x20, 0x01, 0x2a, 0x04, 0x18, 0x01, 0x30, 0x00, 0x30, 0x00],
            "the sidecar emits one lower face, capability and nullable upper face"
        );
        assert_eq!(
            bytes
                .windows(2)
                .filter(|pair| *pair == [0x20, capability as u8])
                .count(),
            1,
            "the sidecar occurrence must carry exactly one platform capability"
        );
        assert!(
            bytes.contains(&0x2a),
            "the sidecar occurrence has an upper face"
        );
    }
}

#[derive(Debug, Eq, PartialEq)]
struct EncodedClassId {
    literal: String,
    descriptor_shortcut: bool,
}

/// Kotlin-metadata class id and whether `DESC_TO_CLASS_ID` can encode it losslessly.
///
/// Nesting is read from the interned identity relation. The JVM spelling alone is ambiguous:
/// `Owner$$serializer` cannot say whether the second `$` is another boundary or part of the nested
/// simple name. A descriptor shortcut is safe exactly when none of the actual path segments contains
/// a literal `$`; the metadata reader is then free to replace every JVM nesting separator with `.`.
fn class_id_of(classifier: TypeName) -> EncodedClassId {
    let mut nested = Vec::new();
    let mut outer = classifier;
    while let Some(owner) = outer.nested_owner() {
        nested.push(
            outer
                .nested_segment_within(owner)
                .expect("a recorded nested owner must own the classifier segment"),
        );
        outer = owner;
    }

    let mut descriptor_shortcut = true;
    let mut path = Some(outer);
    while let Some(segment) = path {
        descriptor_shortcut &= !segment.segment_ref().contains('$');
        path = segment.parent();
    }

    let mut literal = outer.render();
    for segment in nested.into_iter().rev() {
        descriptor_shortcut &= !segment.contains('$');
        literal.push('.');
        literal.push_str(segment);
    }
    EncodedClassId {
        literal,
        descriptor_shortcut,
    }
}

#[cfg(test)]
mod class_id_tests {
    use super::{class_id_of, predefined_index, PREDEFINED_STRINGS};
    use crate::types::type_name;

    /// The two nested builtins are predefined names, as kotlinc writes them: `Map.Entry` is the
    /// nested `Entry` of `Map`, and a top-level class merely spelled like it is not.
    #[test]
    fn nested_builtins_resolve_to_their_predefined_names() {
        let entry = type_name("kotlin/collections/Map").nested_child("Entry");
        let mutable_entry = type_name("kotlin/collections/MutableMap").nested_child("MutableEntry");
        assert_eq!(
            predefined_index(entry).map(|index| PREDEFINED_STRINGS[index]),
            Some("kotlin/collections/Map.Entry")
        );
        assert_eq!(
            predefined_index(mutable_entry).map(|index| PREDEFINED_STRINGS[index]),
            Some("kotlin/collections/MutableMap.MutableEntry")
        );
        assert_eq!(
            predefined_index(type_name("kotlin/collections/Map"))
                .map(|index| PREDEFINED_STRINGS[index]),
            Some("kotlin/collections/Map")
        );
        assert_eq!(
            predefined_index(type_name("kotlin/collections/Entry")),
            None
        );
        assert_eq!(
            predefined_index(type_name("pkg/Map").nested_child("Entry")),
            None
        );
    }

    /// A reader expands `DESC_TO_CLASS_ID` by replacing every `$`; the shortcut is only usable when
    /// that reproduces the class id. These are the cases on both sides of that line.
    #[test]
    fn a_nesting_separator_becomes_a_dot() {
        assert_eq!(class_id_of(type_name("Plain")).literal, "Plain");
        assert_eq!(class_id_of(type_name("pkg/Plain")).literal, "pkg/Plain");
        let outer = type_name("pkg/Outer");
        assert_eq!(
            class_id_of(outer.nested_child("Inner")).literal,
            "pkg/Outer.Inner"
        );
        assert_eq!(
            class_id_of(outer.nested_child("Inner").nested_child("Deep")).literal,
            "pkg/Outer.Inner.Deep"
        );
    }

    /// A simple name that itself begins with `$` — the serialization plugin's `$serializer` — keeps
    /// that `$` instead of turning it into a second separator.
    #[test]
    fn a_simple_name_may_begin_with_a_dollar() {
        let retention = type_name("Retention");
        assert_eq!(
            class_id_of(retention.nested_child("$serializer")).literal,
            "Retention.$serializer"
        );
        let nested = type_name("pkg/A").nested_child("B");
        assert_eq!(
            class_id_of(nested.nested_child("$serializer")).literal,
            "pkg/A.B.$serializer"
        );
    }

    /// The round-trip property the encoder decides on: the descriptor shortcut is usable exactly
    /// when replacing every `$` reproduces the class id.
    #[test]
    fn the_shortcut_is_taken_only_when_it_round_trips() {
        let outer = type_name("pkg/Outer");
        assert!(class_id_of(type_name("Plain")).descriptor_shortcut);
        assert!(class_id_of(outer.nested_child("Inner")).descriptor_shortcut);
        assert!(class_id_of(outer.nested_child("Inner").nested_child("Deep")).descriptor_shortcut);
        assert!(!class_id_of(outer.nested_child("$serializer")).descriptor_shortcut);
        assert!(
            !class_id_of(outer.nested_child("Inner").nested_child("$serializer"))
                .descriptor_shortcut
        );
    }
}
