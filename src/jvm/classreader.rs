//! Minimal JVM `.class` reader: parses the constant pool, this/super class, fields and methods to
//! recover **public signatures**. This is how krusty resolves Java/JDK dependencies — read the
//! callee's `.class`, learn its method descriptors — instead of hardcoding intrinsics (Phase 6,
//! "java supported"). It reads enough to drive interop, not the full attribute set.
//!
//! Also reads the `@kotlin.Metadata` annotation (RuntimeVisibleAnnotations) to extract the `d2`
//! string table, which contains type-alias targets used by `classpath.rs` for type resolution.

use crate::kt_string::KtString;
use crate::language_version::LanguageVersion;
use crate::libraries::AnnotationElementDefault;
use crate::types::{TypeName, TypeNameList};

mod field_annotations;
mod member_nullability_attributes;
mod method_annotations;

pub use field_annotations::{field_annotations, FieldAnnotations};

pub use method_annotations::{
    method_annotations, read_method_annotation_applications, MethodAnnotationTable,
    MethodAnnotations,
};

pub use super::JavaNullability;
use member_nullability_attributes::{
    read_nullability_pairs, read_parameter_nullability, read_type_use_nullability,
    TypeUseNullability,
};
pub use member_nullability_attributes::{
    ClassTypeNullability, FormalBoundQualifier, TypeArgumentQualifier, TypeArgumentQualifiers,
    TypePathStep,
};

pub const ACC_PUBLIC: u16 = 0x0001;
pub const ACC_PRIVATE: u16 = 0x0002;
pub const ACC_PROTECTED: u16 = 0x0004;
pub const ACC_STATIC: u16 = 0x0008;
pub const ACC_FINAL: u16 = 0x0010;
pub const ACC_BRIDGE: u16 = 0x0040;
pub const ACC_SYNTHETIC: u16 = 0x1000;
/// The final array parameter accepts Java vararg elements.
pub const ACC_VARARGS: u16 = 0x0080;
pub const ACC_ENUM: u16 = 0x4000;

#[derive(krusty_core::canonical::Canonical, Clone, Debug, PartialEq)]
pub struct MethodSig {
    pub access: u16,
    pub name: String,
    pub descriptor: String,
    /// The method's generic `Signature` attribute (JVM generics) if present, e.g. `listOf`'s
    /// `<T:Ljava/lang/Object;>([TT;)Ljava/util/List<TT;>;`. Carries the type parameters and how the
    /// parameter/return types use them — what the erased `descriptor` drops. `None` if non-generic.
    pub signature: Option<String>,
    /// JVM reference-parameter nullability in descriptor order.
    pub parameter_nullability: Vec<Option<JavaNullability>>,
    /// Raw `MethodParameters` names in descriptor order. An unnamed entry is `None`;
    /// an absent attribute is empty. The access flags are recorded separately.
    pub parameter_names: Vec<Option<String>>,
    /// The classes of each parameter's declaration annotations other than the nullability
    /// qualifiers, in descriptor order.
    pub parameter_annotations: Vec<Vec<crate::types::TypeName>>,
    /// Return nullability annotation. An absent annotation on a Java reference denotes `T!`.
    pub return_nullability: Option<JavaNullability>,
    /// Per descriptor parameter: a non-null qualifier read at kotlinc's `warn` level, which leaves
    /// the type flexible and only reports a nullable argument. Written by the qualifier pass.
    pub parameter_warns_on_null: Vec<bool>,
    /// A nullable qualifier on the result read at kotlinc's `warn` level: the type stays flexible
    /// and only a use that rejects `null` is reported. Written by the qualifier pass.
    pub return_warns_nullable: bool,
    /// The qualifiers on the types written inside the return and parameter types
    /// (`Pair<@Nullable T, String>`), in the same frames as the two fields above.
    pub type_argument_nullability: TypeArgumentQualifiers,
    /// `@kotlin.Deprecated(level = DeprecationLevel.HIDDEN)` on the declaration. A hidden
    /// callable exists only for binary compatibility: kotlinc removes it from overload
    /// resolution entirely, so it must never enter a candidate set.
    pub deprecated_hidden: bool,
    /// `@kotlin.DeprecatedSinceKotlin(hiddenSince)` decoded from this exact realization method.
    pub deprecated_hidden_since: Option<LanguageVersion>,
    /// The deprecation the declaration states: Kotlin's `@Deprecated`, or a Java method's
    /// `Deprecated` attribute.
    pub deprecation: Option<Box<crate::types::DeclaredDeprecation>>,
    /// For a Java `@interface` element: the declaration has an `AnnotationDefault`, so a use site
    /// may omit it. Always false for an ordinary method.
    pub has_annotation_default: bool,
    /// The classes of the annotations applied to this method (`RuntimeVisibleAnnotations` and
    /// `RuntimeInvisibleAnnotations`), other than nullability qualifiers.
    pub annotations: Box<[crate::types::TypeName]>,
    /// The same annotations as typed applications, each with the retention of the attribute that
    /// carried it (`RuntimeVisibleAnnotations` is runtime, `RuntimeInvisibleAnnotations` binary).
    pub annotation_applications: Box<
        [(
            crate::types::AnnotationRetention,
            crate::types::ResolvedAnnotation,
        )],
    >,
}

/// The declaration visibility JVM access flags state. No access flag is Java's package-private.
pub(crate) fn visibility_of_access(access: u16) -> crate::types::Visibility {
    use crate::types::Visibility;
    if access & ACC_PUBLIC != 0 {
        Visibility::Public
    } else if access & ACC_PROTECTED != 0 {
        Visibility::Protected
    } else if access & ACC_PRIVATE != 0 {
        Visibility::Private
    } else {
        Visibility::PackagePrivate
    }
}

impl MethodSig {
    /// Parameter nullability without the first `count` parameters (a constructor's synthetic
    /// enclosing instance and captured parameters).
    pub fn parameter_nullability_after(&self, count: usize) -> &[Option<JavaNullability>] {
        self.parameter_nullability.get(count..).unwrap_or_default()
    }
    pub fn parameter_warns_on_null_after(&self, count: usize) -> &[bool] {
        self.parameter_warns_on_null
            .get(count..)
            .unwrap_or_default()
    }
    pub fn type_argument_nullability_after(&self, count: usize) -> TypeArgumentQualifiers {
        self.type_argument_nullability.skipping_parameters(count)
    }
    /// The method's declaration visibility, from its access flags.
    pub fn visibility(&self) -> crate::types::Visibility {
        visibility_of_access(self.access)
    }
    pub fn is_public(&self) -> bool {
        self.access & ACC_PUBLIC != 0
    }
    /// A `protected` member (JVM `ACC_PROTECTED`) — reachable only from a subclass. Surfaced during the
    /// supertype member walk so a Kotlin subclass can call an inherited protected classpath member.
    pub fn is_protected(&self) -> bool {
        self.access & ACC_PROTECTED != 0
    }
    pub fn is_static(&self) -> bool {
        self.access & ACC_STATIC != 0
    }
    pub fn is_private(&self) -> bool {
        self.access & ACC_PRIVATE != 0
    }
    pub fn is_abstract(&self) -> bool {
        self.access & 0x0400 != 0
    }
    pub fn is_final(&self) -> bool {
        self.access & ACC_FINAL != 0
    }
    /// A compiler-generated method (`ACC_BRIDGE` or `ACC_SYNTHETIC`): javac's bridges and
    /// accessors are ABI, never source declarations.
    pub fn is_compiler_generated(&self) -> bool {
        self.access & (ACC_BRIDGE | ACC_SYNTHETIC) != 0
    }
    /// An `ACC_BRIDGE` method: a special bridge a subclass inherits (see `jvm::bridges`).
    pub fn is_bridge(&self) -> bool {
        self.access & ACC_BRIDGE != 0
    }
    pub fn is_vararg(&self) -> bool {
        self.access & ACC_VARARGS != 0
    }
}

#[derive(krusty_core::canonical::Canonical, Clone, Debug, PartialEq)]
pub struct FieldSig {
    pub access: u16,
    pub name: String,
    pub descriptor: String,
    /// The compile-time `ConstantValue` of a `static final` field, if present (e.g.
    /// `IntCompanionObject.MAX_VALUE` → `Int(2147483647)`). What kotlinc inlines at a use site.
    pub const_value: Option<ConstVal>,
    /// The field's generic `Signature` attribute (`TA;` for a type-parameter field), if present.
    pub signature: Option<String>,
    /// Declaration nullability annotation. An absent annotation on a Java reference denotes `T!`.
    pub nullability: Option<JavaNullability>,
    /// The qualifiers on the types written inside the field's type (`List<@Nullable String>`).
    pub type_argument_nullability: Vec<TypeArgumentQualifier>,
    /// The deprecation the declaration states: Kotlin's `@Deprecated`, or a Java field's
    /// `Deprecated` attribute.
    pub deprecation: Option<Box<crate::types::DeclaredDeprecation>>,
    /// A nullable qualifier on the field read at kotlinc's `warn` level. Written by the
    /// qualifier pass.
    pub warns_nullable: bool,
    /// The classes of the field's declaration annotations other than the nullability qualifiers.
    pub annotations: Box<[crate::types::TypeName]>,
}

impl FieldSig {
    pub fn is_private(&self) -> bool {
        self.access & ACC_PRIVATE != 0
    }
    pub fn is_public(&self) -> bool {
        self.access & ACC_PUBLIC != 0
    }
}

/// A field's compile-time constant value (from the `ConstantValue` attribute). Its `Debug` form
/// distinguishes every floating value, NaN payloads included.
#[derive(krusty_core::canonical::Canonical, Clone, PartialEq)]
pub enum ConstVal {
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    /// A JVM string constant is a UTF-16 code-unit sequence. Keeping [`KtString`] here is essential:
    /// `CONSTANT_Utf8` can encode an unpaired surrogate even though Rust `String` cannot.
    Str(KtString),
}

impl std::fmt::Debug for ConstVal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use crate::types::ExactFloat;
        match self {
            Self::Int(value) => f.debug_tuple("Int").field(value).finish(),
            Self::Long(value) => f.debug_tuple("Long").field(value).finish(),
            Self::Float(value) => f
                .debug_tuple("Float")
                .field(&ExactFloat::from(*value))
                .finish(),
            Self::Double(value) => f
                .debug_tuple("Double")
                .field(&ExactFloat::from(*value))
                .finish(),
            Self::Str(value) => f.debug_tuple("Str").field(value).finish(),
        }
    }
}

struct RawMember {
    access: u16,
    name: String,
    descriptor: String,
    attributes: MemberAttributes,
}

/// The attribute a Java source header stub writes on an annotation element whose `default` it
/// does not evaluate. It carries no value: the element declares a default, and none is known.
pub(crate) const UNEVALUATED_ANNOTATION_DEFAULT: &str = "krusty/UnevaluatedAnnotationDefault";

/// A declaration-site nullability annotation and the qualifier identity that stated it.
#[derive(Default)]
struct StatedNullability {
    value: Option<JavaNullability>,
    identity: Option<TypeName>,
}

#[derive(Default)]
struct MemberAttributes {
    signature: Option<String>,
    /// The default an annotation element declares, which lets a use site omit it: the method's
    /// `AnnotationDefault` value (JVMS 4.7.22), or a Java source header's unevaluated default.
    annotation_default: Option<AnnotationElementDefault>,
    const_value: Option<ConstVal>,
    parameter_nullability: Vec<Option<JavaNullability>>,
    /// The classes of each parameter's other declaration annotations.
    parameter_annotations: Vec<Vec<TypeName>>,
    /// The declaration annotation's identity, parallel to [`Self::parameter_nullability`], so a
    /// type-use copy of that same annotation can be told from a different qualifier.
    parameter_nullability_identity: Vec<Option<TypeName>>,
    declaration_nullability: StatedNullability,
    /// The qualifiers on the types written inside the member's result and parameter types.
    type_argument_nullability: TypeArgumentQualifiers,
    parameter_access: Vec<u16>,
    /// `MethodParameters` names in physical descriptor order; `None` for an unnamed entry.
    parameter_names: Vec<Option<String>>,
    deprecated_hidden: bool,
    type_use_nullability: TypeUseNullability,
    deprecated_hidden_since: Option<LanguageVersion>,
    deprecation: DeprecationAttributes,
    annotations: DeclaredAnnotations,
}

/// The annotations one declaration states: their classes, and their typed applications with the
/// retention of the attribute that carried them.
struct DeclaredAnnotations {
    identities: Vec<crate::types::TypeName>,
    applications: Vec<(
        crate::types::AnnotationRetention,
        crate::types::ResolvedAnnotation,
    )>,
    /// The retention of the attribute being read.
    retention: crate::types::AnnotationRetention,
}

impl Default for DeclaredAnnotations {
    fn default() -> Self {
        Self {
            identities: Vec::new(),
            applications: Vec::new(),
            retention: crate::types::AnnotationRetention::Default,
        }
    }
}

/// The deprecation facts one declaration's attributes carry: Kotlin's `@Deprecated` and
/// `@DeprecatedSinceKotlin` applications, and Java's `Deprecated` attribute or annotation.
#[derive(Default)]
struct DeprecationAttributes {
    annotations: Vec<crate::types::ResolvedAnnotation>,
    /// An explicit `@java.lang.Deprecated` annotation. Its effective message depends on whether
    /// the declaration is Kotlin- or Java-authored, so retain the raw annotation origin here.
    java_annotation: bool,
    /// The classfile `Deprecated` attribute. kotlinc emits this as a realization detail beside
    /// Kotlin's own `@Deprecated`, so by itself it applies only to Java declarations.
    java_attribute: bool,
}

impl DeprecationAttributes {
    /// Whether an application of `descriptor` states a deprecation, so it is kept typed.
    fn states_deprecation(descriptor: &str) -> bool {
        matches!(
            descriptor,
            "Lkotlin/Deprecated;" | "Lkotlin/DeprecatedSinceKotlin;" | "Ljava/lang/Deprecated;"
        )
    }

    fn note(&mut self, annotation: &crate::types::ResolvedAnnotation) {
        if annotation.annotation == crate::types::type_name("java/lang/Deprecated") {
            self.java_annotation = true;
        } else if annotation.annotation == crate::types::type_name("kotlin/Deprecated")
            || annotation.annotation == crate::types::type_name("kotlin/DeprecatedSinceKotlin")
        {
            self.annotations.push(annotation.clone());
        }
    }

    /// The deprecation stated, where `kotlin_class` says the owner carries `@Metadata`: kotlinc
    /// writes the `Deprecated` attribute beside its own `@Deprecated`, so the attribute deprecates
    /// only a Java declaration. An explicit Java annotation remains a deprecation on either origin,
    /// but kotlinc adds `Deprecated in Java` only for a Java declaration.
    fn declared(&self, kotlin_class: bool) -> Option<Box<crate::types::DeclaredDeprecation>> {
        if let Some(declared) = crate::types::DeclaredDeprecation::of_annotations(&self.annotations)
        {
            return Some(Box::new(declared));
        }
        if self.java_annotation {
            let declared = if kotlin_class {
                crate::types::DeclaredDeprecation::Kotlin {
                    deprecation: crate::types::Deprecation {
                        level: crate::types::DeprecationLevel::Warning,
                        message: None,
                    },
                    since: None,
                }
            } else {
                crate::types::DeclaredDeprecation::Java
            };
            return Some(Box::new(declared));
        }
        (self.java_attribute && !kotlin_class)
            .then_some(crate::types::DeclaredDeprecation::Java)
            .map(Box::new)
    }
}

#[derive(krusty_core::canonical::Canonical, Clone, Debug)]
pub struct ClassInfo {
    pub major: u16,
    /// class access flags (`ACC_PUBLIC`, …)
    pub access: u16,
    /// internal name, e.g. `java/lang/String`
    pub this_class: TypeName,
    pub super_class: Option<TypeName>,
    /// Directly-implemented interface internal names (e.g. `String` → `[java/lang/CharSequence, …]`).
    pub interfaces: TypeNameList,
    pub fields: Vec<FieldSig>,
    pub methods: Vec<MethodSig>,
    /// The class's `@kotlin.Metadata`, FULLY decoded at parse time — the packed `d1`/`d2` strings are
    /// not retained. [`crate::jvm::metadata::KotlinMeta::default`] (all-empty) for a plain Java class,
    /// so consumers read one model regardless of the class's source language.
    pub meta: crate::jvm::metadata::KotlinMeta,
    /// The class-level generic `Signature` attribute (JVM generics), e.g.
    /// `Lkotlin/ranges/IntProgression;Ljava/lang/Iterable<Ljava/lang/Integer;>;`. `None` if absent.
    pub signature: Option<String>,
    /// Nullability qualifiers on written bounds and supertype arguments, when present.
    pub class_type_nullability: Option<Box<ClassTypeNullability>>,
    /// For an `annotation`/`@interface`: the `java.lang.annotation.RetentionPolicy` constant name of its
    /// `@Retention` meta-annotation (`"RUNTIME"` / `"CLASS"` / `"SOURCE"`), or `None` if absent. Kotlin
    /// maps `AnnotationRetention.{RUNTIME,BINARY,SOURCE}` → `RetentionPolicy.{RUNTIME,CLASS,SOURCE}`, so a
    /// use of this annotation is emitted `RuntimeVisibleAnnotations` for RUNTIME, `RuntimeInvisible…` for
    /// CLASS, and dropped for SOURCE.
    pub retention: Option<String>,
    /// All class-level annotation applications normalized to resolved identities and typed values.
    pub annotations: Vec<crate::types::ResolvedAnnotation>,
    /// The deprecation the class states: Kotlin's `@Deprecated`, or a Java class's `Deprecated`
    /// attribute.
    pub deprecation: Option<Box<crate::types::DeclaredDeprecation>>,
    /// For an annotation type: the `@kotlin.annotation.Target` `allowedTargets` entries
    /// (`AnnotationTarget` constant names) — a KOTLIN annotation's declared target set, which has no
    /// Java equivalent for `PROPERTY`. Empty when the annotation declares no `@Target` (applicable
    /// everywhere) or is not a Kotlin annotation.
    pub kotlin_targets: Vec<String>,
    /// For an annotation type: the `@java.lang.annotation.Target` `value` entries (`ElementType`
    /// constant names). Empty when none is declared.
    pub java_targets: Vec<String>,
    pub inner_classes: Vec<InnerClassRef>,
    /// The `PermittedSubclasses` attribute: the direct subclasses a Java `sealed` class or interface
    /// permits, in declaration order. Empty for a class that is not sealed.
    pub permitted_subclasses: TypeNameList,
    /// The names of the `Record` attribute's components in declaration order, or `None` for a class
    /// that is not a record.
    pub record_components: Option<Vec<Box<str>>>,
    /// For an annotation type: the default each element declares, in method order.
    pub annotation_element_defaults: Vec<(Box<str>, AnnotationElementDefault)>,
    /// An inner class's packed `@Metadata`, kept until [`Self::within_outer`] decodes it in its
    /// outer class's type-parameter scope. `None` for every other class.
    pub inner_metadata: Option<std::sync::Arc<crate::jvm::metadata::RawMetadata>>,
}

#[derive(krusty_core::canonical::Canonical, Clone, Debug, PartialEq, Eq)]
pub struct InnerClassRef {
    pub inner: String,
    pub outer: Option<String>,
    pub name: Option<String>,
    pub access: u16,
}

impl ClassInfo {
    pub fn this_class(&self) -> String {
        self.this_class.render()
    }

    /// The functions, properties, and constructors this class file's `@Metadata` declares, decoded
    /// on first use. A compilation reads them through `Classpath::class_members`, which records a
    /// failure as the classpath's load error.
    pub fn kotlin_members(
        &self,
    ) -> Result<&crate::jvm::metadata::KotlinMembers, crate::jvm::metadata::MetadataDecodeError>
    {
        self.meta
            .members
            .decode(&self.methods, &self.meta.type_parameter_scope)
    }

    /// The Kotlin package this class's declarations belong to. `@JvmPackageName` divorces that from
    /// the class file's own location (`package kotlin.test` emitted to
    /// `kotlin/test/junit5/annotations/AnnotationsKt`), and only `@Metadata`'s `pn` records it — so
    /// no caller may split the internal name itself. Falls back to the JVM package, which IS the
    /// declared one for every unrelocated class.
    pub fn declaring_package(&self) -> TypeName {
        match &self.meta.package {
            Some(package) => crate::types::type_name(package),
            None => self
                .this_class
                .parent()
                .unwrap_or_else(|| crate::types::type_name("")),
        }
    }

    /// The outer class an inner Kotlin class's metadata addresses type parameters of, from its
    /// `InnerClasses` self entry. `None` for every class [`Self::within_outer`] leaves unchanged.
    pub fn metadata_outer_class(&self) -> Option<TypeName> {
        self.inner_metadata.as_ref()?;
        self.inner_class_self()?
            .outer
            .as_deref()
            .map(|outer| intern_classfile_name(outer, &self.inner_classes))
    }

    /// Decode an inner class's metadata in `outer`'s type-parameter scope, so a member that
    /// addresses an outer parameter by id resolves it as kotlinc's reader does.
    pub fn within_outer(&self, outer: &ClassInfo) -> Result<ClassInfo, ReadError> {
        let Some(raw) = self.inner_metadata.as_deref() else {
            return Ok(self.clone());
        };
        let meta = crate::jvm::metadata::decode_metadata_within(
            raw,
            self.this_class,
            &outer.meta.type_parameter_scope,
        )
        .map_err(ReadError::BadKotlinMetadata)?;
        Ok(ClassInfo {
            meta,
            inner_metadata: None,
            ..self.clone()
        })
    }

    /// This class with no metadata left to decode within an outer class.
    pub fn without_inner_metadata(self) -> ClassInfo {
        ClassInfo {
            inner_metadata: None,
            ..self
        }
    }

    pub fn this_class_matches(&self, internal: &str) -> bool {
        self.this_class.matches(internal)
    }

    pub fn formal_bound_nullability(&self) -> &[FormalBoundQualifier] {
        self.class_type_nullability
            .as_ref()
            .map_or(&[], |qualifiers| qualifiers.formal_bounds.as_slice())
    }

    pub fn supertype_argument_nullability(&self) -> &[(u16, TypeArgumentQualifier)] {
        self.class_type_nullability
            .as_ref()
            .map_or(&[], |qualifiers| qualifiers.supertype_arguments.as_slice())
    }

    /// This class's structural `InnerClasses` self entry, if it is a genuine member/local/anonymous
    /// class. Consumers use this relation for member-only flags and nesting metadata; they must not
    /// reconstruct it by splitting the encoded class name because `$` is legal in an identifier.
    pub fn inner_class_self(&self) -> Option<&InnerClassRef> {
        self.inner_classes
            .iter()
            .find(|entry| self.this_class_matches(&entry.inner))
    }

    pub fn super_class(&self) -> Option<String> {
        self.super_class.map(TypeName::render)
    }

    pub fn interfaces(&self) -> Vec<String> {
        self.interfaces.to_vec()
    }

    pub fn is_public(&self) -> bool {
        self.access & ACC_PUBLIC != 0
    }

    /// `ACC_INTERFACE` — call sites dispatch through it with `invokeinterface`, not `invokevirtual`.
    pub fn is_interface(&self) -> bool {
        self.access & 0x0200 != 0
    }

    /// `ACC_FINAL` — a subclass would fail verification (`cannot inherit from final class`).
    pub fn is_final(&self) -> bool {
        self.access & 0x0010 != 0
    }

    /// `ACC_ABSTRACT` class flag.
    pub fn is_abstract(&self) -> bool {
        self.access & 0x0400 != 0
    }

    pub fn method(&self, name: &str, descriptor: &str) -> Option<&MethodSig> {
        self.methods
            .iter()
            .find(|m| m.name == name && m.descriptor == descriptor)
    }
    /// All overloads of a method name (to resolve a call when only arg types are known).
    pub fn methods_named(&self, name: &str) -> Vec<&MethodSig> {
        self.methods.iter().filter(|m| m.name == name).collect()
    }
}

#[derive(Debug)]
pub enum ReadError {
    NotAClass,
    Truncated,
    BadConstant(u8),
    BadKotlinMetadata(crate::jvm::metadata::MetadataDecodeError),
}

/// Constant-pool entry. Public so a lazily read [`MethodCode`] can carry its defining class's pool;
/// the variants retain enough to *relocate* a body's pool references into a target class's pool.
#[derive(Clone, Debug)]
pub enum C {
    Utf8(String),
    /// A `CONSTANT_Utf8` payload that has no Rust `String` form because it contains an unpaired
    /// surrogate. Names/descriptors never consume this variant; string CONSTANT consumers do.
    Utf8Units(Vec<u16>),
    Class(u16),            // name_index
    NameAndType(u16, u16), // name_index, descriptor_index
    Fieldref(u16, u16),    // class_index, name_and_type_index
    Methodref(u16, u16),
    InterfaceMethodref(u16, u16),
    String(u16), // utf8_index
    Integer(i32),
    Float(u32), // raw bits
    Long(i64),
    Double(u64), // raw bits
    /// `reference_kind`, `reference_index` — the handle a bootstrap method names.
    MethodHandle(u8, u16),
    /// `descriptor_index`.
    MethodType(u16),
    /// `bootstrap_method_attr_index`, `name_and_type_index`. The first indexes the DEFINING class's
    /// `BootstrapMethods` attribute, not its constant pool, which is why splicing one into another
    /// class needs that attribute as well as the pool.
    InvokeDynamic(u16, u16),
    Other,
}

/// A class file's constant pool and the offset of the `access_flags` that follow it, for a reader
/// that walks the rest of the class itself.
pub fn read_constant_pool(bytes: &[u8]) -> Result<(Vec<C>, usize), ReadError> {
    let mut r = Reader { b: bytes, i: 0 };
    if r.u4()? != 0xCAFEBABE {
        return Err(ReadError::NotAClass);
    }
    r.u2()?; // minor
    r.u2()?; // major
    let cp = parse_constant_pool(&mut r)?;
    Ok((cp, r.i))
}

/// Parse the constant pool (the reader must be positioned at `constant_pool_count`). Shared by the
/// full class parse and the lazy method-body reader.
fn parse_constant_pool(r: &mut Reader) -> Result<Vec<C>, ReadError> {
    let cp_count = r.u2()? as usize;
    let mut cp: Vec<C> = Vec::with_capacity(cp_count);
    cp.push(C::Other); // index 0 unused
    let mut idx = 1;
    while idx < cp_count {
        let tag = r.u1()?;
        let entry = match tag {
            1 => {
                let len = r.u2()? as usize;
                let value = decode_modified_utf8(r.take(len)?);
                match value.as_str() {
                    Some(text) => C::Utf8(text.to_string()),
                    None => C::Utf8Units(value.units().collect()),
                }
            }
            7 => C::Class(r.u2()?),
            12 => C::NameAndType(r.u2()?, r.u2()?),
            9 => C::Fieldref(r.u2()?, r.u2()?),
            10 => C::Methodref(r.u2()?, r.u2()?),
            11 => C::InterfaceMethodref(r.u2()?, r.u2()?),
            18 => C::InvokeDynamic(r.u2()?, r.u2()?),
            17 => {
                r.u2()?;
                r.u2()?;
                C::Other
            } // dynamic (constant), not yet modelled
            8 => C::String(r.u2()?),
            16 => C::MethodType(r.u2()?),
            19 | 20 => {
                r.u2()?;
                C::Other
            } // module / package
            3 => C::Integer(r.u4()? as i32),
            4 => C::Float(r.u4()?),
            5 => C::Long(((r.u4()? as i64) << 32) | r.u4()? as i64),
            6 => C::Double(((r.u4()? as u64) << 32) | r.u4()? as u64),
            15 => C::MethodHandle(r.u1()?, r.u2()?),
            _ => return Err(ReadError::BadConstant(tag)),
        };
        let two_slots = matches!(tag, 5 | 6);
        cp.push(entry);
        idx += 1;
        if two_slots {
            cp.push(C::Other);
            idx += 1;
        }
    }
    Ok(cp)
}

/// The body of a method, read lazily (`read_method_code`) only when a caller — the inline expander —
/// actually needs it, never during the eager classpath scan. `code` is the raw JVM bytecode; the
/// indices in it reference `source_cp` (the defining class's constant pool) and must be relocated
/// into the target class's pool before the body can be spliced into another method.
#[derive(Clone, Debug)]
pub struct MethodCode {
    pub max_stack: u16,
    pub max_locals: u16,
    pub code: Vec<u8>,
    /// The defining class's constant pool — needed to relocate `code`'s pool references on inlining.
    /// Shared by every body read from that class (see [`ClassBodies`]).
    pub source_cp: std::sync::Arc<[C]>,
    /// The raw `StackMapTable` attribute body (the frame entries, without the attribute name/length
    /// header), or `None` if the method has none (a branchless body needs no frames). Required to
    /// splice a *branchy* body: its frames are relocated into the caller.
    pub stackmap: Option<Vec<u8>>,
    /// The body's exception table (`try`/`catch`/`finally` ranges). Splicing relocates each entry's
    /// byte offsets and `catch_type` into the caller. Empty for a body with no handlers.
    pub handlers: Vec<ExcEntry>,
    /// Debug locals from the declaration body. Provider-side structural decoders use their source
    /// names only after bytecode flow has identified the exact semantic local role.
    pub locals: Vec<MethodLocal>,
    /// The body's `LineNumberTable` as `(start_pc, line)`. Splicing a body puts the DEPENDENCY's
    /// source inside another class, so these lines only mean anything alongside a source map that
    /// says which file they belong to. Empty when the method carries no table.
    pub lines: Vec<(u16, u16)>,
    /// The defining class's `SourceFile` — the simple name a source map has to name the inlined
    /// lines against. `None` when the class declares none.
    pub source_file: Option<String>,
    /// The internal name of the class the body was READ from. For a multifile facade's function
    /// that is the part class (`CollectionsKt___CollectionsKt`), not the facade a call names, and
    /// it is the path the reference compiler records for these lines.
    pub defining_class: String,
    /// The defining class's parsed `SourceDebugExtension`, when it has one: its body already
    /// contains code inlined from elsewhere, and a line above its own source length only means
    /// something read back through this map. A present attribute that is not exact UTF-8 or a
    /// readable Kotlin SMAP makes the method body unavailable rather than becoming an absent map.
    pub dependency_source_map: Option<std::sync::Arc<crate::jvm::source_map::DependencyMap>>,
    /// The DEFINING class's `BootstrapMethods` entries, as `(method handle cp index, static argument
    /// cp indices)`. An `invokedynamic` names one by index into this table rather than into the
    /// constant pool, so relocating the instruction into another class means re-interning the entry
    /// there too. Empty when the class declares none.
    pub bootstrap_methods: Vec<(u16, Vec<u16>)>,
    /// The jumps (and switch cases) whose target was bound after the target offset's line entry, as
    /// `(an offset inside the jump instruction, the target offset)`: kotlinc's method node stands
    /// that target label behind the line number, and the reader keeps it so for these jumps only.
    pub jumps_after_line: Vec<(u16, u16)>,
    /// The splices of the body the emitter laid out structurally, as `(start, end, first_local)`:
    /// the offsets that open and close each inlined body and the first slot it numbers.
    pub inline_local_ranges: Vec<(u16, u16, u16)>,
    /// The lines kotlinc's dead-code pass removes, which stand in the method node where reachable
    /// code resumed and are kept out of [`Self::lines`] (the written table puts such an entry at
    /// offset 0). See [`crate::jvm::method_node::DeadLineEntry`].
    pub dead_lines: Vec<crate::jvm::method_node::DeadLineEntry>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MethodLocal {
    pub start_pc: u16,
    pub length: u16,
    pub slot: u16,
    pub name: String,
    pub descriptor: String,
}

/// One `Code` exception-table entry: a `[start_pc, end_pc)` guarded range, its `handler_pc`, and the
/// caught class (`catch_type` is a constant-pool `Class` index in the *source* pool, or 0 = catch-all
/// / `finally`). All offsets are byte offsets into the method's `code`.
#[derive(Clone, Copy, Debug)]
pub struct ExcEntry {
    pub start_pc: u16,
    pub end_pc: u16,
    pub handler_pc: u16,
    pub catch_type: u16,
}

/// Lazily read one method's `Code` (bytecode body) from class `bytes`, without parsing every other
/// method's body — the foundation for the inline expander. `None` if the class/method/`Code` is
/// absent (e.g. an abstract or native method). A caller reading several bodies of one class should
/// index it once with [`ClassBodies::parse`] instead: this one-shot form re-reads the whole
/// constant pool on every call.
pub fn read_method_code(bytes: &[u8], name: &str, descriptor: &str) -> Option<MethodCode> {
    ClassBodies::parse(std::sync::Arc::new(bytes.to_vec()))?.method_code(name, descriptor)
}

/// Return one class-level attribute body exactly as stored, including its original constant-pool
/// indices. This is intentionally lower-level than [`parse_class`]: byte-parity tests use it to pin
/// an owned attribute without normalizing or reordering unrelated class attributes.
pub fn read_class_attribute(bytes: &[u8], attribute: &str) -> Option<Vec<u8>> {
    let mut r = Reader { b: bytes, i: 0 };
    if r.u4().ok()? != 0xCAFEBABE {
        return None;
    }
    r.u2().ok()?; // minor
    r.u2().ok()?; // major
    let cp = parse_constant_pool(&mut r).ok()?;
    let utf8 = |index: u16| match cp.get(index as usize) {
        Some(C::Utf8(value)) => value.as_str(),
        _ => "",
    };
    r.u2().ok()?; // access_flags
    r.u2().ok()?; // this_class
    r.u2().ok()?; // super_class
    let interfaces = r.u2().ok()?;
    for _ in 0..interfaces {
        r.u2().ok()?;
    }
    for _ in 0..r.u2().ok()? {
        r.u2().ok()?; // access
        r.u2().ok()?; // name
        r.u2().ok()?; // descriptor
        skip_attributes(&mut r).ok()?;
    }
    for _ in 0..r.u2().ok()? {
        r.u2().ok()?; // access
        r.u2().ok()?; // name
        r.u2().ok()?; // descriptor
        skip_attributes(&mut r).ok()?;
    }
    for _ in 0..r.u2().ok()? {
        let name = utf8(r.u2().ok()?);
        let length = usize::try_from(r.u4().ok()?).ok()?;
        let body = r.take(length).ok()?;
        if name == attribute {
            return Some(body.to_vec());
        }
    }
    None
}

/// Where one declared method's `Code` attribute lies in its class file: the byte range of the
/// attribute's body, or `None` for a method declared without one (abstract or native).
type CodeRange = Option<std::ops::Range<usize>>;

/// One class file indexed for body reads: its constant pool parsed once and shared by every body
/// read from it, each method's `Code` attribute located by `(name, descriptor)`, and the class
/// attributes a spliced body needs. A Kotlin facade part owns hundreds of inline bodies over one
/// large pool; reading them one by one used to re-decode that whole pool (every UTF-8 constant)
/// and hand each body its own copy of it.
#[derive(Debug)]
pub struct ClassBodies {
    bytes: std::sync::Arc<Vec<u8>>,
    cp: std::sync::Arc<[C]>,
    defining_class: String,
    methods: crate::fx_hash::HashMap<(Box<str>, Box<str>), CodeRange>,
    bootstrap_methods: Vec<(u16, Vec<u16>)>,
    source_file: Option<String>,
    dependency_source_map: Option<std::sync::Arc<crate::jvm::source_map::DependencyMap>>,
}

impl ClassBodies {
    /// Index `bytes`: parse the constant pool, locate every method's `Code` attribute, and read
    /// the class attributes. `None` when the class cannot be read or its class attribute table is
    /// unreadable — no body of such a class is trustworthy (see [`read_class_attributes`]).
    pub fn parse(bytes: std::sync::Arc<Vec<u8>>) -> Option<Self> {
        let mut r = Reader { b: &bytes, i: 0 };
        if r.u4().ok()? != 0xCAFEBABE {
            return None;
        }
        r.u2().ok()?; // minor
        r.u2().ok()?; // major
        let cp = parse_constant_pool(&mut r).ok()?;
        let utf8 = |i: u16| -> &str {
            match cp.get(i as usize) {
                Some(C::Utf8(s)) => s.as_str(),
                _ => "",
            }
        };
        r.u2().ok()?; // access_flags
        let this_class = r.u2().ok()?;
        let defining_class = match cp.get(this_class as usize) {
            Some(C::Class(name)) => match cp.get(*name as usize) {
                Some(C::Utf8(name)) if !name.is_empty() => name.clone(),
                _ => return None,
            },
            _ => return None,
        };
        r.u2().ok()?; // super_class
        let ifaces = r.u2().ok()?;
        for _ in 0..ifaces {
            r.u2().ok()?;
        }
        // Skip fields (each: access, name, desc, attributes).
        let nfields = r.u2().ok()?;
        for _ in 0..nfields {
            r.u2().ok()?;
            r.u2().ok()?;
            r.u2().ok()?;
            skip_attributes(&mut r).ok()?;
        }
        let nmethods = r.u2().ok()?;
        let mut methods = crate::fx_hash::HashMap::with_capacity_and_hasher(
            nmethods as usize,
            Default::default(),
        );
        for _ in 0..nmethods {
            r.u2().ok()?; // access
            let name = utf8(r.u2().ok()?);
            let descriptor = utf8(r.u2().ok()?);
            let nattr = r.u2().ok()?;
            let mut code = None;
            for _ in 0..nattr {
                let attr_name = r.u2().ok()?;
                let attr_len = r.u4().ok()? as usize;
                let start = r.i;
                r.take(attr_len).ok()?;
                if utf8(attr_name) == "Code" {
                    code = Some(start..r.i);
                }
            }
            // A class file declares each `(name, descriptor)` once (JVMS 4.6). Should a malformed
            // one repeat it, keep what a front-to-back scan answers: a first declaration without
            // `Code` is the answer, otherwise the last `Code` seen.
            match methods.entry((Box::<str>::from(name), Box::<str>::from(descriptor))) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(code);
                }
                std::collections::hash_map::Entry::Occupied(mut slot) => {
                    if slot.get().is_some() && code.is_some() {
                        slot.insert(code);
                    }
                }
            }
        }
        // `BootstrapMethods` is a CLASS attribute, so it lies past the methods. An `invokedynamic`
        // in a body indexes it rather than the constant pool, so a splice into another class
        // cannot relocate one without it. A table that is THERE but unreadable makes every body
        // untrustworthy: an `invokedynamic` names an entry by index, and an index into a table
        // this reader could not parse is not something to guess at. Declining the body costs a
        // real call at the call site; guessing costs a relocated entry naming the wrong handle.
        let ClassAttributes {
            bootstrap_methods,
            source_file,
            dependency_source_map,
        } = read_class_attributes(&mut r, &cp)?;
        Some(Self {
            bytes,
            cp: cp.into(),
            defining_class,
            methods,
            bootstrap_methods,
            source_file,
            dependency_source_map: dependency_source_map.map(std::sync::Arc::new),
        })
    }

    /// Every method that has a `Code` attribute, as `(name, descriptor)`.
    pub fn coded_methods(&self) -> impl Iterator<Item = (&str, &str)> {
        self.methods
            .iter()
            .filter_map(|((name, descriptor), code)| {
                code.as_ref().map(|_| (name.as_ref(), descriptor.as_ref()))
            })
    }

    /// Decode one method's `Code` attribute against the shared constant pool. `None` when the
    /// class declares no such method, declares it without `Code`, or its `Code` is unreadable.
    pub fn method_code(&self, name: &str, descriptor: &str) -> Option<MethodCode> {
        self.read_method_code(name, descriptor, false)
    }

    /// [`Self::method_code`] for a class read whole: a line the class's source map does not cover
    /// is kept, and fails only where a copy maps it. kotlinc's coroutine transformer writes line 0
    /// in a machine it built without a call-site line, which a copy skips.
    pub(crate) fn method_code_with_unmapped_lines(
        &self,
        name: &str,
        descriptor: &str,
    ) -> Option<MethodCode> {
        self.read_method_code(name, descriptor, true)
    }

    fn read_method_code(
        &self,
        name: &str,
        descriptor: &str,
        unmapped_lines: bool,
    ) -> Option<MethodCode> {
        let range = self
            .methods
            .get(&(Box::<str>::from(name), Box::<str>::from(descriptor)))?
            .clone()?;
        let cp = &self.cp;
        let utf8 = |i: u16| -> &str {
            match cp.get(i as usize) {
                Some(C::Utf8(s)) => s.as_str(),
                _ => "",
            }
        };
        let mut r = Reader {
            b: self.bytes.get(range)?,
            i: 0,
        };
        let max_stack = r.u2().ok()?;
        let max_locals = r.u2().ok()?;
        let code_len = r.u4().ok()? as usize;
        let code = r.take(code_len).ok()?.to_vec();
        let exc_len = r.u2().ok()?;
        let mut handlers = Vec::with_capacity(exc_len as usize);
        for _ in 0..exc_len {
            handlers.push(ExcEntry {
                start_pc: r.u2().ok()?,
                end_pc: r.u2().ok()?,
                handler_pc: r.u2().ok()?,
                catch_type: r.u2().ok()?,
            });
        }
        // Code-attribute attributes: find `StackMapTable` (the verifier frames).
        let nca = r.u2().ok()?;
        let mut stackmap = None;
        let mut locals = Vec::new();
        let mut lines = Vec::new();
        for _ in 0..nca {
            let an = utf8(r.u2().ok()?);
            let al = r.u4().ok()? as usize;
            let body = r.take(al).ok()?;
            if an == "StackMapTable" {
                stackmap = Some(body.to_vec());
            } else if an == "LineNumberTable" {
                let mut line_reader = Reader { b: body, i: 0 };
                let count = line_reader.u2().ok()?;
                for _ in 0..count {
                    let start_pc = line_reader.u2().ok()?;
                    let line = line_reader.u2().ok()?;
                    lines.push((start_pc, line));
                }
                if line_reader.i != body.len() {
                    return None;
                }
            } else if an == "LocalVariableTable" {
                let mut local_reader = Reader { b: body, i: 0 };
                let count = local_reader.u2().ok()?;
                for _ in 0..count {
                    let start_pc = local_reader.u2().ok()?;
                    let length = local_reader.u2().ok()?;
                    let name = utf8(local_reader.u2().ok()?).to_string();
                    let descriptor = utf8(local_reader.u2().ok()?).to_string();
                    let slot = local_reader.u2().ok()?;
                    locals.push(MethodLocal {
                        start_pc,
                        length,
                        slot,
                        name,
                        descriptor,
                    });
                }
                if local_reader.i != body.len() {
                    return None;
                }
            }
        }
        if !unmapped_lines
            && self
                .dependency_source_map
                .as_ref()
                .is_some_and(|map| lines.iter().any(|&(_, line)| map.resolve(line).is_none()))
        {
            return None;
        }
        Some(MethodCode {
            max_stack,
            max_locals,
            code,
            source_cp: self.cp.clone(),
            stackmap,
            handlers,
            locals,
            lines,
            source_file: self.source_file.clone(),
            defining_class: self.defining_class.clone(),
            dependency_source_map: self.dependency_source_map.clone(),
            bootstrap_methods: self.bootstrap_methods.clone(),
            jumps_after_line: Vec::new(),
            inline_local_ranges: Vec::new(),
            dead_lines: Vec::new(),
        })
    }
}

/// The class attributes a spliced body needs: its `BootstrapMethods` entries as `(method handle cp
/// index, static argument cp indices)`, and its `SourceFile`. `r` must be positioned at the start of
/// the CLASS attribute table, which is why the method scan runs to completion rather than stopping
/// at the method it wanted.
///
/// `Some(vec![])` means the class DECLARES no such attribute — a class with no `invokedynamic`,
/// which is most of them. `None` means the table is there but could not be read: a truncated
/// attribute table, a body that does not end exactly where its declared length says, or an entry
/// running past it. Those are different answers and the caller must not conflate them, because an
/// empty table makes every `invokedynamic` in the body unrelocatable while an unreadable one makes
/// the whole body untrustworthy.
///
/// Exact consumption is checked rather than assumed. JVMS 4.7.23 fixes the attribute's length from
/// What [`read_class_attributes`] recovers: the `BootstrapMethods` entries (each a method handle
/// index and its static arguments), the `SourceFile` name, and the parsed `SourceDebugExtension` —
/// each absent when the class declares none.
struct ClassAttributes {
    bootstrap_methods: Vec<(u16, Vec<u16>)>,
    source_file: Option<String>,
    dependency_source_map: Option<crate::jvm::source_map::DependencyMap>,
}

/// its own contents, so a body with bytes left over — or one that wanted more than it declared —
/// is not a `BootstrapMethods` attribute this reader understands, and guessing at the remainder is
/// how a relocated entry silently names the wrong handle.
fn read_class_attributes(r: &mut Reader, cp: &[C]) -> Option<ClassAttributes> {
    let named = |index: u16, wanted: &str| matches!(cp.get(index as usize), Some(C::Utf8(name)) if name == wanted);
    let nattr = r.u2().ok()?;
    let mut bootstrap_methods = Vec::new();
    let mut source_file = None;
    let mut dependency_source_map = None;
    for _ in 0..nattr {
        let name_index = r.u2().ok()?;
        let len = r.u4().ok()? as usize;
        let body = r.take(len).ok()?;
        if named(name_index, "SourceFile") {
            let mut value = Reader { b: body, i: 0 };
            let index = value.u2().ok()?;
            if let Some(C::Utf8(name)) = cp.get(index as usize) {
                source_file = Some(name.clone());
            }
            continue;
        }
        if named(name_index, "SourceDebugExtension") {
            // JVMS 4.7.11: the attribute body IS the string, with no length prefix of its own. A
            // present but unreadable map is different from no map: accepting it would attribute
            // nested-inline output lines to the defining file. Decline the whole method body.
            let text = std::str::from_utf8(body).ok()?;
            dependency_source_map = Some(crate::jvm::source_map::DependencyMap::parse(text)?);
            continue;
        }
        if !named(name_index, "BootstrapMethods") {
            continue;
        }
        let mut entries = Reader { b: body, i: 0 };
        let count = entries.u2().ok()?;
        let mut out = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let handle = entries.u2().ok()?;
            let argc = entries.u2().ok()?;
            let mut args = Vec::with_capacity(argc as usize);
            for _ in 0..argc {
                args.push(entries.u2().ok()?);
            }
            out.push((handle, args));
        }
        if entries.i != body.len() {
            return None;
        }
        bootstrap_methods = out;
    }
    Some(ClassAttributes {
        bootstrap_methods,
        source_file,
        dependency_source_map,
    })
}

/// The class's `SourceDebugExtension` attribute body, or `None` when the class declares none.
///
/// The body is the source map itself (JVMS 4.7.11). A method attribute of the same name is not
/// this value.
pub fn source_debug_extension(bytes: &[u8]) -> Result<Option<String>, ReadError> {
    let mut reader = Reader { b: bytes, i: 0 };
    if reader.u4()? != 0xCAFEBABE {
        return Err(ReadError::NotAClass);
    }
    reader.u2()?;
    reader.u2()?;
    let pool = parse_constant_pool(&mut reader)?;
    reader.u2()?;
    reader.u2()?;
    reader.u2()?;
    let interfaces = reader.u2()?;
    for _ in 0..interfaces {
        reader.u2()?;
    }
    skip_member_table(&mut reader)?;
    skip_member_table(&mut reader)?;
    let attributes = reader.u2()?;
    for _ in 0..attributes {
        let name_index = reader.u2()?;
        let length = reader.u4()? as usize;
        let body = reader.take(length)?;
        let name = match pool.get(name_index as usize) {
            Some(C::Utf8(name)) => name.as_str(),
            _ => "",
        };
        if name == "SourceDebugExtension" {
            let text = std::str::from_utf8(body).map_err(|_| ReadError::NotAClass)?;
            return Ok(Some(text.to_string()));
        }
    }
    Ok(None)
}

fn skip_member_table(reader: &mut Reader<'_>) -> Result<(), ReadError> {
    let members = reader.u2()?;
    for _ in 0..members {
        reader.u2()?;
        reader.u2()?;
        reader.u2()?;
        let attributes = reader.u2()?;
        for _ in 0..attributes {
            reader.u2()?;
            let length = reader.u4()? as usize;
            reader.take(length)?;
        }
    }
    Ok(())
}

pub fn parse_class(bytes: &[u8]) -> Result<ClassInfo, ReadError> {
    let mut r = Reader { b: bytes, i: 0 };
    if r.u4()? != 0xCAFEBABE {
        return Err(ReadError::NotAClass);
    }
    let _minor = r.u2()?;
    let major = r.u2()?;
    let cp = parse_constant_pool(&mut r)?;

    let utf8 = |i: u16| -> String {
        match cp.get(i as usize) {
            Some(C::Utf8(s)) => s.clone(),
            _ => String::new(),
        }
    };
    let class_name = |i: u16| -> String {
        match cp.get(i as usize) {
            Some(C::Class(n)) => utf8(*n),
            _ => String::new(),
        }
    };

    let access = r.u2()?;
    let this_class = class_name(r.u2()?);
    let super_idx = r.u2()?;
    let super_class = if super_idx == 0 {
        None
    } else {
        Some(class_name(super_idx))
    };

    let ifaces = r.u2()?;
    let mut interfaces = Vec::with_capacity(ifaces as usize);
    for _ in 0..ifaces {
        interfaces.push(class_name(r.u2()?));
    }

    let read_members = |r: &mut Reader| -> Result<Vec<RawMember>, ReadError> {
        let n = r.u2()?;
        let mut v = Vec::with_capacity(usize::from(n));
        for _ in 0..n {
            let access = r.u2()?;
            let name = utf8(r.u2()?);
            let descriptor = utf8(r.u2()?);
            let attributes = read_member_attributes(r, &cp)?;
            v.push(RawMember {
                access,
                name,
                descriptor,
                attributes,
            });
        }
        Ok(v)
    };

    let raw_fields = read_members(&mut r)?;
    let mut raw_methods = read_members(&mut r)?;

    // Read class-level attributes: @kotlin.Metadata → d1/d2 arrays, the generic `Signature` attr, and
    // (for an annotation class) its `@Retention` policy.
    let mut attrs = read_class_attrs(&mut r, &cp);
    let kotlin_class = attrs
        .annotations
        .iter()
        .any(|annotation| annotation.annotation == crate::types::type_name("kotlin/Metadata"));
    for annotation in &attrs.annotations {
        attrs.deprecation.note(annotation);
    }

    let fields = raw_fields
        .into_iter()
        .map(|member| FieldSig {
            access: member.access,
            name: member.name,
            descriptor: member.descriptor,
            // A `ConstantValue` makes a compile-time constant only of a final field (JLS §4.12.4);
            // the JVM still initializes a non-final static from it, as AGP's compile `R.jar` does
            // for every resource id, but kotlinc reads such a field with `getstatic`.
            const_value: member
                .attributes
                .const_value
                .filter(|_| member.access & ACC_FINAL != 0),
            signature: member.attributes.signature,
            nullability: member.attributes.declaration_nullability.value,
            type_argument_nullability: member.attributes.type_argument_nullability.result,
            warns_nullable: false,
            deprecation: member.attributes.deprecation.declared(kotlin_class),
            annotations: member.attributes.annotations.identities.into_boxed_slice(),
        })
        .collect();
    // Parameter attributes precede class attributes in the classfile, but an inner constructor's
    // source-to-descriptor prefix is stated by this class's structural InnerClasses self entry.
    // Join those two facts only after both have been decoded; never infer nesting from `$` in the
    // encoded class name.
    let constructor_outer = attrs
        .inner_classes
        .iter()
        .find(|entry| entry.inner == this_class && entry.access & ACC_STATIC == 0)
        .and_then(|entry| entry.outer.as_deref())
        .map(|outer| intern_classfile_name(outer, &attrs.inner_classes));
    for member in &mut raw_methods {
        let attributes = &mut member.attributes;
        // Most methods state nothing about their parameters, and such a method has nothing to
        // align: its descriptor is not parsed.
        if attributes.parameter_nullability.is_empty()
            && attributes.parameter_annotations.is_empty()
            && attributes.type_argument_nullability.parameters.is_empty()
        {
            continue;
        }
        let Some((parameters, _)) = crate::jvm::names::parse_method_descriptor(&member.descriptor)
        else {
            continue;
        };
        let enclosing_instance_prefix = usize::from(
            member.name == "<init>"
                && constructor_outer.is_some_and(|outer| {
                    parameters.first().is_some_and(|parameter| {
                        crate::jvm::names::descriptor_is_classifier(parameter, outer)
                    })
                }),
        );
        let parameter_count = parameters.len();
        align_parameter_nullability(
            parameter_count,
            &mut attributes.parameter_nullability,
            &attributes.parameter_access,
            enclosing_instance_prefix,
        );
        align_parameter_nullability(
            parameter_count,
            &mut attributes.parameter_annotations,
            &attributes.parameter_access,
            enclosing_instance_prefix,
        );
        align_parameter_nullability(
            parameter_count,
            &mut attributes.type_argument_nullability.parameters,
            &attributes.parameter_access,
            enclosing_instance_prefix,
        );
        if member.access & ACC_VARARGS != 0 {
            drop_vararg_array_nullability(parameter_count, &mut attributes.parameter_nullability);
        }
    }
    let annotation_element_defaults = raw_methods
        .iter()
        .filter_map(|member| {
            member
                .attributes
                .annotation_default
                .clone()
                .map(|value| (Box::from(member.name.as_str()), value))
        })
        .collect();
    let methods: Vec<MethodSig> = raw_methods
        .into_iter()
        .map(|member| MethodSig {
            access: member.access,
            name: member.name,
            descriptor: member.descriptor,
            signature: member.attributes.signature,
            parameter_nullability: member.attributes.parameter_nullability,
            parameter_names: member.attributes.parameter_names,
            parameter_annotations: member.attributes.parameter_annotations,
            parameter_warns_on_null: Vec::new(),
            return_warns_nullable: false,
            return_nullability: member.attributes.declaration_nullability.value,
            type_argument_nullability: member.attributes.type_argument_nullability,
            deprecated_hidden: member.attributes.deprecated_hidden,
            deprecated_hidden_since: member.attributes.deprecated_hidden_since,
            deprecation: member.attributes.deprecation.declared(kotlin_class),
            has_annotation_default: member.attributes.annotation_default.is_some(),
            annotations: member.attributes.annotations.identities.into_boxed_slice(),
            annotation_applications: member
                .attributes
                .annotations
                .applications
                .into_boxed_slice(),
        })
        .collect();

    let raw_metadata = crate::jvm::metadata::RawMetadata {
        d1: attrs.d1.unwrap_or_default(),
        d2: attrs.d2.unwrap_or_default(),
        k: attrs.k,
        package_name: attrs.pn,
    };
    let this_class_name = intern_classfile_name(&this_class, &attrs.inner_classes);
    let mut meta =
        crate::jvm::metadata::decode_metadata_within(&raw_metadata, this_class_name, &[])
            .map_err(ReadError::BadKotlinMetadata)?;
    // A multifile part (`k = 5`) names the public facade its functions are reached through.
    if attrs.k == Some(5) {
        meta.multifile_facade = attrs.xs.filter(|facade| !facade.is_empty());
    }
    let inner_metadata = meta.is_inner.then(|| std::sync::Arc::new(raw_metadata));
    Ok(ClassInfo {
        major,
        access,
        this_class: this_class_name,
        super_class: super_class
            .as_deref()
            .map(|sup| intern_classfile_name(sup, &attrs.inner_classes)),
        interfaces: interfaces
            .iter()
            .map(|iface| intern_classfile_name(iface, &attrs.inner_classes))
            .collect::<Vec<_>>()
            .into(),
        fields,
        methods,
        meta,
        signature: attrs.signature,
        class_type_nullability: attrs.class_type_nullability,
        retention: attrs.retention,
        deprecation: attrs.deprecation.declared(kotlin_class),
        annotations: attrs.annotations,
        kotlin_targets: attrs.kotlin_targets,
        java_targets: attrs.java_targets,
        permitted_subclasses: attrs
            .permitted_subclasses
            .iter()
            .map(|sub| intern_classfile_name(sub, &attrs.inner_classes))
            .collect::<Vec<_>>()
            .into(),
        inner_classes: attrs.inner_classes,
        record_components: attrs.record_components,
        annotation_element_defaults,
        inner_metadata,
    })
}

fn intern_classfile_name(internal: &str, inner_classes: &[InnerClassRef]) -> TypeName {
    fn walk(internal: &str, inner_classes: &[InnerClassRef], depth: usize) -> TypeName {
        if depth < 32 {
            if let Some(entry) = inner_classes.iter().find(|entry| entry.inner == internal) {
                if let (Some(outer), Some(name)) = (entry.outer.as_deref(), entry.name.as_deref()) {
                    if internal.len() == outer.len() + 1 + name.len()
                        && internal.starts_with(outer)
                        && internal.as_bytes()[outer.len()] == b'$'
                        && internal.ends_with(name)
                    {
                        let owner = walk(outer, inner_classes, depth + 1);
                        return crate::types::type_name_nested_child(owner, name);
                    }
                }
            }
        }
        let (package, segment) = internal.rsplit_once('/').unwrap_or(("", internal));
        let parent = if package.is_empty() {
            TypeName::ROOT
        } else {
            crate::types::type_name(package)
        };
        crate::types::type_name_child(parent, segment)
    }
    walk(internal, inner_classes, 0)
}

/// Accumulated class-level attributes from [`read_class_attrs`].
#[derive(Default)]
struct ClassAttrs {
    d1: Option<Vec<String>>,
    d2: Option<Vec<String>>,
    /// The `@kotlin.Metadata` `k` (kind) element: 1 class, 2 file facade, 4 multi-file facade,
    /// 5 multi-file part.
    k: Option<i32>,
    /// The `@kotlin.Metadata` `pn` (package name) element, dotted: the Kotlin package the file
    /// DECLARES when `@JvmPackageName` relocated its facade class elsewhere (`kotlin.test`, for a
    /// facade emitted to `kotlin/test/junit5/annotations/AnnotationsKt`). Absent on every
    /// unrelocated class, where the JVM parent package IS the declared one.
    pn: Option<String>,
    /// `@Metadata`'s `xs`: the public multifile facade a part class (`k = 5`) belongs to.
    xs: Option<String>,
    signature: Option<String>,
    class_type_nullability: Option<Box<ClassTypeNullability>>,
    retention: Option<String>,
    annotations: Vec<crate::types::ResolvedAnnotation>,
    deprecation: DeprecationAttributes,
    kotlin_targets: Vec<String>,
    java_targets: Vec<String>,
    inner_classes: Vec<InnerClassRef>,
    permitted_subclasses: Vec<String>,
    record_components: Option<Vec<Box<str>>>,
}

/// Parse class-level attributes: `RuntimeVisibleAnnotations` → @kotlin.Metadata `d1`/`d2` and (for an
/// annotation class) its `@Retention` policy; plus the generic `Signature` attribute. Accumulates all
/// (does not early-return) so none is missed.
fn read_class_attrs(r: &mut Reader, cp: &[C]) -> ClassAttrs {
    let utf8 = |i: u16| -> &str {
        match cp.get(i as usize) {
            Some(C::Utf8(s)) => s.as_str(),
            _ => "",
        }
    };
    let mut out = ClassAttrs::default();
    let Ok(n_attrs) = r.u2() else {
        return out;
    };
    for _ in 0..n_attrs {
        let Ok(ni) = r.u2() else { break };
        let name = utf8(ni).to_string();
        let Ok(len) = r.u4() else { break };
        let len = len as usize;
        let Ok(body) = r.take(len) else { break };
        let mut attr = Reader { b: body, i: 0 };
        if matches!(
            name.as_str(),
            "RuntimeVisibleTypeAnnotations" | "RuntimeInvisibleTypeAnnotations"
        ) {
            let mut type_use = TypeUseNullability::default();
            if read_type_use_nullability(body, cp, &mut type_use).is_ok()
                && !(type_use.formal_bounds.is_empty() && type_use.supertype_arguments.is_empty())
            {
                let qualifiers = out
                    .class_type_nullability
                    .get_or_insert_with(Default::default);
                qualifiers.formal_bounds.extend(type_use.formal_bounds);
                qualifiers
                    .supertype_arguments
                    .extend(type_use.supertype_arguments);
            }
            continue;
        }
        if name == "Signature" {
            if let Ok(si) = attr.u2() {
                if let Some(C::Utf8(s)) = cp.get(si as usize) {
                    out.signature = Some(s.clone());
                }
            }
            continue;
        }
        if name == "Deprecated" {
            out.deprecation.java_attribute = true;
            continue;
        }
        if name == "Record" {
            let Ok(count) = attr.u2() else { continue };
            let mut components = Vec::with_capacity(count as usize);
            for _ in 0..count {
                let (Ok(component), Ok(_descriptor), Ok(attributes)) =
                    (attr.u2(), attr.u2(), attr.u2())
                else {
                    break;
                };
                components.push(Box::from(utf8(component)));
                for _ in 0..attributes {
                    let (Ok(_), Ok(length)) = (attr.u2(), attr.u4()) else {
                        break;
                    };
                    if attr.take(length as usize).is_err() {
                        break;
                    }
                }
            }
            out.record_components = Some(components);
            continue;
        }
        if name == "InnerClasses" {
            let class_name = |index: u16| match cp.get(index as usize) {
                Some(C::Class(name_index)) => Some(utf8(*name_index).to_string()),
                _ => None,
            };
            let Ok(count) = attr.u2() else { continue };
            for _ in 0..count {
                let (Ok(inner), Ok(outer), Ok(simple_name), Ok(access)) =
                    (attr.u2(), attr.u2(), attr.u2(), attr.u2())
                else {
                    break;
                };
                let Some(inner) = class_name(inner) else {
                    continue;
                };
                out.inner_classes.push(InnerClassRef {
                    inner,
                    outer: class_name(outer),
                    name: (simple_name != 0).then(|| utf8(simple_name).to_string()),
                    access,
                });
            }
            continue;
        }
        if name == "PermittedSubclasses" {
            let Ok(count) = attr.u2() else { continue };
            for _ in 0..count {
                let Ok(index) = attr.u2() else { break };
                if let Some(C::Class(name_index)) = cp.get(index as usize) {
                    out.permitted_subclasses.push(utf8(*name_index).to_string());
                }
            }
            continue;
        }
        if (name == "RuntimeVisibleAnnotations" || name == "RuntimeInvisibleAnnotations")
            && read_class_annotations(body, cp, &mut out.annotations).is_err()
        {
            return out;
        }
        if name != "RuntimeVisibleAnnotations" {
            continue;
        }
        // Parse annotations: @kotlin.Metadata (d1/d2) and @java.lang.annotation.Retention (policy).
        let Ok(n_ann) = attr.u2() else { continue };
        for _ in 0..n_ann {
            let Ok(ati) = attr.u2() else { break };
            let atype = utf8(ati);
            let is_kotlin_meta = atype == "Lkotlin/Metadata;";
            let is_retention = atype == "Ljava/lang/annotation/Retention;";
            // An annotation type's DECLARED target set. Kotlin records its own
            // (`allowedTargets`, which can name `PROPERTY` — a site Java has no word for); a Java
            // `@interface` records `ElementType`s. Both decide where an application written without
            // a use-site prefix lands.
            let is_kotlin_target = atype == "Lkotlin/annotation/Target;";
            let is_java_target = atype == "Ljava/lang/annotation/Target;";
            let Ok(n_pairs) = attr.u2() else { break };
            for _ in 0..n_pairs {
                let Ok(eni) = attr.u2() else { break };
                let ename = utf8(eni);
                // `@Retention`'s `value` is an enum-constant element (`e` type_index const_index) — capture
                // the `RetentionPolicy` constant name; a valid classfile always uses the `e` tag here.
                if is_retention && ename == "value" {
                    let Ok(tag) = attr.u1() else { break };
                    if tag == b'e' {
                        // Only a `java.lang.annotation.RetentionPolicy` constant is a policy.
                        let owner = attr.u2().map(utf8);
                        if let Ok(ci) = attr.u2() {
                            if owner.is_ok_and(|owner| {
                                owner == "Ljava/lang/annotation/RetentionPolicy;"
                            }) {
                                out.retention = Some(utf8(ci).to_string());
                            }
                        }
                    } else {
                        // Unexpected shape — stop parsing this class's attributes rather than desync.
                        return out;
                    }
                    continue;
                }
                // `@Metadata`'s `k` (kind) is an Int element (`I` tag, Integer constant) — it decides
                // how `d1` is read (protobuf vs a multi-file facade's part-name list).
                if is_kotlin_meta && ename == "k" {
                    let Ok(tag) = attr.u1() else { break };
                    if tag == b'I' {
                        if let Ok(vi) = attr.u2() {
                            if let Some(C::Integer(v)) = cp.get(vi as usize) {
                                out.k = Some(*v);
                            }
                        }
                    } else {
                        // Unexpected shape — stop parsing this class's attributes rather than desync.
                        return out;
                    }
                    continue;
                }
                // `@Metadata`'s `pn` (package name) is a String element (`s` tag, Utf8 constant) —
                // present only when `@JvmPackageName` moved the facade class out of its declared
                // Kotlin package, which is exactly when the JVM parent package cannot be used as
                // the declaring package of the facade's top-level declarations.
                if is_kotlin_meta && ename == "pn" {
                    let Ok(tag) = attr.u1() else { break };
                    if tag == b's' {
                        if let Ok(vi) = attr.u2() {
                            out.pn = Some(utf8(vi).to_string());
                        }
                    } else {
                        // Unexpected shape — stop parsing this class's attributes rather than desync.
                        return out;
                    }
                    continue;
                }
                // `@Metadata`'s `xs` (extra string): a multifile part names its public facade here.
                if is_kotlin_meta && ename == "xs" {
                    let Ok(tag) = attr.u1() else { break };
                    if tag == b's' {
                        if let Ok(vi) = attr.u2() {
                            out.xs = Some(utf8(vi).to_string());
                        }
                    } else {
                        return out;
                    }
                    continue;
                }
                if (is_kotlin_target && ename == "allowedTargets")
                    || (is_java_target && ename == "value")
                {
                    let entries = ElementValueExtract::EnumConstants(if is_kotlin_target {
                        "Lkotlin/annotation/AnnotationTarget;"
                    } else {
                        "Ljava/lang/annotation/ElementType;"
                    });
                    match read_element_value(&mut attr, cp, entries) {
                        Ok(Some(constants)) if is_kotlin_target => out.kotlin_targets = constants,
                        Ok(Some(constants)) => out.java_targets = constants,
                        Ok(None) => {}
                        Err(_) => return out,
                    }
                    continue;
                }
                let field = if is_kotlin_meta { ename } else { "" };
                let want = if field == "d1" || field == "d2" {
                    ElementValueExtract::Strings
                } else {
                    ElementValueExtract::Skip
                };
                match read_element_value(&mut attr, cp, want) {
                    Ok(Some(strings)) if field == "d1" => out.d1 = Some(strings),
                    Ok(Some(strings)) => out.d2 = Some(strings),
                    Ok(None) => {}
                    Err(_) => return out,
                }
            }
        }
    }
    out
}

/// Decode class annotation applications once into the common semantic model. Feature consumers
/// select by resolved annotation identity; the class reader never has feature-specific branches.
fn read_class_annotations(
    body: &[u8],
    cp: &[C],
    out: &mut Vec<crate::types::ResolvedAnnotation>,
) -> Result<(), ReadError> {
    let mut reader = Reader { b: body, i: 0 };
    let count = reader.u2()?;
    for _ in 0..count {
        out.push(read_resolved_annotation(&mut reader, cp)?);
    }
    Ok(())
}

fn read_resolved_annotation(
    reader: &mut Reader<'_>,
    cp: &[C],
) -> Result<crate::types::ResolvedAnnotation, ReadError> {
    let descriptor = cp_utf8(cp, reader.u2()?).ok_or(ReadError::Truncated)?;
    let annotation = descriptor_classifier(descriptor).ok_or(ReadError::Truncated)?;
    let count = reader.u2()?;
    let mut arguments = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let name = cp_utf8(cp, reader.u2()?)
            .ok_or(ReadError::Truncated)?
            .to_string();
        arguments.push((name, read_annotation_value(reader, cp)?));
    }
    let facts = deprecation_level_facts(annotation, &arguments);
    Ok(crate::types::ResolvedAnnotation {
        annotation,
        arguments,
        facts,
        written: None,
    })
}

/// The level `@kotlin.Deprecated` selects, as the semantic facts consumers read: the classfile
/// encodes the `DeprecationLevel` entry by its constant name.
fn deprecation_level_facts(
    annotation: crate::types::TypeName,
    arguments: &[(String, crate::types::AnnotationValue)],
) -> crate::types::AnnotationSemanticFacts {
    let mut facts = crate::types::AnnotationSemanticFacts::default();
    if annotation != crate::types::type_name("kotlin/Deprecated") {
        return facts;
    }
    for (element, value) in arguments {
        if let ("level", crate::types::AnnotationValue::Enum(level, entry)) =
            (element.as_str(), value)
        {
            if *level == crate::types::type_name("kotlin/DeprecationLevel") {
                facts.deprecated_hidden = entry == "HIDDEN";
                facts.deprecated_error = entry == "ERROR";
            }
        }
    }
    facts
}

fn read_annotation_value(
    reader: &mut Reader<'_>,
    cp: &[C],
) -> Result<crate::types::AnnotationValue, ReadError> {
    use crate::types::AnnotationValue;

    let tag = reader.u1()? as char;
    let mut index = || reader.u2();
    match tag {
        'B' => match cp.get(index()? as usize) {
            Some(C::Integer(value)) => Ok(AnnotationValue::Byte(*value as i8)),
            _ => Err(ReadError::Truncated),
        },
        'C' => match cp.get(index()? as usize) {
            Some(C::Integer(value)) => Ok(AnnotationValue::Char(*value as u16)),
            _ => Err(ReadError::Truncated),
        },
        'D' => match cp.get(index()? as usize) {
            Some(C::Double(value)) => Ok(AnnotationValue::Double(f64::from_bits(*value))),
            _ => Err(ReadError::Truncated),
        },
        'F' => match cp.get(index()? as usize) {
            Some(C::Float(value)) => Ok(AnnotationValue::Float(f32::from_bits(*value))),
            _ => Err(ReadError::Truncated),
        },
        'I' => match cp.get(index()? as usize) {
            Some(C::Integer(value)) => Ok(AnnotationValue::Int(*value)),
            _ => Err(ReadError::Truncated),
        },
        'J' => match cp.get(index()? as usize) {
            Some(C::Long(value)) => Ok(AnnotationValue::Long(*value)),
            _ => Err(ReadError::Truncated),
        },
        'S' => match cp.get(index()? as usize) {
            Some(C::Integer(value)) => Ok(AnnotationValue::Short(*value as i16)),
            _ => Err(ReadError::Truncated),
        },
        'Z' => match cp.get(index()? as usize) {
            Some(C::Integer(value)) => Ok(AnnotationValue::Boolean(*value != 0)),
            _ => Err(ReadError::Truncated),
        },
        's' => match cp.get(index()? as usize) {
            Some(C::Utf8(value)) => Ok(AnnotationValue::String(KtString::from(value.clone()))),
            Some(C::Utf8Units(value)) => {
                Ok(AnnotationValue::String(KtString::from_units(value.clone())))
            }
            _ => Err(ReadError::Truncated),
        },
        'e' => {
            let classifier = cp_utf8(cp, reader.u2()?)
                .and_then(descriptor_classifier)
                .ok_or(ReadError::Truncated)?;
            let constant = cp_utf8(cp, reader.u2()?)
                .ok_or(ReadError::Truncated)?
                .to_string();
            Ok(AnnotationValue::Enum(classifier, constant))
        }
        'c' => {
            let represented = cp_utf8(cp, reader.u2()?)
                .and_then(class_literal_type)
                .ok_or(ReadError::Truncated)?;
            Ok(AnnotationValue::Class(represented))
        }
        '@' => {
            let nested = read_resolved_annotation(reader, cp)?;
            Ok(AnnotationValue::Annotation {
                internal: nested.annotation,
                values: nested.arguments,
                written: None,
            })
        }
        '[' => {
            let count = reader.u2()?;
            let mut values = Vec::with_capacity(count as usize);
            for _ in 0..count {
                values.push(read_annotation_value(reader, cp)?);
            }
            Ok(AnnotationValue::Array(values))
        }
        _ => Err(ReadError::BadConstant(tag as u8)),
    }
}

fn cp_utf8(cp: &[C], index: u16) -> Option<&str> {
    match cp.get(index as usize) {
        Some(C::Utf8(value)) => Some(value),
        _ => None,
    }
}

fn descriptor_classifier(descriptor: &str) -> Option<TypeName> {
    descriptor
        .strip_prefix('L')
        .and_then(|value| value.strip_suffix(';'))
        .map(crate::types::type_name)
        .map(|classifier| {
            crate::jvm::jvm_class_map::jvm_to_kotlin_builtin_metadata_name(classifier)
                .unwrap_or(classifier)
        })
}

fn class_literal_type(descriptor: &str) -> Option<crate::types::Ty> {
    use crate::types::{wk, Ty};

    if let Some(element_descriptor) = descriptor.strip_prefix('[') {
        let element = class_literal_type(element_descriptor)?;
        // A reference array keeps the boxed Kotlin element in `Array<T>` even when the mapped
        // classifier is a scalar (`[Ljava/lang/Integer;` is `Array<Int>`, not `IntArray`).
        return Some(
            if element_descriptor.starts_with('L') || element_descriptor.starts_with('[') {
                let element = element
                    .obj_internal()
                    .and_then(crate::jvm::jvm_class_map::wrapper_to_kotlin_prim_name)
                    .and_then(|primitive| {
                        crate::types::builtin_semantic(crate::types::type_name(primitive))
                    })
                    .unwrap_or(element);
                Ty::obj_args_name(wk::array(), &[element])
            } else {
                Ty::array(element)
            },
        );
    }
    // A collection interface is read the way Kotlin reads a Java type, as the mutable face of the
    // mapped collection (`Ljava/util/List;` is `MutableList`); both faces name the same class. A
    // primitive wrapper keeps its class (`Integer.class` is not `int.class`).
    let class = descriptor
        .strip_prefix('L')
        .and_then(|value| value.strip_suffix(';'))
        .map(crate::types::type_name);
    if let Some(mutable) =
        class.and_then(crate::jvm::jvm_class_map::jvm_collection_to_kotlin_mutable_type_name)
    {
        return Some(Ty::obj_name(mutable));
    }
    if let Some(classifier) = descriptor_classifier(descriptor) {
        return Some(
            crate::types::builtin_semantic(classifier).unwrap_or_else(|| Ty::obj_name(classifier)),
        );
    }
    Some(match descriptor.as_bytes() {
        b"B" => Ty::Byte,
        b"C" => Ty::Char,
        b"D" => Ty::Double,
        b"F" => Ty::Float,
        b"I" => Ty::Int,
        b"J" => Ty::Long,
        b"S" => Ty::Short,
        b"Z" => Ty::Boolean,
        b"V" => Ty::Unit,
        _ => return None,
    })
}

/// What [`read_element_value`] should pull out of an element_value ARRAY; every other shape is
/// skipped either way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ElementValueExtract {
    Skip,
    /// String elements (`s`) — `@Metadata`'s `d1`/`d2`.
    Strings,
    /// Enum-constant elements (`e`) of exactly the enum whose type descriptor is given — an
    /// annotation's `@Target` entries (`AnnotationTarget` for Kotlin, `ElementType` for Java). Only
    /// the constant name of a matching element is kept; an element of another enum is no entry.
    EnumConstants(&'static str),
}

/// Skip an element_value, extracting an array's elements when `extract` asks for their shape.
fn read_element_value(
    r: &mut Reader,
    cp: &[C],
    extract: ElementValueExtract,
) -> Result<Option<Vec<String>>, ReadError> {
    let tag = r.u1()? as char;
    read_element_value_body(r, cp, tag, extract)
}

/// One element_value whose TAG has already been read — the array walk reads element tags itself, to
/// tell an enum element (two indices) from a string one (one index).
fn read_element_value_body(
    r: &mut Reader,
    cp: &[C],
    tag: char,
    extract: ElementValueExtract,
) -> Result<Option<Vec<String>>, ReadError> {
    let utf8 = |i: u16| -> String {
        match cp.get(i as usize) {
            Some(C::Utf8(s)) => s.clone(),
            _ => String::new(),
        }
    };
    match tag {
        'B' | 'C' | 'D' | 'F' | 'I' | 'J' | 'S' | 'Z' | 's' | 'c' => {
            r.u2()?;
        }
        'e' => {
            r.u2()?;
            r.u2()?;
        }
        '@' => {
            r.u2()?; // annotation type
            let n = r.u2()?;
            for _ in 0..n {
                r.u2()?; // element name
                read_element_value(r, cp, ElementValueExtract::Skip)?;
            }
        }
        '[' => {
            let n = r.u2()? as usize;
            match extract {
                ElementValueExtract::Strings => {
                    let mut result = Vec::with_capacity(n);
                    for _ in 0..n {
                        let t = r.u1()? as char;
                        let s = r.u2()?;
                        if t == 's' {
                            result.push(utf8(s));
                        }
                    }
                    return Ok(Some(result));
                }
                // An enum element is `e` + type descriptor + constant name, two indices where a
                // string element has one — reading it as a string array would desync the walk.
                ElementValueExtract::EnumConstants(descriptor) => {
                    let mut result = Vec::with_capacity(n);
                    for _ in 0..n {
                        let t = r.u1()? as char;
                        if t != 'e' {
                            read_element_value_body(r, cp, t, ElementValueExtract::Skip)?;
                            continue;
                        }
                        let owner = r.u2()?;
                        let constant = r.u2()?;
                        if utf8(owner) == descriptor {
                            result.push(utf8(constant));
                        }
                    }
                    return Ok(Some(result));
                }
                ElementValueExtract::Skip => {
                    for _ in 0..n {
                        read_element_value(r, cp, ElementValueExtract::Skip)?;
                    }
                }
            }
        }
        _ => {} // unknown tag — best effort, may corrupt position but we handle errors
    }
    Ok(None)
}

fn skip_attributes(r: &mut Reader) -> Result<(), ReadError> {
    let n = r.u2()?;
    for _ in 0..n {
        r.u2()?; // name index
        let len = r.u4()? as usize;
        r.take(len)?;
    }
    Ok(())
}

fn read_member_attributes(r: &mut Reader, cp: &[C]) -> Result<MemberAttributes, ReadError> {
    let n = r.u2()?;
    let mut attributes = MemberAttributes::default();
    for _ in 0..n {
        let ni = r.u2()?;
        let len = r.u4()? as usize;
        match cp.get(ni as usize) {
            Some(C::Utf8(s)) if s == "Signature" && len == 2 => {
                let si = r.u2()?;
                if let Some(C::Utf8(s)) = cp.get(si as usize) {
                    attributes.signature = Some(s.clone());
                }
            }
            Some(C::Utf8(s)) if s == "ConstantValue" && len == 2 => {
                let ci = r.u2()? as usize;
                attributes.const_value = match cp.get(ci) {
                    Some(C::Integer(v)) => Some(ConstVal::Int(*v)),
                    Some(C::Long(v)) => Some(ConstVal::Long(*v)),
                    Some(C::Float(bits)) => Some(ConstVal::Float(f32::from_bits(*bits))),
                    Some(C::Double(bits)) => Some(ConstVal::Double(f64::from_bits(*bits))),
                    Some(C::String(ui)) => utf8_value(cp, *ui).map(ConstVal::Str),
                    _ => None,
                };
            }
            Some(C::Utf8(s)) if s == "Deprecated" => {
                r.take(len)?;
                attributes.deprecation.java_attribute = true;
            }
            Some(C::Utf8(s)) if s == "MethodParameters" => {
                let mut body = Reader {
                    b: r.take(len)?,
                    i: 0,
                };
                let parameter_count = body.u1()? as usize;
                attributes.parameter_access.reserve(parameter_count);
                for _ in 0..parameter_count {
                    let name = body.u2()?;
                    attributes.parameter_names.push(
                        (name != 0)
                            .then(|| {
                                utf8_value(cp, name)
                                    .and_then(|name| name.as_str().map(str::to_owned))
                            })
                            .flatten(),
                    );
                    attributes.parameter_access.push(body.u2()?);
                }
            }
            Some(C::Utf8(s))
                if s == "RuntimeVisibleParameterAnnotations"
                    || s == "RuntimeInvisibleParameterAnnotations" =>
            {
                let body = r.take(len)?;
                read_parameter_nullability(
                    body,
                    cp,
                    &mut attributes.parameter_nullability,
                    &mut attributes.parameter_nullability_identity,
                    &mut attributes.parameter_annotations,
                )?;
            }
            Some(C::Utf8(s))
                if s == "RuntimeVisibleTypeAnnotations"
                    || s == "RuntimeInvisibleTypeAnnotations" =>
            {
                let body = r.take(len)?;
                read_type_use_nullability(body, cp, &mut attributes.type_use_nullability)?;
            }
            Some(C::Utf8(s))
                if s == "RuntimeVisibleAnnotations" || s == "RuntimeInvisibleAnnotations" =>
            {
                let body = r.take(len)?;
                attributes.annotations.retention = if s == "RuntimeVisibleAnnotations" {
                    crate::types::AnnotationRetention::Runtime
                } else {
                    crate::types::AnnotationRetention::Binary
                };
                read_declaration_annotations(
                    body,
                    cp,
                    &mut attributes.declaration_nullability,
                    &mut attributes.deprecated_hidden,
                    &mut attributes.deprecated_hidden_since,
                    &mut attributes.deprecation,
                    &mut attributes.annotations,
                )?;
            }
            // An omitted element is never written into an applied annotation, but instantiating
            // the annotation as a value (`Ann()`) evaluates the declaration default.
            Some(C::Utf8(s)) if s == "AnnotationDefault" => {
                let mut body = Reader {
                    b: r.take(len)?,
                    i: 0,
                };
                attributes.annotation_default = Some(AnnotationElementDefault::Evaluated(
                    read_annotation_value(&mut body, cp)?,
                ));
            }
            Some(C::Utf8(s)) if s == UNEVALUATED_ANNOTATION_DEFAULT => {
                r.take(len)?;
                attributes.annotation_default = Some(AnnotationElementDefault::Unevaluated);
            }
            _ => {
                r.take(len)?;
            }
        }
    }
    // Kotlin flattens a qualifier on any nested-class segment onto the member result. A declaration
    // annotation still takes precedence over a type-use annotation on that same outer type. javac
    // also copies a declaration annotation onto the type path that is its real position (an array
    // component or a type argument). That copy is the same annotation, so it does not qualify the
    // member type a second time. A different annotation on the member type still does.
    let type_use = std::mem::take(&mut attributes.type_use_nullability);
    attributes.type_argument_nullability = type_use.arguments;
    attributes.type_argument_nullability.formal_bounds = type_use.formal_bounds.into_boxed_slice();
    if duplicated_inner_qualifier(
        attributes.declaration_nullability.identity,
        &type_use.inner_member_identities,
    ) {
        attributes.declaration_nullability.value = None;
    }
    attributes.declaration_nullability.value =
        attributes.declaration_nullability.value.or(type_use.member);
    let parameter_count = attributes
        .parameter_nullability
        .len()
        .max(type_use.parameters.len());
    if attributes.parameter_nullability.len() < parameter_count {
        attributes
            .parameter_nullability
            .resize(parameter_count, None);
    }
    // A component annotation has no outer parameter entry. Walk every parameter, not only the
    // ones that also carry a type-use annotation on the parameter type itself.
    for (index, slot) in attributes.parameter_nullability.iter_mut().enumerate() {
        let identity = attributes
            .parameter_nullability_identity
            .get(index)
            .copied()
            .flatten();
        let inner = type_use
            .inner_parameter_identities
            .get(index)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if duplicated_inner_qualifier(identity, inner) {
            *slot = None;
        }
        *slot = slot.or(type_use.parameters.get(index).copied().flatten());
    }
    Ok(attributes)
}

/// Whether `identity` is a declaration annotation javac also wrote on a type inside the member.
fn duplicated_inner_qualifier(identity: Option<TypeName>, inner: &[TypeName]) -> bool {
    identity.is_some_and(|identity| inner.contains(&identity))
}

fn read_declaration_annotations(
    body: &[u8],
    cp: &[C],
    nullability_out: &mut StatedNullability,
    deprecated_hidden_out: &mut bool,
    deprecated_hidden_since_out: &mut Option<LanguageVersion>,
    deprecation_out: &mut DeprecationAttributes,
    annotations_out: &mut DeclaredAnnotations,
) -> Result<(), ReadError> {
    let utf8 = |index: u16| match cp.get(index as usize) {
        Some(C::Utf8(value)) => value.as_str(),
        _ => "",
    };
    let mut r = Reader { b: body, i: 0 };
    let annotation_count = r.u2()?;
    for _ in 0..annotation_count {
        let start = r.i;
        let annotation = utf8(r.u2()?);
        let recognized = read_nullability_pairs(&mut Reader { b: body, i: r.i }, cp, annotation)?;
        let stated = recognized.is_none();
        let deprecating = DeprecationAttributes::states_deprecation(annotation);
        if stated {
            annotations_out
                .identities
                .extend(descriptor_classifier(annotation));
        }
        if stated || deprecating {
            r.i = start;
            let annotation = read_resolved_annotation(&mut r, cp)?;
            if stated {
                annotations_out
                    .applications
                    .push((annotations_out.retention, annotation.clone()));
            }
            if !deprecating {
                continue;
            }
            *deprecated_hidden_out |= annotation.is_deprecated_hidden();
            if let Some(since) = crate::types::DeprecatedSinceKotlin::of(&annotation) {
                *deprecated_hidden_since_out = since.hidden_since;
            }
            deprecation_out.note(&annotation);
            continue;
        }
        let pair_count = r.u2()?;
        for _ in 0..pair_count {
            r.u2()?;
            read_element_value(&mut r, cp, ElementValueExtract::Skip)?;
        }
        if let Some((identity, qualifier)) = recognized {
            nullability_out.value = Some(qualifier.nullability);
            nullability_out.identity = Some(identity);
        }
    }
    Ok(())
}

/// A Kotlin `vararg` parameter is always a non-null array of its element, so a qualifier on the
/// Java array itself (`Object @Nullable ... values`) does not make the parameter nullable: kotlinc
/// still accepts element arguments and no argument at all. The qualifier on its elements is
/// unaffected, since it addresses a type below the array.
fn drop_vararg_array_nullability(
    parameter_count: usize,
    nullability: &mut [Option<JavaNullability>],
) {
    if let Some(slot) = parameter_count
        .checked_sub(1)
        .and_then(|last| nullability.get_mut(last))
    {
        *slot = None;
    }
}

/// Spreads what a method states about its source parameters over the `parameter_count` parameters
/// of its descriptor.
fn align_parameter_nullability<T: Clone + Default>(
    parameter_count: usize,
    nullability: &mut Vec<T>,
    parameter_access: &[u16],
    enclosing_instance_prefix: usize,
) {
    const SYNTHETIC_OR_MANDATED: u16 = 0x1000 | 0x8000;

    if nullability.is_empty() || nullability.len() == parameter_count {
        return;
    }

    if parameter_access.len() == parameter_count {
        let source_parameters = parameter_access
            .iter()
            .enumerate()
            .filter_map(|(index, access)| (access & SYNTHETIC_OR_MANDATED == 0).then_some(index))
            .collect::<Vec<_>>();
        if nullability.len() > source_parameters.len() {
            return;
        }
        let source_nullability = std::mem::take(nullability);
        nullability.resize(parameter_count, T::default());
        for (index, value) in source_parameters.into_iter().zip(source_nullability) {
            nullability[index] = value;
        }
        return;
    }

    // Some producers omit MethodParameters entirely. For a non-static member class, InnerClasses
    // and the constructor descriptor still prove the one mandated enclosing-instance prefix;
    // `formal_parameter_index` and Runtime*ParameterAnnotations index only the source formals.
    if parameter_access.is_empty()
        && enclosing_instance_prefix > 0
        && nullability.len() <= parameter_count.saturating_sub(enclosing_instance_prefix)
    {
        let source_nullability = std::mem::take(nullability);
        nullability.resize(parameter_count, T::default());
        for (slot, value) in nullability
            .iter_mut()
            .skip(enclosing_instance_prefix)
            .zip(source_nullability)
        {
            *slot = value;
        }
    }
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Reader<'a> {
    fn u1(&mut self) -> Result<u8, ReadError> {
        let v = *self.b.get(self.i).ok_or(ReadError::Truncated)?;
        self.i += 1;
        Ok(v)
    }
    fn u2(&mut self) -> Result<u16, ReadError> {
        Ok(((self.u1()? as u16) << 8) | self.u1()? as u16)
    }
    fn u4(&mut self) -> Result<u32, ReadError> {
        Ok(((self.u2()? as u32) << 16) | self.u2()? as u32)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], ReadError> {
        let end = self.i.checked_add(n).ok_or(ReadError::Truncated)?;
        let s = self.b.get(self.i..end).ok_or(ReadError::Truncated)?;
        self.i = end;
        Ok(s)
    }
}

/// Read a string CONSTANT's referenced UTF-8 payload without routing it through a Rust `String`.
/// Names and descriptors continue to use the `C::Utf8`-only accessors above, so malformed names fail
/// soft; this accessor is deliberately limited to value-bearing `C::String` entries.
pub(crate) fn utf8_value(cp: &[C], utf8_index: u16) -> Option<KtString> {
    match cp.get(utf8_index as usize)? {
        C::Utf8(text) => Some(KtString::from(text.clone())),
        C::Utf8Units(units) => Some(KtString::from_units(units.clone())),
        _ => None,
    }
}

/// Decode JVM modified UTF-8 (handles `C0 80` → U+0000 and 2/3-byte sequences).
///
/// The encoding's units are UTF-16 code units, so a character outside the BMP arrives as its
/// surrogate PAIR — two 3-byte sequences that must be recombined, not decoded one at a time.
/// [`KtString::from_units`] combines a valid pair while retaining an UNPAIRED surrogate verbatim.
/// Returning the semantic string-value type here prevents the generic classpath constant path from
/// silently changing a dependency's `const val` to U+FFFD.
fn decode_modified_utf8(bytes: &[u8]) -> KtString {
    // Almost every pool entry is a name, descriptor or signature — pure ASCII. Modified UTF-8 writes
    // U+0000 as `C0 80`, so a byte below 0x80 can only be the character it spells: an all-ASCII
    // payload IS the answer, and the general path's `Vec<u16>` round-trip would be pure overhead.
    // (`is_ascii` guarantees valid UTF-8, so nothing is replaced here.)
    if bytes.is_ascii() {
        return KtString::from(String::from_utf8_lossy(bytes).into_owned());
    }
    let mut units: Vec<u16> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b & 0x80 == 0 {
            units.push(b as u16);
            i += 1;
        } else if b & 0xe0 == 0xc0 && i + 1 < bytes.len() {
            units.push((((b & 0x1f) as u16) << 6) | (bytes[i + 1] & 0x3f) as u16);
            i += 2;
        } else if b & 0xf0 == 0xe0 && i + 2 < bytes.len() {
            units.push(
                (((b & 0x0f) as u16) << 12)
                    | (((bytes[i + 1] & 0x3f) as u16) << 6)
                    | (bytes[i + 2] & 0x3f) as u16,
            );
            i += 3;
        } else {
            units.push(0xfffd);
            i += 1;
        }
    }
    KtString::from_units(units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_java_deprecation_is_normalized_by_declaration_origin() {
        let attributes = DeprecationAttributes {
            java_annotation: true,
            ..Default::default()
        };
        assert!(matches!(
            attributes.declared(true).as_deref(),
            Some(crate::types::DeclaredDeprecation::Kotlin {
                deprecation: crate::types::Deprecation {
                    level: crate::types::DeprecationLevel::Warning,
                    message: None,
                },
                since: None,
            })
        ));
        assert_eq!(
            attributes.declared(false).as_deref(),
            Some(&crate::types::DeclaredDeprecation::Java)
        );

        let attributes = DeprecationAttributes {
            annotations: vec![crate::types::ResolvedAnnotation {
                annotation: crate::types::type_name("kotlin/Deprecated"),
                arguments: vec![(
                    "message".to_string(),
                    crate::types::AnnotationValue::String(KtString::from("use new")),
                )],
                facts: crate::types::AnnotationSemanticFacts {
                    deprecated_error: true,
                    ..Default::default()
                },
                written: None,
            }],
            java_annotation: true,
            ..Default::default()
        };
        assert!(matches!(
            attributes.declared(true).as_deref(),
            Some(crate::types::DeclaredDeprecation::Kotlin {
                deprecation: crate::types::Deprecation {
                    level: crate::types::DeprecationLevel::Error,
                    message: Some(message),
                },
                since: None,
            }) if message == "use new"
        ));
    }
    use crate::jvm::classfile::*;

    #[test]
    fn inner_constructor_nullability_uses_an_authenticated_descriptor_prefix() {
        let source = vec![Some(JavaNullability::NotNull), None];

        let mut aligned = source.clone();
        align_parameter_nullability(3, &mut aligned, &[], 1);
        assert_eq!(aligned, vec![None, Some(JavaNullability::NotNull), None]);

        let mut unproven = source.clone();
        align_parameter_nullability(3, &mut unproven, &[], 0);
        assert_eq!(unproven, source);
    }

    fn class_attributes(name_index: u16, body: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&1u16.to_be_bytes());
        bytes.extend_from_slice(&name_index.to_be_bytes());
        bytes.extend_from_slice(&(body.len() as u32).to_be_bytes());
        bytes.extend_from_slice(body);
        bytes
    }

    #[test]
    fn absent_and_invalid_source_maps_are_different_class_attribute_results() {
        let cp = vec![C::Other, C::Utf8("SourceDebugExtension".to_string())];
        let absent = read_class_attributes(&mut Reader { b: &[0, 0], i: 0 }, &cp)
            .expect("an absent attribute is valid");
        assert_eq!(absent.dependency_source_map, None);

        let invalid_utf8 = class_attributes(1, &[0xff]);
        assert!(read_class_attributes(
            &mut Reader {
                b: &invalid_utf8,
                i: 0
            },
            &cp
        )
        .is_none());

        let invalid_map = class_attributes(1, b"not a source map");
        assert!(read_class_attributes(
            &mut Reader {
                b: &invalid_map,
                i: 0
            },
            &cp
        )
        .is_none());
    }

    /// The ASCII fast path must agree with the general decoder byte for byte. `C0 80` (NUL) and every
    /// multi-byte form are non-ASCII, so they never reach it — this pins the boundary.
    #[test]
    fn the_ascii_fast_path_agrees_with_the_general_decoder() {
        for name in [
            "",
            "java/lang/String",
            "(Ljava/lang/Object;)V",
            "<init>",
            "a$b",
        ] {
            assert!(name.is_ascii());
            assert_eq!(decode_modified_utf8(name.as_bytes()), KtString::from(name));
        }
        // Modified UTF-8 NUL is `C0 80`, not `00`, so a NUL-bearing string is not ASCII and decodes
        // through the general path.
        assert_eq!(
            decode_modified_utf8(&[0xc0, 0x80, b'x']),
            KtString::from("\u{0}x")
        );
    }

    #[test]
    fn decodes_a_supplementary_character_from_its_surrogate_pair() {
        // U+1F600 is encoded as two 3-byte surrogate sequences; decoding each on its own yields two
        // replacement characters instead of the emoji.
        let bytes = crate::metadata::encoding::modified_utf8("\u{1F600}");
        assert_eq!(decode_modified_utf8(&bytes), KtString::from("\u{1F600}"));
    }

    #[test]
    fn retains_an_unpaired_surrogate_as_a_code_unit() {
        // `ED A0 80` is U+D800 in modified UTF-8. It is valid in a string constant even though it
        // cannot become a Rust `char`; replacing it would corrupt classpath `const val` inlining.
        let value = decode_modified_utf8(&[0xed, 0xa0, 0x80]);
        assert_eq!(value.as_str(), None);
        assert_eq!(value.units().collect::<Vec<_>>(), vec![0xd800]);
    }

    #[test]
    fn reads_krusty_emitted_class_roundtrip() {
        // Emit a class with the writer, then read it back and check the signature survives.
        let mut cw = ClassWriter::new("demo/RKt", "java/lang/Object");
        let mut code = CodeBuilder::new(2);
        code.iload(0);
        code.iload(1);
        code.iadd();
        code.ireturn();
        cw.add_method(0x0001 | 0x0008 | 0x0010, "add", "(II)I", &code);
        let bytes = cw.finish();
        let ci = parse_class(&bytes).unwrap();
        assert!(ci.this_class_matches("demo/RKt"));
        assert_eq!(ci.methods.len(), 1);
        assert_eq!(ci.methods[0].name, "add");
        assert_eq!(ci.methods[0].descriptor, "(II)I");
    }

    #[test]
    fn reads_the_permitted_subclasses_of_a_sealed_class_in_order() {
        let mut cw = ClassWriter::new("demo/Base", "java/lang/Object");
        cw.set_permitted_subclasses(vec!["demo/B".to_string(), "demo/A".to_string()]);
        let ci = parse_class(&cw.finish()).unwrap();
        assert_eq!(
            ci.permitted_subclasses
                .iter()
                .map(TypeName::render)
                .collect::<Vec<_>>(),
            ["demo/B", "demo/A"]
        );
        let plain =
            parse_class(&ClassWriter::new("demo/Plain", "java/lang/Object").finish()).unwrap();
        assert!(plain.permitted_subclasses.is_empty());
    }

    #[test]
    fn a_java_enum_with_constant_bodies_publishes_no_sealed_subclasses() {
        let mut cw = ClassWriter::new("demo/E", "java/lang/Enum");
        cw.set_access(super::ACC_ENUM | 0x0001 | 0x0020);
        cw.set_permitted_subclasses(vec!["demo/E$1".to_string(), "demo/E$2".to_string()]);
        let ci = parse_class(&cw.finish()).unwrap();
        assert_eq!(ci.permitted_subclasses.len(), 2);
        assert!(crate::jvm::metadata::class_sealed_subclasses(&ci).is_empty());
    }

    #[test]
    fn class_bodies_share_one_parsed_pool_across_every_body_of_the_class() {
        let mut cw = ClassWriter::new("demo/Bodies", "java/lang/Object");
        let mut add = CodeBuilder::new(2);
        add.iload(0);
        add.iload(1);
        add.iadd();
        add.ireturn();
        cw.add_method(super::ACC_PUBLIC | super::ACC_STATIC, "add", "(II)I", &add);
        let mut one = CodeBuilder::new(0);
        one.push_int(1, &mut cw);
        one.ireturn();
        cw.add_method(super::ACC_PUBLIC | super::ACC_STATIC, "one", "()I", &one);
        cw.add_abstract_method(super::ACC_PUBLIC | 0x0400, "later", "()V");
        let bytes = cw.finish();

        let class = ClassBodies::parse(std::sync::Arc::new(bytes.clone())).expect("index class");
        let add_body = class.method_code("add", "(II)I").expect("add body");
        let one_body = class.method_code("one", "()I").expect("one body");
        assert!(
            std::sync::Arc::ptr_eq(&add_body.source_cp, &one_body.source_cp),
            "bodies of one class must share its single parsed constant pool"
        );
        assert_eq!(add_body.code, vec![0x1a, 0x1b, 0x60, 0xac]);
        assert_eq!(add_body.defining_class, "demo/Bodies");
        assert!(
            class.method_code("later", "()V").is_none(),
            "no Code attribute"
        );
        assert!(
            class.method_code("add", "(I)I").is_none(),
            "descriptor is part of the key"
        );
        assert!(class.method_code("missing", "()V").is_none());

        // The one-shot reader answers exactly what the indexed class answers.
        for (name, descriptor) in [("add", "(II)I"), ("one", "()I"), ("later", "()V")] {
            let indexed = class.method_code(name, descriptor);
            let one_shot = read_method_code(&bytes, name, descriptor);
            assert_eq!(
                indexed
                    .as_ref()
                    .map(|body| (&body.code, body.max_stack, body.max_locals)),
                one_shot
                    .as_ref()
                    .map(|body| (&body.code, body.max_stack, body.max_locals)),
            );
        }
    }

    #[test]
    fn class_annotations_round_trip_as_resolved_typed_applications() {
        let mut writer = ClassWriter::new("demo/Annotated", "java/lang/Object");
        writer.set_class_annotations(&crate::ir::DeclarationAnnotations::new(vec![
            crate::ir::RetainedAnnotation {
                retention: crate::types::AnnotationRetention::Runtime,
                annotation: crate::ir::AppliedAnnotation {
                    written_order: None,
                    internal: crate::types::type_name("demo/Marker"),
                    values: vec![
                        (
                            "target".to_string(),
                            crate::ir::AnnoValue::Class(crate::types::Ty::obj("demo/Target")),
                        ),
                        (
                            "label".to_string(),
                            crate::ir::AnnoValue::Const(crate::ir::IrConst::String(
                                KtString::from("exact"),
                            )),
                        ),
                        (
                            "builtin".to_string(),
                            crate::ir::AnnoValue::Class(crate::types::Ty::String),
                        ),
                        (
                            "referenceArray".to_string(),
                            crate::ir::AnnoValue::Class(crate::types::Ty::obj_args(
                                "kotlin/Array",
                                &[crate::types::Ty::String],
                            )),
                        ),
                        (
                            "primitiveArray".to_string(),
                            crate::ir::AnnoValue::Class(crate::types::Ty::array(
                                crate::types::Ty::Int,
                            )),
                        ),
                    ],
                },
                facts: Default::default(),
            },
        ]));

        let parsed = parse_class(&writer.finish()).expect("read emitted class");
        assert_eq!(
            parsed.annotations,
            vec![crate::types::ResolvedAnnotation {
                annotation: crate::types::type_name("demo/Marker"),
                arguments: vec![
                    (
                        "target".to_string(),
                        crate::types::AnnotationValue::Class(crate::types::Ty::obj("demo/Target")),
                    ),
                    (
                        "label".to_string(),
                        crate::types::AnnotationValue::String(KtString::from("exact")),
                    ),
                    (
                        "builtin".to_string(),
                        crate::types::AnnotationValue::Class(crate::types::Ty::String),
                    ),
                    (
                        "referenceArray".to_string(),
                        crate::types::AnnotationValue::Class(crate::types::Ty::obj_args(
                            "kotlin/Array",
                            &[crate::types::Ty::String],
                        )),
                    ),
                    (
                        "primitiveArray".to_string(),
                        crate::types::AnnotationValue::Class(crate::types::Ty::array(
                            crate::types::Ty::Int,
                        )),
                    ),
                ],
                facts: Default::default(),
                written: None,
            }]
        );
    }

    fn push_u2(bytes: &mut Vec<u8>, value: u16) {
        bytes.extend(value.to_be_bytes());
    }

    fn push_u4(bytes: &mut Vec<u8>, value: u32) {
        bytes.extend(value.to_be_bytes());
    }

    fn push_utf8(bytes: &mut Vec<u8>, text: &str) {
        bytes.push(1);
        push_u2(bytes, text.len() as u16);
        bytes.extend(text.as_bytes());
    }

    /// Constant-pool count, then `Foo`, its class, `java/lang/Object`, its class, `m`, `()V`,
    /// and `SourceDebugExtension`.
    fn class_with_source_map(method_map: Option<&str>, class_map: Option<&str>) -> Vec<u8> {
        let mut bytes = Vec::new();
        push_u4(&mut bytes, 0xCAFEBABE);
        push_u2(&mut bytes, 0);
        push_u2(&mut bytes, 55);
        push_u2(&mut bytes, 8);
        push_utf8(&mut bytes, "Foo");
        bytes.push(7);
        push_u2(&mut bytes, 1);
        push_utf8(&mut bytes, "java/lang/Object");
        bytes.push(7);
        push_u2(&mut bytes, 3);
        push_utf8(&mut bytes, "m");
        push_utf8(&mut bytes, "()V");
        push_utf8(&mut bytes, "SourceDebugExtension");
        push_u2(&mut bytes, 0x0001);
        push_u2(&mut bytes, 2);
        push_u2(&mut bytes, 4);
        push_u2(&mut bytes, 0);
        push_u2(&mut bytes, 0);
        push_u2(&mut bytes, 1);
        push_u2(&mut bytes, 0x0009);
        push_u2(&mut bytes, 5);
        push_u2(&mut bytes, 6);
        match method_map {
            Some(text) => {
                push_u2(&mut bytes, 1);
                push_u2(&mut bytes, 7);
                push_u4(&mut bytes, text.len() as u32);
                bytes.extend(text.as_bytes());
            }
            None => push_u2(&mut bytes, 0),
        }
        match class_map {
            Some(text) => {
                push_u2(&mut bytes, 1);
                push_u2(&mut bytes, 7);
                push_u4(&mut bytes, text.len() as u32);
                bytes.extend(text.as_bytes());
            }
            None => push_u2(&mut bytes, 0),
        }
        bytes
    }

    #[test]
    fn source_debug_extension_is_the_class_attribute() {
        let class_map = "SMAP\nFoo.kt\n*E\n";
        let bytes = class_with_source_map(Some("METHOD\n"), Some(class_map));
        assert_eq!(
            super::source_debug_extension(&bytes).expect("readable class"),
            Some(class_map.to_string())
        );
        let without = class_with_source_map(Some("METHOD\n"), None);
        assert_eq!(
            super::source_debug_extension(&without).expect("readable class"),
            None
        );
        assert!(matches!(
            super::source_debug_extension(b"not a class"),
            Err(super::ReadError::NotAClass)
        ));
    }

    #[test]
    fn a_class_literal_is_the_type_kotlin_reads_its_class_as() {
        use crate::types::{type_name, Ty};
        let read = |descriptor| super::class_literal_type(descriptor).expect(descriptor);
        assert_eq!(read("V"), Ty::Unit);
        assert_eq!(read("I"), Ty::Int);
        assert_eq!(read("Ljava/lang/Integer;"), Ty::obj("java/lang/Integer"));
        assert_eq!(read("Ljava/lang/String;"), Ty::String);
        assert_eq!(
            read("Ljava/util/List;"),
            Ty::obj_name(type_name("kotlin/collections/MutableList"))
        );
        assert_eq!(read("[I"), Ty::array(Ty::Int));
        let boxed_int_array = Ty::obj_args_name(crate::types::wk::array(), &[Ty::Int]);
        assert_eq!(read("[Ljava/lang/Integer;"), boxed_int_array);
        assert_eq!(
            read("[[Ljava/lang/Integer;"),
            Ty::obj_args_name(crate::types::wk::array(), &[boxed_int_array]),
        );
        assert_eq!(read("Lkotlin/UIntArray;"), Ty::obj("kotlin/UIntArray"),);
        assert_eq!(
            read("[Ljava/lang/String;"),
            Ty::obj_args_name(crate::types::wk::array(), &[Ty::String])
        );
    }

    #[test]
    fn intern_classfile_name_preserves_literal_dollars_from_inner_classes() {
        let inner_classes = vec![
            super::InnerClassRef {
                inner: "classreader_dollar_test/Dollar$Top$ENTRY$part".to_string(),
                outer: Some("classreader_dollar_test/Dollar$Top".to_string()),
                name: Some("ENTRY$part".to_string()),
                access: 0x4018,
            },
            super::InnerClassRef {
                inner: "classreader_dollar_test/Dollar$Top$ENTRY$part$Inner$part".to_string(),
                outer: Some("classreader_dollar_test/Dollar$Top$ENTRY$part".to_string()),
                name: Some("Inner$part".to_string()),
                access: 0x0011,
            },
        ];
        let top =
            super::intern_classfile_name("classreader_dollar_test/Dollar$Top", &inner_classes);
        let entry = super::intern_classfile_name(
            "classreader_dollar_test/Dollar$Top$ENTRY$part",
            &inner_classes,
        );
        let nested = super::intern_classfile_name(
            "classreader_dollar_test/Dollar$Top$ENTRY$part$Inner$part",
            &inner_classes,
        );
        assert_eq!(top.nested_owner(), None);
        assert_eq!(entry.nested_owner(), Some(top));
        assert_eq!(entry.nested_segment_within(top), Some("ENTRY$part"));
        assert_eq!(nested.nested_owner(), Some(entry));
        assert_eq!(nested.nested_segment_within(entry), Some("Inner$part"));
    }
}
